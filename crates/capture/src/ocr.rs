//! Texto de una imagen con el reconocedor que trae Windows. Todo ocurre en la PC.
use crate::image;
use islet_core::Pixels;
use islet_gfx::Rect;
use windows::{core::HSTRING, Globalization::Language, Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap}, Media::Ocr::OcrEngine, Storage::Streams::DataWriter};

/// Texto con la posición de cada palabra, en píxeles de la imagen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrText {
    pub lines: Vec<Vec<Word>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub rect: Rect,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrLanguage {
    /// `es-MX`
    pub tag: String,
    pub name: String,
}

impl OcrText {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.lines.iter().flatten()
    }
    /// Todo, con sus renglones.
    pub fn text(&self) -> String {
        self.range(0, usize::MAX)
    }
    /// De la palabra `a` a la `b`, ambas incluidas, en orden de lectura y con sus renglones.
    pub fn range(&self, a: usize, b: usize) -> String {
        let (a, b) = (a.min(b), a.max(b));
        let (mut out, mut i) = (String::new(), 0);
        for line in &self.lines {
            let mut first = true;
            for w in line {
                if (a..=b).contains(&i) {
                    if first && !out.is_empty() {
                        out.push('\n');
                    } else if !first && spaced(&out, &w.text) {
                        out.push(' ');
                    }
                    out += &w.text;
                    first = false;
                }
                i += 1;
            }
        }
        out
    }
    /// Palabra más cercana a un punto, prefiriendo la del mismo renglón: así se arrastra como en un texto normal.
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let away = |v: f32, a: f32, b: f32| (a - v).max(v - b).max(0.0);
        self.words().enumerate().map(|(i, w)| (i, away(y, w.rect.y, w.rect.bottom()) * 4.0 + away(x, w.rect.x, w.rect.right()))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0)
    }
}
/// El chino y el japonés no separan palabras; Windows devuelve cada signo suelto.
fn spaced(before: &str, after: &str) -> bool {
    let wide = |c: Option<char>| c.is_some_and(|c| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF));
    !(wide(before.chars().last()) && wide(after.chars().next()))
}

/// Idiomas con reconocimiento instalado. Se añaden en Configuración > Hora e idioma > Idioma.
pub fn languages() -> Vec<OcrLanguage> {
    let list = || -> windows::core::Result<Vec<OcrLanguage>> {
        OcrEngine::AvailableRecognizerLanguages()?.into_iter().map(|l| Ok(OcrLanguage { tag: l.LanguageTag()?.to_string_lossy(), name: l.NativeName()?.to_string_lossy() })).collect()
    };
    list().unwrap_or_default()
}

/// Reconoce en `language`, o en los idiomas del usuario. Tarda: fuera del hilo de la interfaz y con COM multihilo.
pub fn recognize(p: &Pixels, language: Option<&str>) -> Result<OcrText, String> {
    let engine = language.and_then(|t| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(t)).ok()?).ok())
        .or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok())
        .or_else(|| OcrEngine::TryCreateFromLanguage(&OcrEngine::AvailableRecognizerLanguages().ok()?.into_iter().next()?).ok())
        .ok_or("Windows no tiene instalado ningún idioma para reconocer texto.")?;
    let fail = |e: windows::core::Error| format!("Windows no pudo leer el texto (0x{:08X}).", e.code().0);
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let side = p.width.max(p.height);
    if side > max {
        return Err("La imagen es demasiado grande para leer su texto; elige una zona.".into());
    }
    // La letra de pantalla mide unos 12 px y el reconocedor acierta más con el doble o el triple.
    let zoom = (max / side).min(if p.height < 200 { 3 } else { 2 }).min((24_000_000 / (p.width as u64 * p.height as u64).max(1)).isqrt() as u32).max(1);
    let big;
    let q = if zoom > 1 {
        big = image::enlarge(p, zoom);
        &big
    } else {
        p
    };
    let run = || -> windows::core::Result<OcrText> {
        let w = DataWriter::new()?;
        w.WriteBytes(&q.data)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Bgra8, q.width as i32, q.height as i32)?;
        let k = 1.0 / zoom as f32;
        let mut out = OcrText::default();
        for l in engine.RecognizeAsync(&bmp)?.join()?.Lines()? {
            let words = l.Words()?.into_iter().map(|w| {
                let r = w.BoundingRect()?;
                Ok(Word { text: w.Text()?.to_string_lossy(), rect: Rect::new(r.X * k, r.Y * k, r.Width * k, r.Height * k) })
            }).collect::<windows::core::Result<Vec<_>>>()?;
            if !words.is_empty() {
                out.lines.push(words);
            }
        }
        Ok(out)
    };
    run().map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_gfx::{Color, Gfx, Text};
    fn word(t: &str, x: f32, y: f32) -> Word {
        Word { text: t.into(), rect: Rect::new(x, y, 40.0, 10.0) }
    }
    #[test]
    fn seleccion_por_palabras() {
        let t = OcrText { lines: vec![vec![word("uno", 0.0, 0.0), word("dos", 50.0, 0.0)], vec![word("tres", 0.0, 20.0)], vec![word("日", 0.0, 40.0), word("本", 50.0, 40.0)]] };
        assert_eq!(t.text(), "uno dos\ntres\n日本");
        assert_eq!(t.range(2, 1), "dos\ntres");
        assert_eq!(t.nearest(300.0, 5.0), Some(1), "a la derecha del renglón");
        assert_eq!(t.nearest(45.0, 24.0), Some(2));
        assert_eq!(OcrText::default().nearest(0.0, 0.0), None);
    }
    #[test]
    fn lee_texto_dibujado() {
        let _com = crate::os::Com::new();
        if languages().is_empty() {
            eprintln!("sin idiomas de reconocimiento en esta PC: prueba omitida");
            return;
        }
        let p = Gfx::new_warp().unwrap().render_to_pixels(420, 90, 1.0, |c| {
            c.fill_round(c.bounds(), 0.0, Color::WHITE);
            let t = Text::new(14.0, Color::BLACK);
            c.text("Reunión el martes a las 18:30", Rect::new(10.0, 10.0, 400.0, 24.0), &t);
            c.text("Traer el informe y dos copias", Rect::new(10.0, 44.0, 400.0, 24.0), &t);
        }).unwrap();
        let t = recognize(&p, None).unwrap();
        assert_eq!(t.lines.len(), 2, "{:?}", t.text());
        assert!(t.text().contains("martes a las 18:30") && t.text().contains("informe y dos copias"), "{:?}", t.text());
        let first = &t.lines[0][0].rect;
        assert!((first.x - 10.0).abs() < 6.0 && first.y > 8.0 && first.bottom() < 40.0, "{first:?}");
    }
}
