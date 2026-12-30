//! Imágenes a PDF, escrito directamente a disco. Los JPEG se incrustan tal cual y los PNG reutilizan su
//! propio flujo Flate (predictor 15), así que casi nunca se recomprime ni se carga la imagen en memoria.
use crate::{err::{Ctx, Res}, out::{self, parallel}, pdf, wic::{self, Fmt, Image, Plane, Wic}, PageSize};
use std::{fs::File, io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}};
use windows::Win32::Graphics::Imaging::{GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_ContainerFormatTiff};

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct Jpeg { w: u32, h: u32, comps: u8, orientation: u16, adobe: bool, dpi: Option<(f64, f64)>, icc: Vec<u8>, /** Trozos (inicio, largo) que se copian al PDF. */ keep: Vec<(u64, u64)> }
#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct Png { w: u32, h: u32, bits: u8, color: u8, palette: Vec<u8>, icc: Vec<u8>, dpi: Option<(f64, f64)>, clear: bool, interlaced: bool }
enum Data { Jpeg(PathBuf, Jpeg), Png(PathBuf, Png, Option<(PathBuf, Png)>) }
/// Una página lista: tamaño mostrado (ya girado), ppp y datos.
pub(crate) struct Page { w: u32, h: u32, dpi: (f64, f64), data: Data }

fn be16(b: &[u8]) -> u32 { b.iter().take(2).fold(0, |a, &x| a << 8 | x as u32) }
fn be32(b: &[u8]) -> u32 { b.iter().take(4).fold(0, |a, &x| a << 8 | x as u32) }

