//! Texto de varios renglones que se edita: dónde cae cada letra y qué letra hay en cada punto.
//! Hacia fuera todo va en caracteres; DirectWrite cuenta en UTF-16.
use crate::geom::Rect;
use windows::core::{Result, BOOL};
use windows::Win32::Graphics::DirectWrite::*;

pub struct Page {
    layout: IDWriteTextLayout,
    /// Dónde empieza cada carácter, en UTF-16, y dónde acaba el último.
    starts: Vec<u32>,
    line: f32,
    height: f32,
}
impl Page {
    pub(crate) fn new(layout: IDWriteTextLayout, text: &str, line: f32) -> Result<Self> {
        let mut starts = vec![0];
        let mut at = 0;
        starts.extend(text.chars().map(|c| {
            at += c.len_utf16() as u32;
            at
        }));
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m)? };
        Ok(Self { layout, starts, line, height: m.lineCount.max(1) as f32 * line })
    }
    pub(crate) fn layout(&self) -> &IDWriteTextLayout {
        &self.layout
    }
    pub fn height(&self) -> f32 {
        self.height
    }
    pub fn line(&self) -> f32 {
        self.line
    }
    /// Esquina de arriba del cursor puesto antes del carácter `n`.
    pub fn caret(&self, n: usize) -> (f32, f32) {
        let at = self.starts[n.min(self.starts.len() - 1)];
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.layout.HitTestTextPosition(at, false, &mut x, &mut y, &mut m) };
        (x, (y / self.line).round() * self.line)
    }
    /// Carácter ante el que queda el cursor al hacer clic ahí.
    pub fn at(&self, x: f32, y: f32) -> usize {
        let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let y = y.clamp(0.0, (self.height - 1.0).max(0.0));
        if unsafe { self.layout.HitTestPoint(x, y, &mut after, &mut inside, &mut m) }.is_err() {
            return 0;
        }
        let at = m.textPosition + if after.as_bool() { m.length } else { 0 };
        self.starts.partition_point(|s| *s < at).min(self.starts.len() - 1)
    }
    /// Los rectángulos que cubren de `a` a `b`, uno por renglón.
    pub fn marks(&self, a: usize, b: usize) -> Vec<Rect> {
        let last = self.starts.len() - 1;
        let (a, b) = (self.starts[a.min(last)], self.starts[b.min(last)]);
        if a >= b {
            return Vec::new();
        }
        let mut n = 0;
        let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); 16];
        unsafe {
            if self.layout.HitTestTextRange(a, b - a, 0.0, 0.0, Some(&mut v), &mut n).is_err() && n as usize > v.len() {
                v.resize(n as usize, Default::default());
                let _ = self.layout.HitTestTextRange(a, b - a, 0.0, 0.0, Some(&mut v), &mut n);
            }
        }
        v.truncate(n as usize);
        // Un renglón vacío también se nota seleccionado.
        v.into_iter().map(|m| Rect::new(m.left, m.top, m.width.max(4.0), self.line)).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{text::Fonts, Color, Text};
    #[test]
    fn letras_y_puntos() {
        let f = Fonts::new().unwrap();
        let t = Text::new(13.0, Color::WHITE);
        let p = f.page("Hola 😀 a\nsegundo renglón\n", 400.0, &t).unwrap();
        assert!((p.height() - 3.0 * p.line()).abs() < 0.1);
        assert_eq!(p.caret(0), (0.0, 0.0));
        // Ida y vuelta, también tras un emoji (dos unidades en UTF-16) y en otro renglón.
        for n in [0, 3, 6, 8, 9, 14, 24] {
            let (x, y) = p.caret(n);
            assert_eq!(p.at(x + 0.1, y + 3.0), n, "{n}");
        }
        assert_eq!(p.caret(25), (0.0, 2.0 * p.line()));
        assert_eq!((p.at(-50.0, -50.0), p.at(900.0, 900.0)), (0, 25));
        assert_eq!((p.marks(0, 25).len(), p.marks(3, 3).len()), (2, 0));
        let long = f.page(&"palabra ".repeat(200), 200.0, &t).unwrap();
        assert!(long.marks(0, 1600).len() > 16 && long.height() > 20.0 * long.line());
        assert_eq!(f.page("", 100.0, &t).unwrap().caret(0), (0.0, 0.0));
    }
}
