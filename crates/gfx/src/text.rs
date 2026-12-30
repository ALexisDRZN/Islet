//! Texto con DirectWrite: estilo, maquetado y su caché.
use crate::{cache::Cache, geom::Color, page::Page};
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use windows::core::{w, Interface, Result, BOOL, PCWSTR};
use windows::Win32::Graphics::DirectWrite::*;

/// Alto de línea y línea base, en múltiplos del tamaño. La base está puesta para que las mayúsculas y los
/// números queden centrados en su línea: así un texto centrado cuadra con el icono de al lado.
pub const LINE_HEIGHT: f32 = 1.33;
const BASELINE: f32 = LINE_HEIGHT / 2.0 + 0.35;
/// Tope por línea: un texto del portapapeles puede medir megas y aquí solo se ve el principio.
const MAX_CHARS_PER_LINE: usize = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weight {
    #[default]
    Regular,
    Medium,
    Semibold,
    Bold,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// Estilo de texto. Se puede escribir como literal con `..Text::default()` o encadenando:
/// `Text::new(13.0, blanco).weight(Weight::Semibold).center().lines(2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Text {
    pub size: f32,
    pub weight: Weight,
    pub color: Color,
    pub align: Align,
    /// Máximo de líneas; lo que no cabe termina en puntos suspensivos. Con 1 no hay saltos de línea.
    pub lines: u32,
    /// Números de ancho fijo, para relojes y contadores.
    pub tabular: bool,
    /// false: centrado en vertical dentro del rectángulo. true: pegado arriba.
    pub top: bool,
}

