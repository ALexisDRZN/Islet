//! Paletas. Un solo acento por tema; los tres tonos de texto pasan AA sobre todo lo que puede tener debajo: fondo,
//! tarjetas, campos, la fila de un agente que espera y, en Aurora, sus luces en el momento más claro.
use islet_core::Theme;
use islet_gfx::Color;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Fondo de la isla, de arriba a abajo.
    pub bg: Color,
    pub bg2: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    /// Tarjeta, y tarjeta con el puntero encima.
    pub fill: Color,
    pub fill2: Color,
    pub line: Color,
    pub edge: Color,
    pub accent: Color,
    /// Texto sobre el acento.
    pub on_accent: Color,
    pub good: Color,
    pub warn: Color,
    pub danger: Color,
    pub shadow: f32,
    pub dark: bool,
    pub aurora: bool,
}

impl Palette {
    /// Color de portada legible también en el tema claro.
    pub fn cover(&self, c: Option<[f32; 3]>) -> Color {
        let Some(c) = c.map(Color::from) else { return self.accent };
        if self.dark {
            return c;
        }
        let card = self.card();
        // Oscurecer apaga el tono: antes se aviva un poco.
        let l = c.luminance().sqrt();
        let vivid = |v: f32| (l + (v - l) * 1.6).clamp(0.0, 1.0);
        let c = Color::rgb(vivid(c.r), vivid(c.g), vivid(c.b));
        (0..=20).map(|i| c.mix(Color::BLACK, i as f32 / 20.0)).find(|k| k.contrast(card) >= 4.6).unwrap_or(self.accent)
    }
    /// Texto sobre un color cualquiera.
    pub fn on(&self, c: Color) -> Color {
        let ink = Color::hex(0x0B0C0E);
        if c.contrast(ink) >= c.contrast(Color::WHITE) { ink } else { Color::WHITE }
    }
    /// Color opaco con el que se ve una tarjeta.
    pub fn card(&self) -> Color {
        over(self.fill, self.bg)
    }
}
impl From<&islet_look::Palette> for Palette {
    fn from(p: &islet_look::Palette) -> Self {
        let islet_look::Palette { bg, bg2, text, text2, text3, fill, fill2, line, edge, accent, on_accent, good, warn, danger, shadow, dark, .. } = *p;
        Self { bg, bg2, text, text2, text3, fill, fill2, line, edge, accent, on_accent, good, warn, danger, shadow, dark, aurora: false }
    }
}
fn over(top: Color, base: Color) -> Color {
    Color { a: 1.0, ..base.mix(Color { a: 1.0, ..top }, top.a) }
}

/// Tinte de la fila de un agente que espera.
pub const NEEDS_TINT: f32 = 0.07;

/// Una luz de Aurora: color, opacidad en su centro y radio como fracción del ancho.
pub struct Light {
    pub color: Color,
    pub radius: f32,
    /// Centro, como fracción de la isla.
    pub at: (f32, f32),
}
/// La fase da la vuelta aquí sin salto: todas las luces completan ciclos enteros.
pub const AURORA_TURN: f32 = std::f32::consts::TAU * 10.0 / 0.22;
/// Tres manchas que derivan despacio.
pub fn aurora(phase: f32) -> [Light; 3] {
    let t = phase * 0.22;
    let light = |hex, a, radius, x, y| Light { color: Color::hex(hex).alpha(a), radius, at: (x, y) };
    [
        light(0x1FA59A, 0.24, 0.42, 0.18 + 0.10 * t.sin(), -0.10 + 0.12 * (t * 0.7).cos()),
        light(0x6A4BD8, 0.28, 0.46, 0.82 + 0.09 * (t * 0.8 + 1.0).cos(), 0.02 + 0.12 * (t * 0.6).sin()),
        light(0x2B57D9, 0.20, 0.40, 0.52 + 0.14 * (t * 0.5 + 2.0).sin(), 1.12),
    ]
}

pub fn name(t: Theme) -> &'static str {
    match t {
        Theme::Ink => "Tinta",
        Theme::Aurora => "Aurora",
        Theme::Ember => "Brasa",
        Theme::Moss => "Musgo",
        Theme::Paper => "Papel",
    }
}

