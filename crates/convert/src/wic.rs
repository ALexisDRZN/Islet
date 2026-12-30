//! Imágenes con Windows Imaging Component. Se leen y escriben por franjas para no cargar la imagen entera.
use crate::{err::{Ctx, Fail, Res}, ffmpeg, imgpdf, out::{self, wide, Mem}, Target};
use std::{fs::File, io::{BufReader, Read}, os::windows::io::AsRawHandle, path::Path};
use windows::{core::{w, Interface, GUID, PCWSTR, PWSTR}, Win32::{
    Foundation::GENERIC_WRITE,
    Graphics::Imaging::*,
    System::{Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IStream, StructuredStorage::{IPropertyBag2, PROPBAG2, PROPVARIANT}, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED}, Variant::VARIANT},
}};

/// COM multihilo para el hilo actual.
pub(crate) struct Com(bool, std::marker::PhantomData<*const ()>);
impl Com {
    pub fn new() -> Self {
        // SAFETY: cada inicio correcto se empareja con un CoUninitialize en Drop, en el mismo hilo (el tipo no se comparte).
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(), std::marker::PhantomData)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: solo si el inicio correspondiente tuvo éxito.
        if self.0 { unsafe { CoUninitialize() } }
    }
}

/// Una cabecera falsa con miles de millones de píxeles por fila pediría más memoria de la que existe.
const MAX_SIDE: u32 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Fmt { Bgra, Bgr, Gray }
impl Fmt {
    fn guid(self) -> GUID { match self { Fmt::Bgra => GUID_WICPixelFormat32bppBGRA, Fmt::Bgr => GUID_WICPixelFormat24bppBGR, Fmt::Gray => GUID_WICPixelFormat8bppGray } }
    pub fn bytes(self) -> u32 { match self { Fmt::Bgra => 4, Fmt::Bgr => 3, Fmt::Gray => 1 } }
}
/// Qué parte de la imagen se escribe.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Plane { Native, /** Sobre blanco. */ Flat, /** Color sin alfa. */ Color, /** Solo el alfa, en grises. */ Alpha }

pub(crate) struct Image {
    pub src: IWICBitmapSource,
    pub w: u32, pub h: u32, pub fmt: Fmt, pub dpi: (f64, f64),
    meta: Option<IWICMetadataQueryReader>,
    _mem: Option<Mem>,
    // Al final: el decodificador usa este identificador hasta que se suelta.
    _file: Option<std::sync::Arc<File>>,
}
impl Image {
    /// Imagen que no viene de un archivo.
    fn loose(src: IWICBitmapSource, w: u32, h: u32, fmt: Fmt, dpi: f64) -> Self {
        Self { src, w, h, fmt, dpi: (dpi, dpi), meta: None, _mem: None, _file: None }
    }
}
pub(crate) struct Decoder { dec: IWICBitmapDecoder, file: std::sync::Arc<File>, pub container: GUID, pub frames: u32 }