/// Lee solo las cabeceras. `None` si no es un JPEG que PDF admita directamente.
pub(crate) fn read_jpeg(r: &mut (impl BufRead + Seek)) -> io::Result<Option<Jpeg>> {
    let mut j = Jpeg { orientation: 1, keep: vec![(0, 2)], ..Default::default() };
    let mut two = [0; 2];
    r.read_exact(&mut two)?;
    if two != [0xFF, 0xD8] { return Ok(None); }
    let mut parts: Vec<(u8, Vec<u8>)> = Vec::new();
    loop {
        r.read_exact(&mut two)?;
        if two[0] != 0xFF { return Ok(None); }
        while two[1] == 0xFF { r.read_exact(&mut two[1..])?; }
        let mark = two[1];
        if mark == 0x01 || (0xD0..=0xD7).contains(&mark) { continue; }
        if mark == 0xDA || mark == 0xD9 {
            // Tras la marca final puede venir otra cosa, como el video de una «foto con movimiento».
            let from = r.stream_position()? - 2;
            r.seek(SeekFrom::Start(from))?;
            let end = match jpeg_end(r)? { Some(e) => e, None => r.seek(SeekFrom::End(0))? };
            j.keep.push((from, end - from));
            break;
        }
        r.read_exact(&mut two)?;
        let len = (be16(&two) as usize).checked_sub(2).ok_or(io::ErrorKind::InvalidData)?;
        // El PDF no hereda EXIF, XMP ni comentarios: pueden llevar la ubicación, el autor o una miniatura sin recortar.
        if !matches!(mark, 0xE1..=0xED | 0xEF | 0xFE) { let from = r.stream_position()? - 4; j.keep.push((from, len as u64 + 4)); }
        if !matches!(mark, 0xC0..=0xCF | 0xE0 | 0xE1 | 0xE2 | 0xEE) || mark == 0xC4 { r.seek(SeekFrom::Current(len as i64))?; continue; }
        let mut d = vec![0; len];
        r.read_exact(&mut d)?;
        match mark {
            // Línea base, extendido y progresivo, de 8 bits; el resto (aritmético, sin pérdida) no cabe en un PDF.
            0xC0..=0xC2 if d.len() >= 6 && d[0] == 8 => { j.h = be16(&d[1..]); j.w = be16(&d[3..]); j.comps = d[5]; }
            0xC0..=0xCF => return Ok(None),
            0xE0 if d.starts_with(b"JFIF\0") && d.len() >= 12 => {
                let (x, y) = (be16(&d[8..]) as f64, be16(&d[10..]) as f64);
                j.dpi = match d[7] { 1 => Some((x, y)), 2 => Some((x * 2.54, y * 2.54)), _ => None };
            }
            0xE1 if d.starts_with(b"Exif\0\0") => j.orientation = exif_orientation(&d[6..]).unwrap_or(1),
            0xE2 if d.starts_with(b"ICC_PROFILE\0") && d.len() > 14 => parts.push((d[12], d[14..].to_vec())),
            0xEE if d.starts_with(b"Adobe") => j.adobe = true,
            _ => {}
        }
    }
    parts.sort_by_key(|p| p.0);
    j.icc = parts.into_iter().flat_map(|p| p.1).collect();
    if wic::is_srgb(&j.icc) || !icc_matches(&j.icc, j.comps) { j.icc.clear(); }
    Ok((j.w > 0 && j.h > 0 && [1, 3, 4].contains(&j.comps)).then_some(j))
}
/// Avanza desde un límite de segmento hasta pasar la marca final; `None` si el archivo se acaba antes.
fn jpeg_end(r: &mut (impl BufRead + Seek)) -> io::Result<Option<u64>> {
    let mut prev = 0;
    loop {
        let b = r.fill_buf()?;
        if b.is_empty() { return Ok(None); }
        // En los datos comprimidos, tras 0xFF solo hay 0 o un reinicio; cualquier otra cosa es una marca.
        let hit = b.iter().position(|&c| std::mem::replace(&mut prev, c) == 0xFF && !matches!(c, 0 | 1 | 0xFF | 0xD0..=0xD8));
        let n = hit.map_or(b.len(), |i| i + 1);
        r.consume(n);
        if hit.is_none() { continue; }
        if prev == 0xD9 { return Ok(Some(r.stream_position()?)); }
        let mut two = [0; 2];
        if r.read_exact(&mut two).is_err() { return Ok(None); }
        r.seek_relative((be16(&two) as i64 - 2).max(0))?;
        prev = 0;
    }
}
pub(crate) fn jpeg_cut(r: &mut (impl BufRead + Seek)) -> io::Result<bool> {
    let mut two = [0; 2];
    r.read_exact(&mut two)?;
    Ok(two == [0xFF, 0xD8] && jpeg_end(r)?.is_none())
}
pub(crate) fn png_cut(r: &mut (impl BufRead + Seek)) -> io::Result<bool> {
    let mut head = [0; 8];
    r.read_exact(&mut head)?;
    if &head != PNG_SIG { return Ok(false); }
    while r.read_exact(&mut head).is_ok() {
        if &head[4..] == b"IEND" { return Ok(false); }
        r.seek_relative(be32(&head) as i64 + 4)?;
    }
    Ok(true)
}
fn icc_matches(icc: &[u8], comps: u8) -> bool { icc.get(16..20) == Some(match comps { 1 => b"GRAY", 4 => b"CMYK", _ => b"RGB " }) }

