//! Texto de un PDF. lopdf aporta la decodificación de fuentes; aquí se reconstruyen palabras y renglones por posición.
use crate::{err::{Ctx, Res}, pdf};
use lopdf::{content::Content, Dictionary, Document, Encoding, Object, ObjectId, Permissions, DEFAULT_MAX_DECOMPRESSED_SIZE as LIMIT};
use std::{collections::HashMap, path::Path};

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
fn mul(a: M, b: M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}
enum Widths { Simple { first: i64, list: Vec<f64> }, Cid { map: HashMap<u32, f64>, default: f64 }, Guess(bool) }
struct Font<'a> { enc: Option<Encoding<'a>>, widths: Widths, scale: f64 }
impl<'a> Font<'a> {
    fn new(doc: &'a Document, d: &'a Dictionary) -> Self {
        let sub = d.get(b"Subtype").and_then(Object::as_name).unwrap_or_default();
        let nums = |o: &Object| o.as_array().map(|a| a.iter().map(|x| num(doc, x)).collect::<Vec<_>>()).unwrap_or_default();
        let widths = if sub == b"Type0" {
            let desc = d.get_deref(b"DescendantFonts", doc).and_then(Object::as_array).ok().and_then(|a| doc.dereference(a.first()?).ok()?.1.as_dict().ok());
            let mut map = HashMap::new();
            let list = desc.and_then(|d| d.get_deref(b"W", doc).ok()?.as_array().ok()).map(Vec::as_slice).unwrap_or_default();
            let mut i = 0;
            // Dos formas: `c [w1 w2 …]` y `c1 c2 w`.
            while i + 1 < list.len() {
                let first = num(doc, &list[i]) as u32;
                match doc.dereference(&list[i + 1]).map(|x| x.1) {
                    Ok(Object::Array(a)) => { map.extend(a.iter().enumerate().map(|(k, w)| (first.saturating_add(k as u32), num(doc, w)))); i += 2; }
                    Ok(last) if i + 2 < list.len() => { let (l, w) = (num(doc, last) as u32, num(doc, &list[i + 2])); map.extend((first..=l.min(first.saturating_add(65_535))).map(|c| (c, w))); i += 3; }
                    _ => break,
                }
            }
            Widths::Cid { map, default: desc.and_then(|d| d.get_deref(b"DW", doc).ok()).map_or(1000.0, |o| num(doc, o)) }
        } else {
            match d.get_deref(b"Widths", doc) {
                Ok(o) => Widths::Simple { first: d.get_deref(b"FirstChar", doc).and_then(Object::as_i64).unwrap_or(0), list: nums(o) },
                Err(_) => Widths::Guess(d.get(b"BaseFont").and_then(Object::as_name).is_ok_and(|n| n.starts_with(b"Courier"))),
            }
        };
        // Las Type3 miden en su propia escala.
        let scale = if sub == b"Type3" { d.get_deref(b"FontMatrix", doc).map(nums).ok().and_then(|m| m.first().copied()).unwrap_or(0.001) } else { 0.001 };
        Self { enc: d.get_font_encoding_with_limit(doc, LIMIT).ok(), widths, scale }
    }
    fn text(&self, b: &[u8]) -> String {
        let fallback = || "\u{FFFD}".repeat(if matches!(self.widths, Widths::Cid { .. }) { b.len() / 2 } else { b.len() });
        self.enc.as_ref().and_then(|e| e.bytes_to_string(b).ok()).unwrap_or_else(fallback)
    }
    /// (ancho en unidades de texto, número de códigos, espacios de un byte)
    fn measure(&self, b: &[u8]) -> (f64, f64, f64) {
        match &self.widths {
            Widths::Cid { map, default } => (b.as_chunks::<2>().0.iter().map(|c| map.get(&(u16::from_be_bytes(*c) as u32)).unwrap_or(default)).sum::<f64>() * 0.001, (b.len() / 2) as f64, 0.0),
            w => (b.iter().map(|&c| match w {
                Widths::Simple { first, list } => usize::try_from(c as i64 - first).ok().and_then(|i| list.get(i)).copied().unwrap_or(0.0),
                Widths::Guess(true) => 600.0,
                _ => match c { b'i' | b'l' | b'j' | b'.' | b',' | b'\'' | b' ' | b'!' | b':' | b';' | b'I' | b't' | b'f' => 270.0, b'm' | b'w' | b'M' | b'W' => 820.0, b'A'..=b'Z' => 690.0, b'r' | b'(' | b')' | b'-' => 333.0, _ => 556.0 },
            }).sum::<f64>() * self.scale, b.len() as f64, b.iter().filter(|&&c| c == b' ').count() as f64),
        }
    }
}
fn num(doc: &Document, o: &Object) -> f64 { doc.dereference(o).ok().and_then(|(_, o)| o.as_float_f64().ok()).unwrap_or(0.0) }