pub(crate) struct Wic { f: IWICImagingFactory, _com: Com }
impl Wic {
    pub fn new() -> Res<Self> {
        let com = Com::new();
        // SAFETY: COM está iniciado en este hilo mientras viva `_com`, que se suelta después de `f`.
        Ok(Self { f: unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? }, _com: com })
    }
    pub fn can_encode_webp(&self) -> bool {
        // SAFETY: GUID constantes.
        unsafe { self.f.CreateEncoder(&GUID_ContainerFormatWebp, std::ptr::null()) }.is_ok()
    }
    /// Extensiones que saben abrir los códecs instalados, en minúsculas y sin punto.
    pub fn extensions(&self) -> Vec<String> {
        let mut all = Vec::new();
        // SAFETY: enumeración COM normal; los búferes tienen el tamaño que se informa.
        unsafe {
            let Ok(list) = self.f.CreateComponentEnumerator(WICDecoder.0 as u32, 0) else { return all };
            loop {
                let mut item = [None];
                if list.Next(&mut item, None).0 != 0 { break; }
                let Some(info) = item[0].take().and_then(|u| u.cast::<IWICBitmapCodecInfo>().ok()) else { continue };
                let mut buf = vec![0u16; 2048];
                let mut n = 0;
                if info.GetFileExtensions(&mut buf, &mut n).is_ok() {
                    let text = String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())]);
                    all.extend(text.split(',').map(|e| e.trim().trim_start_matches('.').to_lowercase()).filter(|e| !e.is_empty()));
                }
            }
        }
        all.sort();
        all.dedup();
        all
    }

    pub fn open(&self, path: &Path) -> Res<Decoder> {
        let file = std::sync::Arc::new(File::open(path)?);
        // SAFETY: el identificador vive en `file`, que el decodificador y sus cuadros conservan.
        unsafe {
            let dec = self.f.CreateDecoderFromFileHandle(file.as_raw_handle() as usize, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let container = dec.GetContainerFormat()?;
            Ok(Decoder { frames: dec.GetFrameCount()?, dec, file, container })
        }
    }
    /// Abre un cuadro ya girado según EXIF, en sRGB y en uno de los tres formatos de `Fmt`.
    pub fn frame(&self, d: &Decoder, index: u32, ctx: &Ctx) -> Res<Image> {
        // SAFETY: interfaces válidas y punteros a variables locales durante cada llamada.
        unsafe {
            let index = if d.container == GUID_ContainerFormatIco { self.biggest(d)? } else { index };
            let frame = d.dec.GetFrame(index)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 { return Err("La imagen está vacía.".into()); }
            if w.max(h) > MAX_SIDE { return Err("La imagen está dañada o es demasiado grande.".into()); }
            let mut dpi = (0.0, 0.0);
            let _ = frame.GetResolution(&mut dpi.0, &mut dpi.1);
            let pixel = frame.GetPixelFormat()?;
            let fmt = self.classify(&frame, &pixel);
            let meta = frame.GetMetadataQueryReader().ok();
            let orientation = meta.as_ref().and_then(|m| {
                let mut v = PROPVARIANT::default();
                m.GetMetadataByName(w!("System.Photo.Orientation"), &mut v).ok()?;
                u16::try_from(&v).ok()
            }).unwrap_or(1);
            let mut mem = None;
            let raw: IWICBitmapSource = if d.container == GUID_ContainerFormatWebp { mem = Some(out::reserve(w as u64 * h as u64 * 8, &|| ctx.check())?); self.webp_once(&frame, w, h, &pixel)? } else { frame.cast()? };
            let mut src: IWICBitmapSource = match self.to_srgb(&frame, &raw, fmt) { Some(s) => s, None => self.convert(&raw, &fmt.guid())? };
            if let Some(turn) = turn(orientation) {
                // Girar pide acceso no secuencial: sin copia en memoria se decodificaría una vez por fila.
                let bytes = w as u64 * h as u64 * fmt.bytes() as u64;
                mem = Some(out::reserve(bytes, &|| ctx.check())?);
                let bmp = self.f.CreateBitmap(w, h, &fmt.guid(), WICBitmapCacheOnDemand)?;
                self.fill(&bmp, &src, w, h, fmt, ctx)?;
                let rot = self.f.CreateBitmapFlipRotator()?;
                rot.Initialize(&bmp, turn)?;
                src = rot.cast()?;
                src.GetSize(&mut w, &mut h)?;
                if orientation >= 5 { dpi = (dpi.1, dpi.0); }
            } else if [GUID_ContainerFormatHeif, GUID_ContainerFormatRaw, GUID_ContainerFormatAdng].contains(&d.container) {
                // Estos códecs descomprimen la imagen entera por dentro.
                mem = Some(out::reserve(w as u64 * h as u64 * 4, &|| ctx.check())?);
            }
            Ok(Image { src, w, h, fmt, dpi, meta, _mem: mem, _file: Some(d.file.clone()) })
        }
    }
    /// El códec WebP de Microsoft anuncia 24 bits, pero desde la segunda lectura escribe 32 y desborda el búfer de quien
    /// llama (comprobado: tumba también a WPF). Se lee una sola vez, entero y con espacio de sobra.
    unsafe fn webp_once(&self, frame: &IWICBitmapFrameDecode, w: u32, h: u32, pixel: &GUID) -> Res<IWICBitmapSource> {
        let bytes = if *pixel == GUID_WICPixelFormat24bppBGR { 3 } else if *pixel == GUID_WICPixelFormat32bppBGRA { 4 } else { return Err("Este tipo de WebP necesita ffmpeg.".into()) };
        let stride = w.checked_mul(bytes).ok_or("La imagen es demasiado grande.")?;
        let used = stride as usize * h as usize;
        let mut buf = vec![0u8; w as usize * (h as usize + 1) * 4 + 4096];
        // SAFETY: aunque escribiera 4 bytes por píxel en cada fila, cabe en `buf`. WIC copia los datos al crear el mapa.
        unsafe {
            frame.CopyPixels(std::ptr::null(), stride, &mut buf)?;
            Ok(self.f.CreateBitmapFromMemory(w, h, pixel, stride, &buf[..used])?.cast()?)
        }
    }
    /// Copia por franjas para poder cancelar.
    unsafe fn fill(&self, bmp: &IWICBitmap, src: &IWICBitmapSource, w: u32, h: u32, fmt: Fmt, ctx: &Ctx) -> Res<()> {
        let rows = band(w * fmt.bytes());
        for y in (0..h).step_by(rows as usize) {
            ctx.check()?;
            let n = rows.min(h - y);
            let r = WICRect { X: 0, Y: y as i32, Width: w as i32, Height: n as i32 };
            // SAFETY: el bloqueo da `size` bytes en `data` válidos hasta que se suelta `lock`.
            unsafe {
                let lock = bmp.Lock(&r, WICBitmapLockWrite.0 as u32)?;
                let (mut size, mut data) = (0, std::ptr::null_mut());
                lock.GetDataPointer(&mut size, &mut data)?;
                src.CopyPixels(&r, lock.GetStride()?, std::slice::from_raw_parts_mut(data, size as usize))?;
            }
        }
        Ok(())
    }
    unsafe fn biggest(&self, d: &Decoder) -> Res<u32> {
        let mut best = (0, 0);
        for i in 0..d.frames {
            let (mut w, mut h) = (0, 0);
            // SAFETY: punteros a variables locales.
            unsafe { d.dec.GetFrame(i)?.GetSize(&mut w, &mut h)? };
            if w * h > best.0 { best = (w * h, i); }
        }
        Ok(best.1)
    }
    unsafe fn classify(&self, frame: &IWICBitmapFrameDecode, pixel: &GUID) -> Fmt {
        // SAFETY: consultas de solo lectura sobre interfaces válidas.
        unsafe {
            if [GUID_WICPixelFormat1bppIndexed, GUID_WICPixelFormat2bppIndexed, GUID_WICPixelFormat4bppIndexed, GUID_WICPixelFormat8bppIndexed].contains(pixel) {
                let Ok(p) = self.f.CreatePalette() else { return Fmt::Bgra };
                if frame.CopyPalette(&p).is_err() || p.HasAlpha().is_ok_and(|b| b.as_bool()) { return Fmt::Bgra; }
                return if p.IsGrayscale().is_ok_and(|b| b.as_bool()) { Fmt::Gray } else { Fmt::Bgr };
            }
            if [GUID_WICPixelFormatBlackWhite, GUID_WICPixelFormat2bppGray, GUID_WICPixelFormat4bppGray, GUID_WICPixelFormat8bppGray, GUID_WICPixelFormat16bppGray].contains(pixel) { return Fmt::Gray; }
            let alpha = self.f.CreateComponentInfo(pixel).and_then(|i| i.cast::<IWICPixelFormatInfo2>()).and_then(|i| i.SupportsTransparency());
            if alpha.is_ok_and(|b| b.as_bool()) { Fmt::Bgra } else { Fmt::Bgr }
        }
    }
    unsafe fn convert(&self, src: &IWICBitmapSource, to: &GUID) -> Res<IWICBitmapSource> {
        // SAFETY: interfaces válidas.
        unsafe {
            let c = self.f.CreateFormatConverter()?;
            c.Initialize(src, to, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            Ok(c.cast()?)
        }
    }
    /// Si la imagen trae un perfil que no es sRGB, sus colores se pasan a sRGB. `None` si no hace falta o no se puede.
    unsafe fn to_srgb(&self, frame: &IWICBitmapFrameDecode, raw: &IWICBitmapSource, fmt: Fmt) -> Option<IWICBitmapSource> {
        if fmt == Fmt::Gray { return None; }
        // SAFETY: búferes con el tamaño que informa cada llamada.
        unsafe {
            // Un búfer vacío de Rust no es nulo y WIC lo rechaza: se pide directo con sitio de sobra.
            let mut n = 0;
            let mut list = (0..4).map(|_| self.f.CreateColorContext().map(Some)).collect::<windows::core::Result<Vec<_>>>().ok()?;
            frame.GetColorContexts(&mut list, &mut n).ok()?;
            let from = list.into_iter().take(n as usize).flatten().find(|c| c.GetType().is_ok_and(|t| t == WICColorContextProfile || c.GetExifColorSpace().is_ok_and(|s| s == 2)))?;
            if from.GetType().ok()? == WICColorContextProfile {
                let mut size = 0;
                let mut icc = vec![0; 64 << 10];
                if from.GetProfileBytes(&mut icc, &mut size).is_err() {
                    if size as usize <= icc.len() || size > 32 << 20 { return None; }
                    icc.resize(size as usize, 0);
                    from.GetProfileBytes(&mut icc, &mut size).ok()?;
                }
                if is_srgb(&icc) { return None; }
            }
            let to = self.f.CreateColorContext().ok()?;
            to.InitializeFromExifColorSpace(1).ok()?;
            let t = self.f.CreateColorTransformer().ok()?;
            t.Initialize(raw, &from, &to, &fmt.guid()).ok()?;
            t.cast().ok()
        }
    }

    /// Recorre la imagen de arriba abajo; `f` recibe las filas ya en el formato de `plane`.
    pub fn bands(&self, img: &Image, plane: Plane, ctx: &Ctx, mut f: impl FnMut(&[u8], u32, u32) -> Res<()>) -> Res<()> {
        let stride = img.w * img.fmt.bytes();
        let rows = band(stride);
        let mut buf = vec![0u8; stride as usize * rows as usize];
        let mut tmp = Vec::new();
        for y in (0..img.h).step_by(rows as usize) {
            ctx.progress(y as f32 / img.h as f32)?;
            let n = rows.min(img.h - y);
            let r = WICRect { X: 0, Y: y as i32, Width: img.w as i32, Height: n as i32 };
            let data = &mut buf[..stride as usize * n as usize];
            // SAFETY: `data` mide exactamente `stride * n`.
            unsafe { img.src.CopyPixels(&r, stride, data)? };
            if img.fmt == Fmt::Bgra && plane != Plane::Native {
                tmp.clear();
                for p in data.as_chunks::<4>().0 {
                    let a = p[3] as u32;
                    match plane {
                        Plane::Alpha => tmp.push(p[3]),
                        Plane::Color => tmp.extend_from_slice(&p[..3]),
                        _ => tmp.extend(p[..3].iter().map(|&c| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8)),
                    }
                }
                f(&tmp, tmp.len() as u32 / n, n)?;
            } else { f(data, stride, n)?; }
        }
        Ok(())
    }
    pub fn file_stream(&self, path: &Path) -> Res<IStream> {
        let p = wide(path);
        // SAFETY: `p` termina en cero.
        unsafe { let s = self.f.CreateStream()?; s.InitializeFromFilename(PCWSTR(p.as_ptr()), GENERIC_WRITE.0)?; Ok(s.cast()?) }
    }
    pub fn encode(&self, img: &Image, to: &IStream, container: &GUID, plane: Plane, ctx: &Ctx) -> Res<()> {
        let fmt = match (img.fmt, plane) { (Fmt::Bgra, Plane::Alpha) => Fmt::Gray, (Fmt::Bgra, Plane::Color | Plane::Flat) => Fmt::Bgr, (f, _) => f };
        // SAFETY: interfaces válidas; WritePixels recibe `filas * stride` bytes.
        unsafe {
            let (enc, frame, bag) = self.encoder(to, container)?;
            if *container == GUID_ContainerFormatJpeg {
                let q = ctx.opts.quality.clamp(1, 100);
                set(&bag, w!("ImageQuality"), (q as f32 / 100.0).into());
                let sub = if q >= 93 { WICJpegYCrCbSubsampling444 } else { WICJpegYCrCbSubsampling420 };
                set(&bag, w!("JpegYCrCbSubsampling"), (sub.0 as u8).into());
            } else if *container == GUID_ContainerFormatTiff {
                set(&bag, w!("TiffCompressionMethod"), (WICTiffCompressionLZW.0 as u8).into());
            } else if *container == GUID_ContainerFormatWebp {
                set(&bag, w!("ImageQuality"), (ctx.opts.quality.clamp(1, 100) as f32 / 100.0).into());
            }
            frame.Initialize(bag.as_ref())?;
            frame.SetSize(img.w, img.h)?;
            if img.dpi.0 >= 1.0 && img.dpi.1 >= 1.0 { frame.SetResolution(img.dpi.0, img.dpi.1)?; }
            let mut got = fmt.guid();
            frame.SetPixelFormat(&mut got)?;
            if got != fmt.guid() { return Err("El códec de Windows no acepta este tipo de imagen.".into()); }
            if *container == GUID_ContainerFormatJpeg { copy_dates(img, &frame); }
            self.bands(img, plane, ctx, |rows, stride, n| Ok(frame.WritePixels(n, stride, rows)?))?;
            frame.Commit()?;
            enc.Commit()?;
        }
        ctx.progress(1.0)
    }
    unsafe fn encoder(&self, to: &IStream, container: &GUID) -> Res<(IWICBitmapEncoder, IWICBitmapFrameEncode, Option<IPropertyBag2>)> {
        // SAFETY: punteros de salida a variables locales.
        unsafe {
            let enc = self.f.CreateEncoder(container, std::ptr::null())?;
            enc.Initialize(to, WICBitmapEncoderNoCache)?;
            let (mut frame, mut bag) = (None, None);
            enc.CreateNewFrame(&mut frame, &mut bag)?;
            Ok((enc, frame.ok_or("Windows no pudo crear la imagen.")?, bag))
        }
    }
    /// 256 colores con tramado; la transparencia queda en sí o no, como permite el formato.
    fn encode_gif(&self, img: &Image, to: &IStream, ctx: &Ctx) -> Res<()> {
        // SAFETY: interfaces válidas; la paleta sobrevive a su uso.
        unsafe {
            let _mem = out::reserve(img.w as u64 * img.h as u64 * img.fmt.bytes() as u64, &|| ctx.check())?;
            let bmp = self.f.CreateBitmap(img.w, img.h, &img.fmt.guid(), WICBitmapCacheOnDemand)?;
            self.fill(&bmp, &img.src, img.w, img.h, img.fmt, ctx)?;
            ctx.progress(0.3)?;
            let alpha = img.fmt == Fmt::Bgra;
            let pal = self.f.CreatePalette()?;
            pal.InitializeFromBitmap(&bmp, 256, alpha)?;
            ctx.progress(0.5)?;
            let idx = self.f.CreateFormatConverter()?;
            idx.Initialize(&bmp, &GUID_WICPixelFormat8bppIndexed, WICBitmapDitherTypeErrorDiffusion, &pal, 50.0, WICBitmapPaletteTypeCustom)?;
            let (enc, frame, bag) = self.encoder(to, &GUID_ContainerFormatGif)?;
            frame.Initialize(bag.as_ref())?;
            frame.SetSize(img.w, img.h)?;
            let mut got = GUID_WICPixelFormat8bppIndexed;
            frame.SetPixelFormat(&mut got)?;
            frame.SetPalette(&pal)?;
            if alpha {
                let mut colors = vec![0u32; pal.GetColorCount()? as usize];
                let mut n = 0;
                pal.GetColors(&mut colors, &mut n)?;
                if let (Some(i), Ok(m)) = (colors.iter().position(|c| c >> 24 == 0), frame.GetMetadataQueryWriter()) {
                    let _ = m.SetMetadataByName(w!("/grctlext/TransparencyFlag"), &PROPVARIANT::from(true));
                    let _ = m.SetMetadataByName(w!("/grctlext/TransparentColorIndex"), &PROPVARIANT::from(i as u8));
                }
            }
            frame.WriteSource(&idx, std::ptr::null())?;
            ctx.progress(0.9)?;
            frame.Commit()?;
            enc.Commit()?;
        }
        ctx.progress(1.0)
    }
    /// Versión en memoria que cabe en `side`×`side`, BGRA sin premultiplicar.
    pub fn fit(&self, src: &IWICBitmapSource, w: u32, h: u32, side: u32) -> Res<(IWICBitmap, u32, u32)> {
        let k = (side as f64 / w.max(h) as f64).min(1.0);
        let (nw, nh) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
        // SAFETY: interfaces válidas.
        unsafe {
            // Se escala premultiplicado para que los bordes transparentes no se oscurezcan.
            let p = self.convert(src, &GUID_WICPixelFormat32bppPBGRA)?;
            let s = self.f.CreateBitmapScaler()?;
            s.Initialize(&p, nw, nh, WICBitmapInterpolationModeHighQualityCubic)?;
            let back = self.convert(&s, &GUID_WICPixelFormat32bppBGRA)?;
            Ok((self.f.CreateBitmapFromSource(&back, WICBitmapCacheOnLoad)?, nw, nh))
        }
    }
    pub fn source(&self, w: u32, h: u32, data: &[u8]) -> Res<IWICBitmapSource> {
        // SAFETY: WIC copia `data`, que mide `w * h * 4`.
        unsafe { Ok(self.f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, data)?.cast()?) }
    }
    pub fn decode_stream(&self, s: &IStream) -> Res<(IWICBitmapSource, u32, u32)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: el decodificador conserva su referencia al flujo.
        unsafe {
            let f = self.f.CreateDecoderFromStream(s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            f.GetSize(&mut w, &mut h)?;
            Ok((self.convert(&f, &GUID_WICPixelFormat24bppBGR)?, w, h))
        }
    }
    /// Guarda una página de PDF ya dibujada (BGR).
    #[allow(clippy::too_many_arguments)]
    pub fn page(&self, src: IWICBitmapSource, w: u32, h: u32, dpi: f64, target: Target, to: &Path, ctx: &Ctx) -> Res<()> {
        self.save(&Image::loose(src, w, h, Fmt::Bgr, dpi), target, to, false, ctx)
    }
    pub fn png_bgra(&self, data: &[u8], w: u32, h: u32, to: &Path, ctx: &Ctx) -> Res<()> {
        self.encode(&Image::loose(self.source(w, h, data)?, w, h, Fmt::Bgra, 96.0), &self.file_stream(to)?, &GUID_ContainerFormatPng, Plane::Native, &Ctx { report: &|_| (), ..*ctx })
    }

    pub fn save(&self, img: &Image, target: Target, to: &Path, webp_wic: bool, ctx: &Ctx) -> Res<()> {
        let max = match target { Target::Jpg | Target::Gif => 65_535, Target::Webp => 16_383, _ => u32::MAX };
        if img.w.max(img.h) > max { return Err(format!("La imagen mide {}×{} px y {} admite hasta {max} por lado.", img.w, img.h, target.label()).into()); }
        let (container, plane) = match target {
            Target::Png => (GUID_ContainerFormatPng, Plane::Native),
            Target::Tiff => (GUID_ContainerFormatTiff, Plane::Native),
            Target::Jpg => (GUID_ContainerFormatJpeg, Plane::Flat),
            Target::Bmp => {
                // En BMP el alfa casi ningún programa lo respeta y los grises piden paleta.
                if img.fmt == Fmt::Gray {
                    // SAFETY: interfaces válidas.
                    let src = unsafe { self.convert(&img.src, &GUID_WICPixelFormat24bppBGR)? };
                    let bgr = Image { src, fmt: Fmt::Bgr, meta: None, _mem: None, _file: img._file.clone(), ..*img };
                    return self.encode(&bgr, &self.file_stream(to)?, &GUID_ContainerFormatBmp, Plane::Native, ctx);
                }
                (GUID_ContainerFormatBmp, Plane::Flat)
            }
            Target::Webp if webp_wic => (GUID_ContainerFormatWebp, Plane::Native),
            Target::Webp => return ffmpeg::webp(img.w, img.h, img.fmt, to, ctx, |write| self.bands(img, Plane::Native, ctx, |rows, _, _| write(rows))),
            Target::Gif => return self.encode_gif(img, &self.file_stream(to)?, ctx),
            Target::Ico => return crate::ico::write(self, img, to, ctx),
            _ => return Err("Ese formato no es de imagen.".into()),
        };
        self.encode(img, &self.file_stream(to)?, &container, plane, ctx)
    }
}