fn exif_orientation(t: &[u8]) -> Option<u16> {
    let le = match t.get(..2)? { b"II" => true, b"MM" => false, _ => return None };
    let n = |at: usize, len: usize| -> Option<u32> {
        let b = t.get(at..at.checked_add(len)?)?;
        Some(if le { b.iter().rev().fold(0, |a, &x| a << 8 | x as u32) } else { b.iter().fold(0, |a, &x| a << 8 | x as u32) })
    };
    let ifd = n(4, 4)? as usize;
    (0..n(ifd, 2)? as usize).find_map(|i| { let e = ifd + 2 + i * 12; (n(e, 2)? == 0x0112).then(|| n(e + 8, 2)).flatten() }).map(|o| o as u16).filter(|o| (1..=8).contains(o))
}

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
pub(crate) fn read_png(r: &mut (impl Read + Seek)) -> io::Result<Option<Png>> {
    let mut p = Png::default();
    let mut head = [0; 8];
    r.read_exact(&mut head)?;
    if &head != PNG_SIG { return Ok(None); }
    loop {
        r.read_exact(&mut head)?;
        let len = be32(&head) as usize;
        let kind = &head[4..8];
        if kind == b"IDAT" || kind == b"IEND" { break; }
        if len > 16 << 20 || ![&b"IHDR"[..], b"PLTE", b"tRNS", b"iCCP", b"pHYs"].contains(&kind) { r.seek(SeekFrom::Current(len as i64 + 4))?; continue; }
        let mut d = vec![0; len];
        r.read_exact(&mut d)?;
        match kind {
            b"IHDR" if len >= 13 => { p.w = be32(&d); p.h = be32(&d[4..]); p.bits = d[8]; p.color = d[9]; p.interlaced = d[12] != 0; }
            b"PLTE" => p.palette = d,
            b"tRNS" => p.clear = true,
            b"iCCP" => {
                // nombre\0 método perfil-comprimido (zlib): sirve tal cual como flujo Flate.
                if let Some(z) = d.iter().position(|&b| b == 0) { if !d[..z].windows(4).any(|w| w == b"sRGB") { p.icc = d.get(z + 2..).unwrap_or_default().to_vec(); } }
            }
            b"pHYs" if len >= 9 && d[8] == 1 => p.dpi = Some((be32(&d) as f64 * 0.0254, be32(&d[4..]) as f64 * 0.0254)),
            _ => {}
        }
        r.seek(SeekFrom::Current(4))?;
    }
    if !p.icc.is_empty() {
        // Un perfil de otro tipo de color (o sRGB con otro nombre) no se copia: el PDF quedaría mal formado.
        let raw = pdf::inflate(&p.icc, 32 << 20).unwrap_or_default();
        if wic::is_srgb(&raw) || !icc_matches(&raw, if p.color == 0 { 1 } else { 3 }) { p.icc.clear(); }
    }
    Ok((p.w > 0 && p.h > 0).then_some(p))
}
impl Png {
    /// Sin alfa ni entrelazado, el flujo comprimido es válido en PDF sin tocarlo.
    fn direct(&self) -> bool { !self.interlaced && !self.clear && matches!(self.color, 0 | 2 | 3) && (self.color != 3 || (!self.palette.is_empty() && self.palette.len().is_multiple_of(3))) }
}

/// Prepara un archivo (varias páginas si es un TIFF de varias).
fn prepare(wic: &Wic, file: &Path, tmp: &Path, tag: usize, ctx: &Ctx) -> Res<Vec<Page>> {
    let mut r = BufReader::new(File::open(file)?);
    if let Ok(Some(j)) = read_jpeg(&mut r) {
        let turned = j.orientation >= 5;
        let (w, h) = if turned { (j.h, j.w) } else { (j.w, j.h) };
        let dpi = j.dpi.map(|d| if turned { (d.1, d.0) } else { d }).unwrap_or((0.0, 0.0));
        return Ok(vec![Page { w, h, dpi, data: Data::Jpeg(file.into(), j) }]);
    }
    r.rewind()?;
    if let Ok(Some(p)) = read_png(&mut r) {
        if p.direct() { return Ok(vec![Page { w: p.w, h: p.h, dpi: p.dpi.unwrap_or((0.0, 0.0)), data: Data::Png(file.into(), p, None) }]); }
    }
    let d = wic::open_any(wic, file, &tmp.join(format!("{tag}-fuente.png")), ctx)?;
    let frames = if d.container == GUID_ContainerFormatTiff { d.frames } else { 1 };
    (0..frames).map(|i| {
        let img = wic.frame(&d, i, ctx)?;
        let (w, h, dpi) = (img.w, img.h, img.dpi);
        let name = |s: &str| tmp.join(format!("{tag}-{i}-{s}"));
        let data = if ctx.opts.pdf_photos_as_jpeg && (wic::lossy(&d.container) || matches!(crate::targets::ext(file).as_str(), "webp" | "heic" | "heif" | "avif")) || d.container == GUID_ContainerFormatJpeg {
            let p = name("foto.jpg");
            wic.encode(&img, &wic.file_stream(&p)?, &GUID_ContainerFormatJpeg, Plane::Flat, ctx)?;
            let j = read_jpeg(&mut BufReader::new(File::open(&p)?))?.ok_or("No se pudo preparar la imagen.")?;
            Data::Jpeg(p, j)
        } else {
            let plane = |plane: Plane, s: &str, img: &Image| -> Res<(PathBuf, Png)> {
                let p = name(s);
                wic.encode(img, &wic.file_stream(&p)?, &GUID_ContainerFormatPng, plane, ctx)?;
                let png = read_png(&mut BufReader::new(File::open(&p)?))?.ok_or("No se pudo preparar la imagen.")?;
                if !png.direct() { return Err("No se pudo preparar la imagen.".into()); }
                Ok((p, png))
            };
            let (p, png) = plane(Plane::Color, "color.png", &img)?;
            let mask = if img.fmt == Fmt::Bgra { Some(plane(Plane::Alpha, "alfa.png", &img)?) } else { None };
            Data::Png(p, png, mask)
        };
        Ok(Page { w, h, dpi, data })
    }).collect()
}

