//! Colores de cada tema, iguales a los de la isla, y los dibujos propios de este módulo.
use islet_core::Theme;
use islet_gfx::{Canvas, Color, Rect};

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub bg: Color,
    /// Fondo detrás de la imagen.
    pub well: Color,
    pub text: Color,
    pub muted: Color,
    /// Botón con el puntero encima, y botón elegido.
    pub fill: Color,
    pub fill2: Color,
    pub line: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub dark: bool,
}
impl Style {
    pub fn of(t: Theme) -> Self {
        let make = |bg, well, text, muted, tint, accent, on_accent| {
            let tint = Color::hex(tint);
            Self { bg: Color::hex(bg), well: Color::hex(well), text: Color::hex(text), muted: Color::hex(muted), fill: tint.alpha(0.07), fill2: tint.alpha(0.14), line: tint.alpha(0.10), edge: tint.alpha(0.14), accent: Color::hex(accent), on_accent: Color::hex(on_accent), dark: true }
        };
        match t {
            Theme::Ink => make(0x0C0D0F, 0x060708, 0xF3F5F6, 0xA9AFB6, 0xFFFFFF, 0x74E4BC, 0x06231A),
            Theme::Aurora => make(0x0B1029, 0x070A1A, 0xF1F3FF, 0xB4BCDF, 0xB8C4FF, 0xA7B4FF, 0x0B1130),
            Theme::Ember => make(0x15110F, 0x0C0A08, 0xF8F3EF, 0xB9AEA6, 0xFFE3CF, 0xFF9C63, 0x2B1002),
            Theme::Moss => make(0x0D1812, 0x070D0A, 0xF0F6EF, 0xA6B7A9, 0xD5F5D9, 0xC3DE7A, 0x1A2405),
            Theme::Paper => Self { dark: false, ..make(0xFAF8F4, 0xE9E5DC, 0x1C1B19, 0x56524C, 0x3A2E1C, 0x2F4FA8, 0xFFFFFF) },
        }
    }
}