/// Fecha y cámara; la ubicación GPS no se copia a propósito.
unsafe fn copy_dates(img: &Image, frame: &IWICBitmapFrameEncode) {
    let Some(from) = &img.meta else { return };
    // SAFETY: `v` es local; si algo falla solo se pierde ese dato.
    unsafe {
        let Ok(to) = frame.GetMetadataQueryWriter() else { return };
        for name in [w!("System.Photo.DateTaken"), w!("System.Photo.CameraManufacturer"), w!("System.Photo.CameraModel")] {
            let mut v = PROPVARIANT::default();
            if from.GetMetadataByName(name, &mut v).is_ok() { let _ = to.SetMetadataByName(name, &v); }
        }
    }
}
unsafe fn set(bag: &Option<IPropertyBag2>, name: PCWSTR, value: VARIANT) {
    let Some(bag) = bag else { return };
    let p = PROPBAG2 { pstrName: PWSTR(name.0 as *mut u16), ..Default::default() };
    // SAFETY: una propiedad y un valor; el nombre es una constante. Si el códec no la conoce usa su valor normal.
    let _ = unsafe { bag.Write(1, &p, &value) };
}
fn band(stride: u32) -> u32 { ((4 << 20) / stride.max(1)).clamp(1, 1024).next_multiple_of(16) }