impl Default for Text {
    fn default() -> Self {
        Self { size: 13.0, weight: Weight::Regular, color: Color::WHITE, align: Align::Start, lines: 1, tabular: false, top: false }
    }
}
impl Text {
    pub fn new(size: f32, color: Color) -> Self {
        Self { size, color, ..Self::default() }
    }
    pub fn weight(self, weight: Weight) -> Self {
        Self { weight, ..self }
    }
    pub fn color(self, color: Color) -> Self {
        Self { color, ..self }
    }
    pub fn center(self) -> Self {
        Self { align: Align::Center, ..self }
    }
    pub fn end(self) -> Self {
        Self { align: Align::End, ..self }
    }
    pub fn lines(self, lines: u32) -> Self {
        Self { lines, ..self }
    }
    pub fn tabular(self) -> Self {
        Self { tabular: true, ..self }
    }
    pub fn top(self) -> Self {
        Self { top: true, ..self }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    size: u32,
    width: u32,
    lines: u32,
    weight: Weight,
    align: Align,
    tabular: bool,
}
pub(crate) struct Layout {
    pub layout: IDWriteTextLayout,
    pub width: f32,
    pub height: f32,
}

pub(crate) struct Fonts {
    factory: IDWriteFactory,
    /// Colección con ejes variables: da el peso Medium real y el tamaño óptico.
    variable: Option<(IDWriteFactory6, IDWriteFontCollection2)>,
    /// Familias para letra normal y grande si no hay ejes variables.
    names: (PCWSTR, PCWSTR),
    tabular: Option<IDWriteTypography>,
    pub params: Option<IDWriteRenderingParams>,
    formats: RefCell<Cache<(u32, Weight), (IDWriteTextFormat, IDWriteInlineObject)>>,
    layouts: RefCell<Cache<Key, Rc<Layout>>>,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let variable = factory.cast::<IDWriteFactory6>().ok().and_then(|f| {
                let c = f.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC).ok()?;
                has(&c, w!("Segoe UI Variable")).then_some((f, c))
            });
            let mut c = None;
            factory.GetSystemFontCollection(&mut c, false)?;
            let named = c.is_some_and(|c| has(&c, w!("Segoe UI Variable Text")) && has(&c, w!("Segoe UI Variable Display")));
            let names = if named { (w!("Segoe UI Variable Text"), w!("Segoe UI Variable Display")) } else { (w!("Segoe UI"), w!("Segoe UI")) };
            let tabular = factory.CreateTypography().ok().filter(|t| t.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 }).is_ok());
            // Valores fijos: que la letra no dependa de cómo tenga ClearType cada PC.
            let params = factory
                .cast::<IDWriteFactory3>()
                .and_then(|f| f.CreateCustomRenderingParams(1.8, 0.5, 0.5, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC, DWRITE_GRID_FIT_MODE_DEFAULT))
                .and_then(|p| p.cast())
                .ok();
            Ok(Self { factory, variable, names, tabular, params, formats: RefCell::new(Cache::new(64)), layouts: RefCell::new(Cache::new(400)) })
        }
    }
    pub fn clear(&self) {
        self.layouts.borrow_mut().clear();
        self.formats.borrow_mut().clear();
    }
    fn format(&self, size: f32, weight: Weight) -> Result<(IDWriteTextFormat, IDWriteInlineObject)> {
        let key = (size.to_bits(), weight);
        if let Some(f) = self.formats.borrow_mut().get(&key) {
            return Ok(f);
        }
        let wght = match weight {
            Weight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        };
        unsafe {
            let f: IDWriteTextFormat = match &self.variable {
                Some((f6, c)) => {
                    let axes = [DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: wght.0 as f32 }];
                    let f = f6.CreateTextFormat(w!("Segoe UI Variable"), c, &axes, size, w!("es"))?;
                    f.SetAutomaticFontAxes(DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE)?;
                    f.cast()?
                }
                None => {
                    let name = if size < 20.0 { self.names.0 } else { self.names.1 };
                    self.factory.CreateTextFormat(name, None::<&IDWriteFontCollection>, wght, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("es"))?
                }
            };
            // Interlineado fijo: un emoji o una letra de otra fuente no mueve el renglón.
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * LINE_HEIGHT, size * BASELINE)?;
            let sign = self.factory.CreateEllipsisTrimmingSign(&f)?;
            self.formats.borrow_mut().put(key, (f.clone(), sign.clone()), 1);
            Ok((f, sign))
        }
    }
    pub fn layout(&self, text: &str, max_w: f32, t: &Text) -> Result<Rc<Layout>> {
        let lines = t.lines.max(1);
        let size = if t.size.is_finite() { t.size.clamp(1.0, 1000.0) } else { 13.0 };
        let width = max_w.clamp(0.0, 1e5);
        let key = Key { text: prepare(text, lines).into_owned(), size: size.to_bits(), width: width.to_bits(), lines, weight: t.weight, align: t.align, tabular: t.tabular };
        if let Some(l) = self.layouts.borrow_mut().get(&key) {
            return Ok(l);
        }
        let l = Rc::new(unsafe { self.build(&key, size, width, t)? });
        self.layouts.borrow_mut().put(key, l.clone(), 1);
        Ok(l)
    }
    unsafe fn build(&self, key: &Key, size: f32, width: f32, t: &Text) -> Result<Layout> {
        let (format, sign) = self.format(size, t.weight)?;
        let utf16: Vec<u16> = key.text.encode_utf16().collect();
        let line = size * LINE_HEIGHT;
        // Centésimas de holgura: un rectángulo sacado de `measure` no debe acabar en puntos suspensivos.
        let l = self.factory.CreateTextLayout(&utf16, &format, width + 0.05, line * key.lines as f32 + 0.5)?;
        l.SetWordWrapping(if key.lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
        l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
        l.SetTextAlignment(match t.align {
            Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        if let (true, Some(ty)) = (t.tabular, &self.tabular) {
            l.SetTypography(ty, DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 })?;
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        l.GetMetrics(&mut m)?;
        Ok(Layout { layout: l, width: m.width, height: m.lineCount.clamp(1, key.lines) as f32 * line })
    }
    pub fn page(&self, text: &str, w: f32, t: &Text) -> Result<Page> {
        let (format, _) = self.format(t.size, t.weight)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let l = self.factory.CreateTextLayout(&utf16, &format, w.max(1.0), 0.0)?;
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            Page::new(l, text, t.size * LINE_HEIGHT)
        }
    }
    #[cfg(test)]
    pub fn cached(&self) -> usize {
        self.layouts.borrow().len()
    }
}

unsafe fn has(c: &IDWriteFontCollection, name: PCWSTR) -> bool {
    let (mut i, mut ok) = (0, BOOL(0));
    c.FindFamilyName(name, &mut i, &mut ok).is_ok() && ok.as_bool()
}

/// Recorta lo que no se va a ver y, si es de un renglón, cambia saltos y tabuladores por espacios.
fn prepare(s: &str, lines: u32) -> Cow<'_, str> {
    let max = MAX_CHARS_PER_LINE * lines as usize;
    let cut = s.char_indices().nth(max).map(|(i, _)| i);
    let s = &s[..cut.unwrap_or(s.len())];
    let mut out = if lines == 1 && s.contains(|c: char| c.is_control()) {
        Cow::Owned(s.split(|c: char| c.is_control()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" "))
    } else {
        Cow::Borrowed(s)
    };
    if cut.is_some() {
        out.to_mut().push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepara_texto() {
        assert_eq!(prepare("hola\r\nqué\ttal", 1), "hola qué tal");
        assert_eq!(prepare("a\nb", 2), "a\nb");
        let t = prepare(&"ñ".repeat(5000), 1).into_owned();
        assert_eq!(t.chars().count(), MAX_CHARS_PER_LINE + 1);
        assert!(t.ends_with('…'));
    }
    #[test]
    fn mide() {
        let f = Fonts::new().unwrap();
        let t = Text::new(13.0, Color::WHITE);
        let a = f.layout("Música", 1e4, &t).unwrap();
        assert!(a.width > 30.0 && a.width < 60.0 && (a.height - 13.0 * LINE_HEIGHT).abs() < 0.01);
        // Cabe en su propia medida, sin recortarse.
        assert_eq!(f.layout("Música", a.width, &t).unwrap().width, a.width);
        assert!(f.layout("Un título larguísimo que no cabe", 80.0, &t).unwrap().width <= 80.1);
        let p = "Un párrafo que ocupa bastantes renglones ".repeat(6);
        assert!((f.layout(&p, 150.0, &t.lines(3)).unwrap().height - 3.0 * 13.0 * LINE_HEIGHT).abs() < 0.01);
        let n = Text::new(30.0, Color::WHITE).tabular();
        let anchos: Vec<f32> = ["11:11", "00:00", "48:36"].iter().map(|s| f.layout(s, 1e4, &n).unwrap().width).collect();
        assert!((anchos[0] - anchos[1]).abs() < 0.6 && (anchos[1] - anchos[2]).abs() < 0.6, "{anchos:?}");
        if f.variable.is_some() {
            let w = [Weight::Regular, Weight::Medium, Weight::Semibold, Weight::Bold].map(|w| f.layout("Ancho según el peso", 1e4, &t.weight(w)).unwrap().width);
            assert!(w.windows(2).all(|p| p[1] > p[0]), "cada peso es distinto: {w:?}");
        }
        assert!(f.layout("", 10.0, &t).unwrap().width == 0.0);
        let antes = f.cached();
        f.layout("Música", 1e4, &t).unwrap();
        assert_eq!(f.cached(), antes);
        f.clear();
        assert_eq!(f.cached(), 0);
    }
}
