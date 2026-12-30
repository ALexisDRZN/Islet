//! Geometría y color en píxeles lógicos. Lógica pura.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    /// Rectángulo de `w`x`h` con centro en `(cx, cy)`.
    pub fn centered_at(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self::new(cx - w / 2.0, cy - h / 2.0, w, h)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    /// Incluye el borde izquierdo y superior, no el derecho ni el inferior.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Negativo = agrandar. Nunca da tamaños negativos: colapsa hacia el centro.
    pub fn inset(&self, d: f32) -> Self {
        self.inset_xy(d, d)
    }
    pub fn inset_xy(&self, dx: f32, dy: f32) -> Self {
        let (dx, dy) = (dx.min(self.w / 2.0), dy.min(self.h / 2.0));
        Self::new(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy)
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    /// Rectángulo de `w`x`h` centrado dentro de este.
    pub fn centered(&self, w: f32, h: f32) -> Self {
        let (cx, cy) = self.center();
        Self::centered_at(cx, cy, w, h)
    }
    /// El mayor rectángulo de proporción `w:h` que cabe dentro, centrado.
    pub fn contain(&self, w: f32, h: f32) -> Self {
        let k = (self.w / w.max(1e-3)).min(self.h / h.max(1e-3));
        self.centered(w * k, h * k)
    }
    /// Corta `n` de la izquierda y lo devuelve; `self` queda con el resto.
    pub fn cut_left(&mut self, n: f32) -> Self {
        let n = n.clamp(0.0, self.w.max(0.0));
        let r = Self::new(self.x, self.y, n, self.h);
        self.x += n;
        self.w -= n;
        r
    }
    pub fn cut_right(&mut self, n: f32) -> Self {
        let n = n.clamp(0.0, self.w.max(0.0));
        self.w -= n;
        Self::new(self.right(), self.y, n, self.h)
    }
    pub fn cut_top(&mut self, n: f32) -> Self {
        let n = n.clamp(0.0, self.h.max(0.0));
        let r = Self::new(self.x, self.y, self.w, n);
        self.y += n;
        self.h -= n;
        r
    }
    pub fn cut_bottom(&mut self, n: f32) -> Self {
        let n = n.clamp(0.0, self.h.max(0.0));
        self.h -= n;
        Self::new(self.x, self.bottom(), self.w, n)
    }
    /// `n` columnas iguales separadas por `gap`.
    pub fn columns(self, n: usize, gap: f32) -> impl Iterator<Item = Rect> {
        let w = ((self.w - gap * n.saturating_sub(1) as f32) / n.max(1) as f32).max(0.0);
        (0..n).map(move |i| Rect::new(self.x + i as f32 * (w + gap), self.y, w, self.h))
    }
    /// `n` filas iguales separadas por `gap`.
    pub fn rows(self, n: usize, gap: f32) -> impl Iterator<Item = Rect> {
        let h = ((self.h - gap * n.saturating_sub(1) as f32) / n.max(1) as f32).max(0.0);
        (0..n).map(move |i| Rect::new(self.x, self.y + i as f32 * (h + gap), self.w, h))
    }
    pub fn lerp(&self, o: &Self, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self::new(m(self.x, o.x), m(self.y, o.y), m(self.w, o.w), m(self.h, o.h))
    }
}

/// Color sRGB con alfa sin premultiplicar, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    pub const CLEAR: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }
    /// `0xRRGGBB`, opaco.
    pub const fn hex(v: u32) -> Self {
        Self::rgb(((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0)
    }
    /// Multiplica el alfa actual: `c.alpha(0.5).alpha(0.5)` queda en 0.25.
    pub fn alpha(self, f: f32) -> Self {
        Self { a: (self.a * f).clamp(0.0, 1.0), ..self }
    }
    /// `t` = 0 da `self`; `t` = 1 da `other`.
    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self { r: m(self.r, other.r), g: m(self.g, other.g), b: m(self.b, other.b), a: m(self.a, other.a) }
    }
    /// Luminancia relativa WCAG (ignora el alfa).
    pub fn luminance(self) -> f32 {
        let l = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(self.r) + 0.7152 * l(self.g) + 0.0722 * l(self.b)
    }
    /// Contraste WCAG entre dos colores opacos, 1..21. AA pide 4.5 para texto normal.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

impl From<[f32; 3]> for Color {
    fn from(c: [f32; 3]) -> Self {
        Self::rgb(c[0], c[1], c[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cortes_suman_el_total() {
        let mut r = Rect::new(10.0, 20.0, 100.0, 50.0);
        let a = r.cut_left(30.0);
        let b = r.cut_right(20.0);
        assert_eq!((a.x, a.w, r.x, r.w, b.x, b.w), (10.0, 30.0, 40.0, 50.0, 90.0, 20.0));
        let t = r.cut_top(10.0);
        let d = r.cut_bottom(1000.0);
        assert_eq!((t.y, t.h, d.y, d.h, r.h), (20.0, 10.0, 30.0, 40.0, 0.0));
    }
    #[test]
    fn columnas_y_contener() {
        let r = Rect::new(0.0, 0.0, 110.0, 10.0);
        let c: Vec<_> = r.columns(3, 10.0).collect();
        assert_eq!(c.len(), 3);
        assert!((c[2].right() - 110.0).abs() < 1e-3 && (c[0].w - 30.0).abs() < 1e-3);
        assert_eq!(r.columns(0, 5.0).count(), 0);
        let k = r.contain(1.0, 1.0);
        assert_eq!((k.x, k.y, k.w, k.h), (50.0, 0.0, 10.0, 10.0));
    }
    #[test]
    fn inset_no_se_invierte() {
        let r = Rect::new(0.0, 0.0, 10.0, 4.0).inset(3.0);
        assert_eq!((r.w, r.h, r.y), (4.0, 0.0, 2.0));
    }
    #[test]
    fn colores() {
        let c = Color::hex(0xFF8000);
        assert!((c.r - 1.0).abs() < 1e-6 && (c.g - 0.50196).abs() < 1e-4 && c.b == 0.0);
        assert!((Color::WHITE.contrast(Color::BLACK) - 21.0).abs() < 0.01);
        assert_eq!(Color::WHITE.alpha(0.5).alpha(0.5).a, 0.25);
        assert_eq!(Color::BLACK.mix(Color::WHITE, 2.0), Color::WHITE);
    }
}