fn turn(orientation: u16) -> Option<WICBitmapTransformOptions> {
    let (h, r90, r270) = (WICBitmapTransformFlipHorizontal.0, WICBitmapTransformRotate90.0, WICBitmapTransformRotate270.0);
    Some(WICBitmapTransformOptions(match orientation {
        2 => h, 3 => WICBitmapTransformRotate180.0, 4 => WICBitmapTransformFlipVertical.0,
        5 => r270 | h, 6 => r90, 7 => r90 | h, 8 => r270,
        _ => return None,
    }))
}
pub(crate) fn is_srgb(icc: &[u8]) -> bool {
    let wide: Vec<u8> = "sRGB".bytes().flat_map(|b| [0, b]).collect();
    icc.windows(4).any(|w| w == b"sRGB") || icc.windows(8).any(|w| w == wide)
}
pub(crate) fn lossy(container: &GUID) -> bool {
    [GUID_ContainerFormatHeif, GUID_ContainerFormatWebp, GUID_ContainerFormatRaw, GUID_ContainerFormatAdng, GUID_ContainerFormatWmp, GUID_ContainerFormatJpeg].contains(container)
}

/// Abre con WIC y, si a Windows le falta el códec, con ffmpeg (HEIC). WebP y AVIF van primero por ffmpeg: el códec WebP de
/// Windows es peligroso (ver `webp_once`) y el de AVIF equivoca los colores BT.601.
pub(crate) fn open_any(wic: &Wic, path: &Path, tmp: &Path, ctx: &Ctx) -> Res<Decoder> {
    let kind = crate::targets::ext(path);
    if kind == "webp" || kind == "avif" {
        return match ffmpeg::still(path, tmp, ctx) { Ok(()) => wic.open(tmp), Err(Fail::Cancelled) => Err(Fail::Cancelled), Err(_) => wic.open(path) };
    }
    let tricky = matches!(kind.as_str(), "heic" | "heif" | "hif");
    let first = wic.open(path).and_then(|d| {
        if tricky {
            // SAFETY: lee un solo píxel a un búfer local suficiente; el fallo indica que falta el códec real (HEVC/AV1).
            unsafe {
                let s = wic.convert(&d.dec.GetFrame(0)?.into(), &GUID_WICPixelFormat32bppBGRA)?;
                s.CopyPixels(&WICRect { X: 0, Y: 0, Width: 1, Height: 1 }, 4, &mut [0u8; 4])?;
            }
        }
        Ok(d)
    });
    match first {
        Err(Fail::Msg(m)) if tricky => {
            ffmpeg::still(path, tmp, ctx).map_err(|e| if e == Fail::Cancelled { e } else { Fail::Msg(m.clone()) })?;
            let d = wic.open(tmp)?;
            let (mut w, mut h) = (0, 0);
            // SAFETY: punteros a variables locales.
            unsafe { d.dec.GetFrame(0)?.GetSize(&mut w, &mut h)? };
            // Un ffmpeg anterior a 7.1 no une los mosaicos: mejor avisar que entregar un trozo.
            let mut head = Vec::new();
            File::open(path)?.take(1 << 20).read_to_end(&mut head)?;
            if (w as u64 * h as u64) < heif_area(&head) / 10 * 9 { return Err(m.into()); }
            Ok(d)
        }
        Err(Fail::Msg(_)) if kind == "ico" && extract_icon(path, tmp) => wic.open(tmp),
        // Windows siempre trae estos códecs: si no lo reconoce, el archivo no es lo que dice.
        Err(Fail::Msg(_)) if path.is_file() && File::open(path).is_ok() && matches!(kind.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "ico") => Err("La imagen está dañada o no es del tipo que indica su nombre.".into()),
        r => r,
    }
}