#[derive(Default)]
pub(crate) struct Lines { pub text: String, pub letters: usize, pub lost: usize, end: Option<(f64, f64, f64, f64)>, last: String }
impl Lines {
    /// `dir` es el ángulo del renglón; `along`/`across` su posición en ese eje.
    fn push(&mut self, s: &str, m: M, size: f64, width: f64) {
        if s.is_empty() { return; }
        let dir = m[1].atan2(m[0]);
        let (c, n) = (dir.cos(), dir.sin());
        let (along, across) = (m[4] * c + m[5] * n, m[5] * c - m[4] * n);
        if let Some((d, end, y, h)) = self.end {
            let tall = h.max(size);
            let gap = along - end;
            let same = (d - dir).abs() < 0.05 && (across - y).abs() < 0.5 * tall;
            if same && s == self.last && (gap + width).abs() < 0.3 * size { return; } // negrita simulada: el mismo texto dos veces
            if same && gap > -0.6 * tall {
                let spaced = self.text.ends_with([' ', '\t', '\n']) || s.starts_with(' ');
                if gap > 2.5 * tall { self.text.push('\t'); } else if gap > 0.17 * size && !spaced { self.text.push(' '); }
            } else {
                self.break_line();
                if (d - dir).abs() < 0.05 && y - across > 1.9 * tall && !self.text.ends_with("\n\n") { self.text.push('\n'); }
            }
        }
        for ch in s.chars() {
            match ch {
                '\u{FFFD}' => self.lost += 1,
                c if c.is_control() => continue,
                c if !c.is_whitespace() => self.letters += 1,
                _ => {}
            }
            match ch { 'ﬀ' => self.text.push_str("ff"), 'ﬁ' => self.text.push_str("fi"), 'ﬂ' => self.text.push_str("fl"), 'ﬃ' => self.text.push_str("ffi"), 'ﬄ' => self.text.push_str("ffl"), '\u{A0}' => self.text.push(' '), '\u{AD}' => self.text.push('-'), c => self.text.push(c) }
        }
        self.end = Some((dir, along + width, across, size));
        self.last = s.to_owned();
    }
    fn break_line(&mut self) {
        self.text.truncate(self.text.trim_end_matches([' ', '\t']).len());
        self.text.push('\n');
    }
}