pub(crate) fn create(files: &[PathBuf], to: &Path, tmp: &Path, ctx: &Ctx) -> Res<()> {
    let done = std::sync::atomic::AtomicUsize::new(0);
    let pages: Vec<Page> = parallel(files.len(), 4, Wic::new, |wic, i| {
        ctx.check()?;
        let quiet = Ctx { report: &|_| (), ..*ctx };
        let p = prepare(wic, &files[i], tmp, i, &quiet).map_err(|e| e.of(&files[i]))?;
        ctx.progress(0.8 * (done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1) as f32 / files.len() as f32)?;
        Ok(p)
    })?.into_iter().flatten().collect();
    let mut w = PdfWriter::new(BufWriter::with_capacity(1 << 20, File::create(to)?))?;
    for (i, p) in pages.iter().enumerate() {
        ctx.progress(0.8 + 0.2 * i as f32 / pages.len() as f32)?;
        w.page(p, ctx.opts.page)?;
    }
    w.finish()?;
    ctx.progress(1.0)
}

/// Página y rectángulo de la imagen, en puntos: (ancho, alto, x, y, w, h).
fn layout(w: u32, h: u32, dpi: (f64, f64), size: PageSize) -> [f64; 6] {
    let (w, h) = (w as f64, h as f64);
    let ok = |d: f64| if (50.0..=2400.0).contains(&d) { d } else { 96.0 };
    match size {
        PageSize::Original => {
            let (mut pw, mut ph) = (w * 72.0 / ok(dpi.0), h * 72.0 / ok(dpi.1));
            // Límites de Acrobat: 3 a 14400 puntos por lado.
            let k = (14_400.0 / pw.max(ph)).min(1.0).max(3.0 / pw.min(ph));
            pw *= k; ph *= k;
            [pw, ph, 0.0, 0.0, pw, ph]
        }
        PageSize::A4 => {
            let (pw, ph) = if w > h { (841.89, 595.28) } else { (595.28, 841.89) };
            // Las imágenes pequeñas no se agrandan más allá de 72 ppp: se verían borrosas.
            let k = (pw / w).min(ph / h).min(1.0);
            [pw, ph, (pw - w * k) / 2.0, (ph - h * k) / 2.0, w * k, h * k]
        }
    }
}
/// Matriz que dibuja la imagen guardada con esa orientación EXIF dentro del rectángulo mostrado.
fn matrix(o: u16, [_, _, x, y, w, h]: [f64; 6]) -> [f64; 6] {
    match o {
        2 => [-w, 0.0, 0.0, h, x + w, y],
        3 => [-w, 0.0, 0.0, -h, x + w, y + h],
        4 => [w, 0.0, 0.0, -h, x, y + h],
        5 => [0.0, -h, -w, 0.0, x + w, y + h],
        6 => [0.0, -h, w, 0.0, x, y + h],
        7 => [0.0, h, w, 0.0, x, y],
        8 => [0.0, h, -w, 0.0, x + w, y],
        _ => [w, 0.0, 0.0, h, x, y],
    }
}