/// Píxeles de la imagen mayor declarada en un HEIF (cajas `ispe`).
fn heif_area(b: &[u8]) -> u64 {
    b.windows(16).filter(|w| w.starts_with(b"ispe\0\0\0\0")).map(|w| { let n = |i: usize| u32::from_be_bytes([w[i], w[i + 1], w[i + 2], w[i + 3]]) as u64; n(8) * n(12) }).max().unwrap_or(0)
}
fn extract_icon(path: &Path, tmp: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.len() < 64 << 20) && std::fs::read(path).is_ok_and(|d| crate::ico::largest_png(&d).is_some_and(|png| std::fs::write(tmp, png).is_ok()))
}
/// WIC rellena lo que falta de un JPEG o PNG a medio descargar sin dar error: se reconoce porque no trae la marca final.
pub(crate) fn cut(path: &Path) -> bool {
    let Ok(f) = File::open(path) else { return false };
    let mut r = BufReader::with_capacity(64 << 10, f);
    match crate::targets::ext(path).as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => imgpdf::jpeg_cut(&mut r).unwrap_or(false),
        "png" => imgpdf::png_cut(&mut r).unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perfil_srgb() {
        assert!(is_srgb(b"....sRGB IEC61966-2.1"));
        assert!(is_srgb(b"\0s\0R\0G\0B"));
        assert!(!is_srgb(b"Display P3"));
    }
    #[test]
    fn tamano_heif() {
        let b = b"xxispe\0\0\0\0\0\0\x02\0\0\0\x02\0ispe\0\0\0\0\0\0\x0f\xc0\0\0\x0b\xd0";
        assert_eq!(heif_area(b), 4032 * 3024);
        assert_eq!(heif_area(b"nada"), 0);
    }
    /// El códec WebP de Windows con y sin alfa, sin pasar por ffmpeg más que para crear la muestra.
    #[test]
    fn webp_con_el_codec_de_windows() {
        if !ffmpeg::can_webp() { return; }
        let dir = std::env::temp_dir().join(format!("islet-webp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::err::test_ctx(&Default::default(), |ctx| {
            let wic = Wic::new().unwrap();
            let (w, h) = (1500u32, 1100u32);
            for fmt in [Fmt::Bgr, Fmt::Bgra] {
                let px: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255 - (x / 100 % 2 * 155) as u8].into_iter().take(fmt.bytes() as usize))).collect();
                let p = dir.join("m.webp");
                ffmpeg::webp(w, h, fmt, &p, ctx, |write| write(&px)).unwrap();
                let Ok(d) = wic.open(&p) else { return };
                for _ in 0..3 {
                    let img = wic.frame(&d, 0, ctx).unwrap();
                    assert_eq!((img.w, img.h, img.fmt), (w, h, fmt));
                    let mut got = Vec::new();
                    wic.bands(&img, Plane::Native, ctx, |r, _, _| { got.extend_from_slice(r); Ok(()) }).unwrap();
                    let err = got.iter().zip(&px).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>() / px.len() as u64;
                    assert!(got.len() == px.len() && err < 4, "{fmt:?} error medio {err}");
                }
            }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn franjas_acotadas() {
        assert_eq!(band(4), 1024);
        assert_eq!(band(100_000_000), 16);
    }
}