pub fn palette(t: Theme) -> Palette {
    let w = Color::WHITE;
    let ink = Palette {
        bg: Color::hex(0x0C0D0F),
        bg2: Color::hex(0x090A0B),
        text: Color::hex(0xF3F5F6),
        text2: Color::hex(0xA9AFB6),
        text3: Color::hex(0x888F97),
        fill: w.alpha(0.055),
        fill2: w.alpha(0.105),
        line: w.alpha(0.08),
        edge: w.alpha(0.11),
        accent: Color::hex(0x74E4BC),
        on_accent: Color::hex(0x06231A),
        good: Color::hex(0x74E4BC),
        warn: Color::hex(0xFFB65C),
        danger: Color::hex(0xFF7A73),
        shadow: 0.42,
        dark: true,
        aurora: false,
    };
    match t {
        Theme::Ink => ink,
        Theme::Aurora => Palette {
            bg: Color::hex(0x0B1029),
            bg2: Color::hex(0x0A0C1E),
            text: Color::hex(0xF1F3FF),
            text2: Color::hex(0xB4BCDF),
            text3: Color::hex(0xA0A9D2),
            fill: Color::hex(0xB8C4FF).alpha(0.075),
            fill2: Color::hex(0xB8C4FF).alpha(0.14),
            line: Color::hex(0xB8C4FF).alpha(0.10),
            edge: Color::hex(0xB8C4FF).alpha(0.16),
            accent: Color::hex(0xA7B4FF),
            on_accent: Color::hex(0x0B1130),
            good: Color::hex(0x7DE3C8),
            danger: Color::hex(0xFF8A84),
            aurora: true,
            ..ink
        },
        Theme::Ember => Palette {
            bg: Color::hex(0x15110F),
            bg2: Color::hex(0x100D0B),
            text: Color::hex(0xF8F3EF),
            text2: Color::hex(0xB9AEA6),
            text3: Color::hex(0x9E9289),
            fill: Color::hex(0xFFE3CF).alpha(0.06),
            fill2: Color::hex(0xFFE3CF).alpha(0.115),
            line: Color::hex(0xFFE3CF).alpha(0.085),
            edge: Color::hex(0xFFE3CF).alpha(0.12),
            accent: Color::hex(0xFF9C63),
            on_accent: Color::hex(0x2B1002),
            good: Color::hex(0x9ED99A),
            ..ink
        },
        Theme::Moss => Palette {
            bg: Color::hex(0x0D1812),
            bg2: Color::hex(0x09110D),
            text: Color::hex(0xF0F6EF),
            text2: Color::hex(0xA6B7A9),
            text3: Color::hex(0x8C9E91),
            fill: Color::hex(0xD5F5D9).alpha(0.06),
            fill2: Color::hex(0xD5F5D9).alpha(0.115),
            line: Color::hex(0xD5F5D9).alpha(0.085),
            edge: Color::hex(0xD5F5D9).alpha(0.12),
            accent: Color::hex(0xC3DE7A),
            on_accent: Color::hex(0x1A2405),
            good: Color::hex(0xC3DE7A),
            ..ink
        },
        Theme::Paper => Palette {
            bg: Color::hex(0xFAF8F4),
            bg2: Color::hex(0xF3F0EA),
            text: Color::hex(0x1C1B19),
            text2: Color::hex(0x56524C),
            text3: Color::hex(0x625D56),
            fill: Color::hex(0x3A2E1C).alpha(0.055),
            fill2: Color::hex(0x3A2E1C).alpha(0.10),
            line: Color::hex(0x3A2E1C).alpha(0.10),
            edge: Color::hex(0x3A2E1C).alpha(0.16),
            accent: Color::hex(0x2F4FA8),
            on_accent: Color::WHITE,
            good: Color::hex(0x2C6B45),
            warn: Color::hex(0x8F5200),
            danger: Color::hex(0xB3261E),
            shadow: 0.24,
            dark: false,
            aurora: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contraste_aa() {
        for t in Theme::ALL {
            let p = palette(t);
            // Los fondos desnudos: el degradado y, en Aurora, cualquier punto bajo la barra en cualquier fase.
            let mut bare = vec![p.bg, p.bg2];
            if p.aurora {
                let (w, h) = (560.0, 320.0);
                for (step, x, y) in (0..60).flat_map(|s| (0..15).flat_map(move |x| (0..8).map(move |y| (s, x as f32 * 40.0, 52.0 + y as f32 * 38.0)))) {
                    bare.push(aurora(step as f32 / 60.0 * AURORA_TURN).iter().fold(p.bg.mix(p.bg2, y / h), |b, l| {
                        let d = ((l.at.0 * w - x).hypot(l.at.1 * h - y) / (l.radius * w)).min(1.0);
                        over(l.color.alpha(1.0 - d), b)
                    }));
                }
            }
            let backs = bare.iter().flat_map(|b| {
                let card = over(p.fill, *b);
                // Un campo con el foco puesto es lo más claro que recibe `text3`.
                [*b, card, over(p.fill.mix(p.fill2, 0.9), *b), over(p.warn.alpha(NEEDS_TINT), card)]
            });
            for back in backs {
                for (n, c) in [("text", p.text), ("text2", p.text2), ("text3", p.text3), ("accent", p.accent), ("warn", p.warn), ("danger", p.danger), ("good", p.good)] {
                    assert!(c.contrast(back) >= 4.5, "{t:?} {n}: {:.2}", c.contrast(back));
                }
            }
            assert!(p.on_accent.contrast(p.accent) >= 4.5, "{t:?} on_accent");
        }
    }
    #[test]
    fn portada_en_claro() {
        let p = palette(Theme::Paper);
        assert!(p.cover(Some([1.0, 0.9, 0.4])).contrast(p.card()) >= 4.5);
        assert_eq!(p.cover(None), p.accent);
    }
}