struct PdfWriter<W: Write> { w: W, at: u64, offsets: Vec<u64>, kids: Vec<usize> }
impl<W: Write> PdfWriter<W> {
    fn new(w: W) -> io::Result<Self> {
        // Los objetos 1 (catálogo) y 2 (páginas) se escriben al final.
        let mut s = Self { w, at: 0, offsets: vec![0; 2], kids: Vec::new() };
        s.put(b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n")?;
        Ok(s)
    }
    fn put(&mut self, b: &[u8]) -> io::Result<()> { self.at += b.len() as u64; self.w.write_all(b) }
    fn begin(&mut self) -> io::Result<usize> {
        self.offsets.push(self.at);
        let id = self.offsets.len();
        self.put(format!("{id} 0 obj\n").as_bytes())?;
        Ok(id)
    }
    fn object(&mut self, body: &str) -> io::Result<usize> { let id = self.begin()?; self.put(format!("{body}\nendobj\n").as_bytes())?; Ok(id) }
    fn stream(&mut self, dict: &str, len: u64, data: &mut dyn Read) -> io::Result<usize> {
        let id = self.begin()?;
        self.put(format!("<<{dict}/Length {len}>>\nstream\n").as_bytes())?;
        let n = io::copy(&mut data.take(len), &mut self.w)?;
        self.at += n;
        if n != len { return Err(io::ErrorKind::UnexpectedEof.into()); }
        self.put(b"\nendstream\nendobj\n")?;
        Ok(id)
    }
    fn png(&mut self, path: &Path, p: &Png, extra: &str) -> io::Result<usize> {
        let comps = if p.color == 2 { 3 } else { 1 };
        let mut space = if p.color == 0 { "/DeviceGray".to_owned() } else { "/DeviceRGB".into() };
        if !p.icc.is_empty() {
            let n = if p.color == 0 { 1 } else { 3 };
            let id = self.stream(&format!("/N {n}/Alternate {space}/Filter/FlateDecode"), p.icc.len() as u64, &mut p.icc.as_slice())?;
            space = format!("[/ICCBased {id} 0 R]");
        }
        if p.color == 3 {
            let hex: String = p.palette.iter().map(|b| format!("{b:02X}")).collect();
            space = format!("[/Indexed {space} {} <{hex}>]", p.palette.len() / 3 - 1);
        }
        let mut r = idat(BufReader::new(File::open(path)?))?;
        let dict = format!("/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace {space}/BitsPerComponent {}/Filter/FlateDecode/DecodeParms<</Predictor 15/Colors {comps}/BitsPerComponent {}/Columns {}>>{extra}", p.w, p.h, p.bits, p.bits, p.w);
        let len = r.total;
        self.stream(&dict, len, &mut r)
    }
    fn page(&mut self, p: &Page, size: PageSize) -> io::Result<()> {
        let (image, orientation) = match &p.data {
            Data::Jpeg(path, j) => {
                let mut space = match j.comps { 1 => "/DeviceGray", 4 => "/DeviceCMYK", _ => "/DeviceRGB" }.to_owned();
                if !j.icc.is_empty() {
                    let id = self.stream(&format!("/N {}/Alternate {space}", j.comps), j.icc.len() as u64, &mut j.icc.as_slice())?;
                    space = format!("[/ICCBased {id} 0 R]");
                }
                // Los CMYK de Adobe guardan los valores invertidos.
                let decode = if j.comps == 4 && j.adobe { "/Decode[1 0 1 0 1 0 1 0]" } else { "" };
                let mut f = Pieces::new(BufReader::new(File::open(path)?), j.keep.clone());
                let len = f.total;
                let dict = format!("/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace {space}/BitsPerComponent 8/Filter/DCTDecode{decode}", j.w, j.h);
                (self.stream(&dict, len, &mut f)?, j.orientation)
            }
            Data::Png(path, png, mask) => {
                let extra = match mask { Some((m, a)) => format!("/SMask {} 0 R", self.png(m, a, "")?), None => String::new() };
                (self.png(path, png, &extra)?, 1)
            }
        };
        let l = layout(p.w, p.h, p.dpi, size);
        let m = matrix(orientation, l).map(|v| format!("{v:.4}")).join(" ");
        let c = format!("q {m} cm /I Do Q");
        let content = self.stream("", c.len() as u64, &mut c.as_bytes())?;
        let id = self.object(&format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {:.2} {:.2}]/Resources<</XObject<</I {image} 0 R>>>>/Contents {content} 0 R>>", l[0], l[1]))?;
        self.kids.push(id);
        Ok(())
    }
    fn finish(mut self) -> io::Result<()> {
        self.offsets[0] = self.at;
        self.put(b"1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n")?;
        self.offsets[1] = self.at;
        let kids: String = self.kids.iter().map(|k| format!("{k} 0 R ")).collect();
        self.put(format!("2 0 obj\n<</Type/Pages/Count {}/Kids[{kids}]>>\nendobj\n", self.kids.len()).as_bytes())?;
        let (xref, n) = (self.at, self.offsets.len() + 1);
        let table: String = self.offsets.iter().map(|o| format!("{o:010} 00000 n \n")).collect();
        self.put(format!("xref\n0 {n}\n0000000000 65535 f \n{table}trailer\n<</Size {n}/Root 1 0 R/Info<</Producer(Islet)>>>>\nstartxref\n{xref}\n%%EOF\n").as_bytes())?;
        self.w.flush()
    }
}
/// Los trozos IDAT de un PNG como un solo flujo.
fn idat<R: Read + Seek>(mut r: R) -> io::Result<Pieces<R>> {
    let mut at = r.seek(SeekFrom::Start(8))?;
    let mut chunks = Vec::new();
    let mut head = [0; 8];
    while r.read_exact(&mut head).is_ok() {
        let len = be32(&head) as u64;
        match &head[4..] { b"IDAT" => chunks.push((at + 8, len)), b"IEND" => break, _ => {} }
        at = r.seek(SeekFrom::Start(at + 12 + len))?;
    }
    Ok(Pieces::new(r, chunks))
}
/// Lee seguidos varios trozos (inicio, largo) de un archivo.
struct Pieces<R> { r: R, total: u64, chunks: std::vec::IntoIter<(u64, u64)>, left: u64 }
impl<R> Pieces<R> {
    fn new(r: R, chunks: Vec<(u64, u64)>) -> Self { Self { r, total: chunks.iter().map(|c| c.1).sum(), chunks: chunks.into_iter(), left: 0 } }
}
impl<R: Read + Seek> Read for Pieces<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let Some((at, len)) = self.chunks.next() else { return Ok(0) };
            self.r.seek(SeekFrom::Start(at))?;
            self.left = len;
        }
        let n = buf.len().min(self.left as usize);
        let n = self.r.read(&mut buf[..n])?;
        self.left -= n as u64;
        Ok(n)
    }
}

