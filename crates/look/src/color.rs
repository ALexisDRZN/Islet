//! Color de 8 bits para guardar y compartir, y el selector HSV. Lógica pura salvo `Picker::draw`.
use islet_gfx::{Canvas, Color, Rect};
use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(v: u32) -> Self {
        Self((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    /// Seis cifras hexadecimales, con o sin `#`. Nada más.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.strip_prefix('#').unwrap_or(s);
        // `from_str_radix` aceptaría un signo.
        (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Self::hex(u32::from_str_radix(s, 16).unwrap_or(0)))
    }
}
/// `RRGGBB`.
impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}
impl From<Rgb> for Color {
    fn from(c: Rgb) -> Self {
        Self::rgb(c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0)
    }
}
impl From<Color> for Rgb {
    fn from(c: Color) -> Self {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(q(c.r), q(c.g), q(c.b))
    }
}
impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&format_args!("#{self}"))
    }
}
impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).ok_or_else(|| D::Error::custom("color no válido"))
    }
}

/// Tono en vueltas (0..1), saturación y valor 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}
impl From<Hsv> for Color {
    fn from(c: Hsv) -> Self {
        let f = |n: f32| {
            let k = (n + c.h * 6.0).rem_euclid(6.0);
            c.v - c.v * c.s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Self::rgb(f(5.0), f(3.0), f(1.0))
    }
}
impl From<Color> for Hsv {
    fn from(c: Color) -> Self {
        let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let d = max - min;
        let h = match () {
            _ if d < 1e-6 => 0.0,
            _ if max == c.r => ((c.g - c.b) / d).rem_euclid(6.0),
            _ if max == c.g => (c.b - c.r) / d + 2.0,
            _ => (c.r - c.g) / d + 4.0,
        };
        Self { h: h / 6.0, s: if max > 0.0 { d / max } else { 0.0 }, v: max }
    }
}

/// Selector de color: un cuadro (saturación y valor) y una barra de tonos. Guarda HSV y no RGB: así el tono no se
/// pierde al pasar por negro o por gris.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picker {
    pub hsv: Hsv,
}
impl Picker {
    pub fn new(c: Rgb) -> Self {
        Self { hsv: Color::from(c).into() }
    }
    pub fn color(&self) -> Rgb {
        Color::from(self.hsv).into()
    }
    /// Color escrito a mano. Si es gris o negro conserva el tono de antes.
    pub fn set(&mut self, c: Rgb) {
        let new: Hsv = Color::from(c).into();
        self.hsv = Hsv { h: if new.s > 0.0 { new.h } else { self.hsv.h }, ..new };
    }
    /// Arrastre dentro del cuadro; fuera de él se queda en la orilla.
    pub fn drag_area(&mut self, area: Rect, x: f32, y: f32) {
        self.hsv.s = ((x - area.x) / area.w.max(1.0)).clamp(0.0, 1.0);
        self.hsv.v = 1.0 - ((y - area.y) / area.h.max(1.0)).clamp(0.0, 1.0);
    }
    pub fn drag_hue(&mut self, bar: Rect, x: f32) {
        // El final de la barra es el mismo rojo del principio: no debe dar la vuelta con el botón apretado.
        self.hsv.h = ((x - bar.x) / bar.w.max(1.0)).clamp(0.0, 0.9999);
    }
    /// Teclado: pasos en tono (da la vuelta), saturación y valor.
    pub fn nudge(&mut self, h: f32, s: f32, v: f32) {
        self.hsv.h = (self.hsv.h + h).rem_euclid(1.0);
        self.hsv.s = (self.hsv.s + s).clamp(0.0, 1.0);
        self.hsv.v = (self.hsv.v + v).clamp(0.0, 1.0);
    }
    /// Centro de la marca dentro del cuadro.
    pub fn knob(&self, area: Rect) -> (f32, f32) {
        (area.x + self.hsv.s * area.w, area.y + (1.0 - self.hsv.v) * area.h)
    }
    pub fn hue_knob(&self, bar: Rect) -> (f32, f32) {
        (bar.x + self.hsv.h * bar.w, bar.y + bar.h / 2.0)
    }
    pub fn draw(&self, c: &Canvas, area: Rect, bar: Rect) {
        let pure = Color::from(Hsv { s: 1.0, v: 1.0, ..self.hsv });
        c.fill_gradient(area, 10.0, Color::WHITE, pure, 0.0);
        c.fill_gradient(area, 10.0, Color::BLACK.alpha(0.0), Color::BLACK, 90.0);
        c.clip_round(bar, bar.h / 2.0, |c| {
            for (i, r) in bar.columns(6, 0.0).enumerate() {
                let at = |n: usize| Color::from(Hsv { h: n as f32 / 6.0, s: 1.0, v: 1.0 });
                // Medio píxel de más: que no se vean las juntas.
                c.fill_gradient(Rect { w: r.w + 0.5, ..r }, 0.0, at(i), at(i + 1), 0.0);
            }
        });
        for (at, r, fill) in [(self.knob(area), 8.0, Color::from(self.hsv)), (self.hue_knob(bar), bar.h / 2.0 + 2.0, pure)] {
            c.circle(at, r + 1.0, Color::BLACK.alpha(0.35));
            c.circle(at, r, Color::WHITE);
            c.circle(at, r - 2.2, fill);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hexadecimal_estricto() {
        assert_eq!(Rgb::parse("#0c0D0f"), Some(Rgb(12, 13, 15)));
        assert_eq!(Rgb(12, 13, 15).to_string(), "0C0D0F");
        for s in ["", "#", "12345", "1234567", "+12345", "-12345", "12 456", "ñ2345", "##12345", "rgb(1)"] {
            assert_eq!(Rgb::parse(s), None, "{s}");
        }
        assert_eq!(serde_json::to_string(&Rgb(255, 0, 1)).unwrap(), "\"#FF0001\"");
        assert!(serde_json::from_str::<Rgb>("\"rojo\"").is_err());
    }
    #[test]
    fn hsv_ida_y_vuelta() {
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(17) {
                for b in (0..=255).step_by(15) {
                    let c = Rgb(r as u8, g as u8, b as u8);
                    assert_eq!(Picker::new(c).color(), c);
                }
            }
        }
    }
    #[test]
    fn el_tono_sobrevive_al_negro() {
        let mut p = Picker::new(Rgb(20, 90, 200));
        let h = p.hsv.h;
        let area = Rect::new(10.0, 10.0, 100.0, 50.0);
        p.drag_area(area, -50.0, 900.0);
        assert_eq!((p.color(), p.hsv.h), (Rgb(0, 0, 0), h));
        p.set(Rgb(128, 128, 128));
        assert_eq!(p.hsv.h, h);
        p.drag_area(area, 110.0, 10.0);
        assert_eq!(p.knob(area), (110.0, 10.0));
        p.drag_hue(area, 999.0);
        assert!(p.hsv.h < 1.0);
        p.nudge(0.1, 0.5, -2.0);
        assert!(p.hsv.h < 0.2 && p.hsv.s == 1.0 && p.hsv.v == 0.0);
    }
}