#[derive(Clone)]
struct State { ctm: M, font: Option<Vec<u8>>, size: f64, tc: f64, tw: f64, tz: f64, tl: f64, ts: f64 }
/// Trabajo máximo por página, en bytes de contenido leído; cada formulario cuenta además `FORM`. Un PDF puede dibujar un formulario
/// dentro de sí mismo miles de millones de veces.
const BUDGET: i64 = 400 << 20;
const FORM: i64 = 16 << 10;
struct Reader<'a, 'c> { doc: &'a Document, out: Lines, images: usize, left: i64, ctx: &'c Ctx<'c> }
impl<'a> Reader<'a, '_> {
    fn run(&mut self, data: &[u8], res: &'a Dictionary, ctm: M, depth: u32) {
        self.left -= data.len() as i64 + FORM;
        if self.left < 0 || self.ctx.check().is_err() { return; }
        let doc = self.doc;
        let sub = |k: &[u8]| res.get_deref(k, doc).and_then(Object::as_dict).ok();
        let fonts: HashMap<Vec<u8>, Font> = sub(b"Font").into_iter().flat_map(|d| d.iter()).filter_map(|(k, v)| Some((k.clone(), Font::new(doc, doc.dereference(v).ok()?.1.as_dict().ok()?)))).collect();
        let Ok(content) = Content::decode(data) else { return };
        let mut s = State { ctm, font: None, size: 0.0, tc: 0.0, tw: 0.0, tz: 1.0, tl: 0.0, ts: 0.0 };
        let (mut stack, mut tm, mut line) = (Vec::new(), ID, ID);
        for op in &content.operations {
            let n = |i: usize| op.operands.get(i).and_then(|o| o.as_float_f64().ok()).unwrap_or(0.0);
            let m6 = || [n(0), n(1), n(2), n(3), n(4), n(5)];
            let next = |line: &mut M, tm: &mut M, x: f64, y: f64| { *line = mul([1.0, 0.0, 0.0, 1.0, x, y], *line); *tm = *line; };
            match op.operator.as_str() {
                "q" => if stack.len() < 256 { stack.push(s.clone()) },
                "Q" => if let Some(p) = stack.pop() { s = p },
                "cm" => s.ctm = mul(m6(), s.ctm),
                "BT" => { tm = ID; line = ID; }
                "Tf" => { s.font = op.operands.first().and_then(|o| o.as_name().ok()).map(<[u8]>::to_vec); s.size = n(1); }
                "Tc" => s.tc = n(0), "Tw" => s.tw = n(0), "Tz" => s.tz = n(0) / 100.0, "TL" => s.tl = n(0), "Ts" => s.ts = n(0),
                "Td" => next(&mut line, &mut tm, n(0), n(1)),
                "TD" => { s.tl = -n(1); next(&mut line, &mut tm, n(0), n(1)); }
                "Tm" => { line = m6(); tm = line; }
                "T*" => next(&mut line, &mut tm, 0.0, -s.tl),
                "Tj" | "'" | "\"" | "TJ" => {
                    if op.operator == "\"" { s.tw = n(0); s.tc = n(1); }
                    if matches!(op.operator.as_str(), "'" | "\"") { next(&mut line, &mut tm, 0.0, -s.tl); }
                    let Some(font) = s.font.as_ref().and_then(|f| fonts.get(f)) else { continue };
                    let Some(arg) = op.operands.last() else { continue };
                    for part in arg.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(arg)) {
                        let advance = if let Ok(b) = part.as_str() {
                            let (w, codes, spaces) = font.measure(b);
                            let w = (w * s.size + codes * s.tc + spaces * s.tw) * s.tz;
                            let at = mul(mul([1.0, 0.0, 0.0, 1.0, 0.0, s.ts], tm), s.ctm);
                            let k = (at[0] * at[0] + at[1] * at[1]).sqrt();
                            let tall = (at[2] * at[2] + at[3] * at[3]).sqrt() * s.size.abs();
                            self.out.push(&font.text(b), at, tall, w * k);
                            w
                        } else { -part.as_float_f64().unwrap_or(0.0) / 1000.0 * s.size * s.tz };
                        tm = mul([1.0, 0.0, 0.0, 1.0, advance, 0.0], tm);
                    }
                }
                "Do" => {
                    let Some(x) = op.operands.first().and_then(|o| o.as_name().ok()).and_then(|k| sub(b"XObject")?.get_deref(k, doc).ok()?.as_stream().ok()) else { continue };
                    match x.dict.get(b"Subtype").and_then(Object::as_name) {
                        Ok(b"Image") => self.images += 1,
                        Ok(b"Form") if depth < 8 && self.left > 0 => {
                            let m = x.dict.get_deref(b"Matrix", doc).and_then(Object::as_array).ok().filter(|a| a.len() == 6).map_or(ID, |a| std::array::from_fn(|i| num(doc, &a[i])));
                            let inner = x.dict.get_deref(b"Resources", doc).and_then(Object::as_dict).unwrap_or(res);
                            if let Ok(data) = x.get_plain_content_with_limit(LIMIT) { self.run(&data, inner, mul(m, s.ctm), depth + 1); }
                        }
                        _ => {}
                    }
                }
                "BI" => self.images += 1,
                _ => {}
            }
        }
    }
}
/// (texto, imágenes, si se leyó completa)
fn page(doc: &Document, id: ObjectId, ctx: &Ctx) -> (Lines, usize, bool) {
    let empty = Dictionary::new();
    let res = pdf::inherited(doc, id, b"Resources");
    let res = res.as_ref().and_then(|o| doc.dereference(o).ok()?.1.as_dict().ok()).unwrap_or(&empty);
    let mut r = Reader { doc, out: Lines::default(), images: 0, left: BUDGET, ctx };
    if let Ok(data) = doc.get_page_content_with_limit(id, LIMIT) { r.run(&data, res, ID, 0); }
    (r.out, r.images, r.left > 0)
}