/// Nombre sugerido para la unión de varios archivos.
pub(crate) fn merged_name(first: &Path) -> String { format!("{} (unido)", out::stem(first)) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn seg(m: u8, d: &[u8]) -> Vec<u8> { let mut v = vec![0xFF, m]; v.extend((d.len() as u16 + 2).to_be_bytes()); v.extend(d); v }
    fn exif(o: u8) -> Vec<u8> { let mut v = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec(); v.extend([o, 0, 0, 0, 0, 0, 0]); v }
    #[test]
    fn cabecera_jpeg() {
        let mut f = vec![0xFF, 0xD8];
        f.extend(seg(0xE0, b"JFIF\0\x01\x02\x01\x01\x2c\x01\x2c\0\0"));
        f.extend(seg(0xE1, &exif(6)));
        f.extend(seg(0xC2, &[8, 0, 100, 0, 200, 3, 0, 0, 0]));
        f.extend([0xFF, 0xDA]);
        let j = read_jpeg(&mut Cursor::new(&f)).unwrap().unwrap();
        assert_eq!((j.w, j.h, j.comps, j.orientation, j.dpi), (200, 100, 3, 6, Some((300.0, 300.0))));
        let mut arithmetic = vec![0xFF, 0xD8];
        arithmetic.extend(seg(0xC9, &[8, 0, 100, 0, 200, 3]));
        assert_eq!(read_jpeg(&mut Cursor::new(arithmetic)).unwrap(), None);
        assert!(read_jpeg(&mut Cursor::new(&f[..20])).is_err());
    }
    #[test]
    fn jpeg_sin_datos_privados_ni_cola() {
        let mut f = vec![0xFF, 0xD8];
        f.extend(seg(0xE1, &exif(6)));
        f.extend(seg(0xFE, b"autor"));
        f.extend(seg(0xC0, &[8, 0, 100, 0, 200, 3]));
        f.extend(seg(0xDA, &[0; 4]));
        f.extend([1, 0xFF, 0, 0xFF, 0xD3, 2, 0xFF]);
        f.extend(seg(0xC4, &[0xFF, 0xD9])); // la marca final dentro de un segmento no cuenta
        f.extend([5, 0xFF, 0xD9]);
        let whole = f.clone();
        f.extend(b"ftypmp42 video");
        let j = read_jpeg(&mut Cursor::new(&f)).unwrap().unwrap();
        assert_eq!(j.orientation, 6);
        let mut got = Vec::new();
        Pieces::new(Cursor::new(&f), j.keep).read_to_end(&mut got).unwrap();
        assert!(got.starts_with(&[0xFF, 0xD8, 0xFF, 0xC0]) && got.ends_with(&[5, 0xFF, 0xD9]));
        assert!(!got.windows(4).any(|w| [b"Exif", b"auto", b"ftyp"].contains(&w.try_into().unwrap())));
        assert!(!jpeg_cut(&mut Cursor::new(&f)).unwrap() && !jpeg_cut(&mut Cursor::new(&whole)).unwrap());
        assert!(jpeg_cut(&mut Cursor::new(&whole[..whole.len() - 1])).unwrap());
    }
    #[test]
    fn png_a_medias() {
        let mut f = PNG_SIG.to_vec();
        f.extend(b"\0\0\0\x03IDATabcCRC!");
        assert!(png_cut(&mut Cursor::new(&f)).unwrap() && png_cut(&mut Cursor::new(&f[..18])).unwrap());
        f.extend(b"\0\0\0\0IENDCRC!");
        assert!(!png_cut(&mut Cursor::new(&f)).unwrap());
    }
    #[test]
    fn exif_malformado_no_rompe() {
        for n in 0..32 { let _ = exif_orientation(&exif(3)[6..6 + n.min(26)]); }
        assert_eq!(exif_orientation(&exif(3)[6..]), Some(3));
        assert_eq!(exif_orientation(b"II\x2a\0\xff\xff\xff\xff"), None);
    }
    #[test]
    fn acomodo() {
        let l = layout(3000, 2000, (0.0, 0.0), PageSize::A4);
        assert!(l[0] > l[1] && (l[4] / l[5] - 1.5).abs() < 1e-9 && l[4] <= l[0] + 1e-6 && l[5] <= l[1] + 1e-6);
        assert_eq!(layout(100, 50, (0.0, 0.0), PageSize::A4)[4], 100.0);
        assert_eq!(layout(300, 600, (300.0, 300.0), PageSize::Original)[..2], [72.0, 144.0]);
        assert!(layout(100_000, 10, (96.0, 96.0), PageSize::Original)[0] <= 30_000.0);
    }
    #[test]
    fn matrices_llevan_la_esquina_correcta() {
        // Esquina superior izquierda guardada = (0,1) del cuadro unidad; dónde queda en pantalla según EXIF.
        let r = [0.0, 0.0, 10.0, 20.0, 30.0, 40.0];
        let (l, b, rt, t) = (10.0, 20.0, 40.0, 60.0);
        for (o, want) in [(1, (l, t)), (2, (rt, t)), (3, (rt, b)), (4, (l, b)), (5, (l, t)), (6, (rt, t)), (7, (rt, b)), (8, (l, b))] {
            let m = matrix(o, r);
            assert_eq!((m[2] + m[4], m[3] + m[5]), want, "orientación {o}");
        }
    }
}