/// Dibujos que no están en `islet_gfx::Icon`, en su mismo lienzo de 24x24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Pen,
    Marker,
    Eraser,
    Arrow,
    Box,
    Mosaic,
    Crop,
    Undo,
    Redo,
    ReadText,
    ReadCode,
    Copy,
    Save,
}
enum Part {
    Line(&'static [(f32, f32)]),
    Dot(f32, f32, f32),
    Fill(f32, f32, f32, f32, f32),
    Frame(f32, f32, f32, f32, f32),
    Arc(f32, f32, f32, f32, f32),
}
use Part::*;
impl Glyph {
    fn parts(self) -> &'static [Part] {
        match self {
            // Lápiz en diagonal con la punta abajo a la izquierda.
            Self::Pen => &[Line(&[(4.4, 19.6), (5.6, 15.2), (16.2, 4.6), (19.4, 7.8), (8.8, 18.4), (4.4, 19.6)]), Line(&[(13.8, 7.0), (17.0, 10.2)])],
            // Rotulador ancho y la franja que deja.
            Self::Marker => &[Line(&[(8.0, 12.2), (15.4, 4.8), (19.2, 8.6), (11.8, 16.0), (7.4, 16.6), (8.0, 12.2)]), Line(&[(10.2, 10.0), (14.0, 13.8)]), Line(&[(4.4, 20.0), (19.6, 20.0)])],
            Self::Eraser => &[Line(&[(9.0, 19.4), (4.6, 15.0), (14.6, 5.0), (20.0, 10.4), (11.0, 19.4), (9.0, 19.4)]), Line(&[(9.4, 10.2), (14.8, 15.6)]), Line(&[(11.0, 19.4), (19.6, 19.4)])],
            Self::Arrow => &[Line(&[(5.0, 19.0), (18.6, 5.4)]), Line(&[(10.4, 5.0), (19.0, 5.0), (19.0, 13.6)])],
            Self::Box => &[Frame(4.2, 5.6, 15.6, 12.8, 2.4)],
            Self::Mosaic => &[Fill(4.2, 4.2, 4.6, 4.6, 1.0), Fill(14.4, 4.2, 4.6, 4.6, 1.0), Fill(9.3, 9.3, 4.6, 4.6, 1.0), Fill(4.2, 14.4, 4.6, 4.6, 1.0), Fill(14.4, 14.4, 4.6, 4.6, 1.0)],
            Self::Crop => &[Line(&[(7.0, 3.2), (7.0, 17.0), (20.8, 17.0)]), Line(&[(3.2, 7.0), (17.0, 7.0), (17.0, 20.8)])],
            Self::Undo => &[Line(&[(8.4, 4.8), (4.4, 8.8), (8.4, 12.8)]), Line(&[(4.6, 8.8), (14.4, 8.8)]), Arc(14.4, 13.8, 5.0, -90.0, 180.0), Line(&[(14.4, 18.8), (9.0, 18.8)])],
            Self::Redo => &[Line(&[(15.6, 4.8), (19.6, 8.8), (15.6, 12.8)]), Line(&[(19.4, 8.8), (9.6, 8.8)]), Arc(9.6, 13.8, 5.0, 90.0, 180.0), Line(&[(9.6, 18.8), (15.0, 18.8)])],
            // Marco de lectura con renglones dentro.
            Self::ReadText => &[Line(&[(4.0, 8.0), (4.0, 4.0), (8.0, 4.0)]), Line(&[(16.0, 4.0), (20.0, 4.0), (20.0, 8.0)]), Line(&[(20.0, 16.0), (20.0, 20.0), (16.0, 20.0)]), Line(&[(8.0, 20.0), (4.0, 20.0), (4.0, 16.0)]), Line(&[(8.0, 9.4), (16.0, 9.4)]), Line(&[(8.0, 14.4), (13.4, 14.4)])],
            Self::ReadCode => &[Frame(4.0, 4.0, 6.2, 6.2, 1.6), Frame(13.8, 4.0, 6.2, 6.2, 1.6), Frame(4.0, 13.8, 6.2, 6.2, 1.6), Dot(15.0, 15.0, 1.3), Dot(18.8, 18.8, 1.3), Dot(18.8, 15.0, 1.3), Dot(15.0, 18.8, 1.3)],
            Self::Copy => &[Frame(8.4, 8.4, 11.8, 11.8, 2.6), Line(&[(5.8, 15.6), (4.8, 15.2), (3.8, 13.8), (3.8, 6.4), (4.5, 4.5), (6.4, 3.8), (13.8, 3.8), (15.2, 4.8), (15.6, 5.8)])],
            Self::Save => &[Line(&[(12.0, 4.0), (12.0, 14.6)]), Line(&[(7.4, 10.2), (12.0, 14.8), (16.6, 10.2)]), Line(&[(4.6, 15.6), (4.6, 17.8), (5.2, 19.2), (6.8, 19.8), (17.2, 19.8), (18.8, 19.2), (19.4, 17.8), (19.4, 15.6)])],
        }
    }
    /// Centrado en `r`, al mayor tamaño que quepa.
    pub fn draw(self, c: &Canvas, r: Rect, color: Color) {
        let side = r.w.min(r.h);
        let k = side / 24.0;
        let (x, y) = (c.snap(r.center().0 - side / 2.0), c.snap(r.center().1 - side / 2.0));
        let w = (1.6 * k).max(1.2 / c.scale());
        let at = |p: (f32, f32)| (x + p.0 * k, y + p.1 * k);
        for part in self.parts() {
            match *part {
                Line(p) => c.polyline(&p.iter().map(|p| at(*p)).collect::<Vec<_>>(), w, color),
                Dot(px, py, r) => c.circle(at((px, py)), r * k, color),
                Fill(px, py, pw, ph, r) => c.fill_round(Rect::new(at((px, py)).0, at((px, py)).1, pw * k, ph * k), r * k, color),
                Frame(px, py, pw, ph, r) => c.stroke_round(Rect::new(at((px, py)).0, at((px, py)).1, pw * k, ph * k).inset(-w / 2.0), r * k + w / 2.0, w, color),
                Arc(px, py, r, from, sweep) => c.arc(at((px, py)), r * k, from, sweep, w, color),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contraste_aa() {
        for t in Theme::ALL {
            let s = Style::of(t);
            for (c, back) in [(s.text, s.bg), (s.muted, s.bg), (s.accent, s.bg), (s.on_accent, s.accent), (s.muted, s.well)] {
                assert!(c.contrast(back) >= 4.5, "{t:?} {:.2}", c.contrast(back));
            }
        }
    }
}