/// ¿Las primeras páginas son solo imagen? Sirve para avisar antes de pasar a Word.
pub(crate) fn scanned(doc: &Document, ctx: &Ctx) -> bool {
    let pages: Vec<_> = doc.page_iter().take(5).map(|p| page(doc, p, ctx)).collect();
    pages.iter().all(|p| p.0.letters == 0) && pages.iter().any(|p| p.1 > 0)
}
pub(crate) fn extract(file: &Path, to: &Path, ctx: &Ctx) -> Res<()> {
    let doc = pdf::load(file, Permissions::COPYABLE)?;
    let ids: Vec<ObjectId> = doc.page_iter().collect();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let pages = crate::out::parallel(ids.len(), 4, || Ok(()), |_, i| {
        let p = page(&doc, ids[i], ctx);
        ctx.progress((done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1) as f32 / ids.len() as f32 * 0.95)?;
        Ok(p)
    })?;
    let letters: usize = pages.iter().map(|p| p.0.letters).sum();
    let lost: usize = pages.iter().map(|p| p.0.lost).sum();
    let blank = pages.iter().filter(|p| p.0.letters == 0 && p.1 > 0).count();
    if letters == 0 {
        return Err(if blank > 0 { "Este PDF es un escaneo: sus páginas son imágenes y no contienen texto que extraer." } else { "El PDF no contiene texto." }.into());
    }
    if lost * 2 > letters { return Err("Las letras de este PDF no se pueden pasar a texto: el archivo no incluye su tabla de caracteres.".into()); }
    if blank > 0 { (ctx.note)(format!("{blank} de {} páginas son solo imagen y no aportan texto.", ids.len())); }
    if lost > 0 { (ctx.note)("Algunos símbolos no se pudieron pasar a texto y aparecen como �.".into()); }
    if pages.iter().any(|p| !p.2) { (ctx.note)("Alguna página es demasiado compleja y su texto quedó incompleto.".into()); }
    let text = pages.iter().map(|p| p.0.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    std::fs::write(to, text.replace('\n', "\r\n") + "\r\n")?;
    ctx.progress(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{err::test_ctx, pdf::tests::{sample, text}};
    fn read(content: &str) -> String { let d = sample(&[content]); let id = d.get_pages()[&1]; test_ctx(&Default::default(), |c| page(&d, id, c).0.text) }
    #[test]
    fn palabras_y_renglones() {
        assert_eq!(read(&text("Hola mundo")), "Hola mundo");
        assert_eq!(read("BT /F1 10 Tf 20 100 Td [(Ho) 10 (la) -300 (mundo)] TJ 0 -12 Td (abajo) Tj 0 -30 Td (aparte) Tj ET"), "Hola mundo\nabajo\n\naparte");
        assert_eq!(read("BT /F1 10 Tf 1 0 0 1 20 100 Tm (Nombre) Tj 1 0 0 1 150 100 Tm (Edad) Tj ET"), "Nombre\tEdad");
    }
    #[test]
    fn girado_y_repetido() {
        assert_eq!(read("BT /F1 10 Tf 0 1 -1 0 50 20 Tm (Vertical) Tj ( junto) Tj ET"), "Vertical junto");
        assert_eq!(read("BT /F1 10 Tf 1 0 0 1 20 100 Tm (Negrita) Tj 1 0 0 1 20.2 100 Tm (Negrita) Tj ET"), "Negrita");
    }
    /// Un formulario que se dibuja 40 veces a sí mismo: 40^8 lecturas si no hubiera tope.
    #[test]
    fn formulario_recursivo_termina() {
        let mut d = sample(&["/X Do"]);
        let form = d.add_object(lopdf::Stream::new(lopdf::dictionary! { "Type" => "XObject", "Subtype" => "Form" }, (text("a") + &" /X Do".repeat(40)).into_bytes()));
        let id = d.get_pages()[&1];
        let font = d.get_dictionary(id).unwrap().get(b"Parent").unwrap().as_reference().unwrap();
        let font = d.get_dictionary(font).unwrap().get(b"Resources").unwrap().as_dict().unwrap().get(b"Font").unwrap().clone();
        let Ok(Object::Dictionary(page_dict)) = d.get_object_mut(id) else { panic!() };
        page_dict.set("Resources", lopdf::dictionary! { "Font" => font, "XObject" => lopdf::dictionary! { "X" => form } });
        let start = std::time::Instant::now();
        let (lines, _, whole) = test_ctx(&Default::default(), |c| page(&d, id, c));
        assert!(!whole && lines.letters > 0, "{}", lines.letters);
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    }
    #[test]
    fn contenido_roto_no_falla() {
        for c in ["", "BT (sin fuente) Tj ET", "Q Q Q ET", "BT /F1 Tf [ ] TJ ' \" Tj ET", "/Nada Do"] { let _ = read(c); }
    }
}
