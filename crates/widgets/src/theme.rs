//! Paletas de Islet sobre vidrio. Los colores salen de `app/src/theme.rs`; aquí `text3` es más claro porque debajo puede haber
//! un fondo de pantalla, y se añade el color de cada tarjeta.
use islet_core::Theme;
use islet_gfx::Color;

/// Con un tema propio la app la arma ella; los de siempre salen de `Palette::from(Theme)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub fill: Color,
    pub fill2: Color,
    pub line: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub warn: Color,
    pub danger: Color,
    pub rain: Color,
    pub gold: Color,
    pub shadow: f32,
    pub dark: bool,
}
impl From<Theme> for Palette {
    fn from(t: Theme) -> Self {
        Self::of(t)
    }
}
impl Palette {
    pub fn of(t: Theme) -> Self {
        let h = Color::hex;
        let dark = |bg, text, text2, text3, tint: Color, accent, on_accent| Palette {
            bg: h(bg),
            text: h(text),
            text2: h(text2),
            text3: h(text3),
            fill: tint.alpha(0.075),
            fill2: tint.alpha(0.14),
            line: tint.alpha(0.10),
            edge: tint.alpha(0.16),
            accent: h(accent),
            on_accent: h(on_accent),
            warn: h(0xFFB65C),
            danger: h(0xFF8A84),
            rain: h(0x86BDFF),
            gold: h(0xFFB65C),
            shadow: 0.34,
            dark: true,
        };
        match t {
            Theme::Ink => dark(0x0C0D0F, 0xF3F5F6, 0xB4BAC1, 0xA0A7AE, Color::WHITE, 0x74E4BC, 0x06231A),
            Theme::Aurora => dark(0x0B1029, 0xF1F3FF, 0xBCC4E4, 0xABB4DA, h(0xB8C4FF), 0xA7B4FF, 0x0B1130),
            Theme::Ember => dark(0x15110F, 0xF8F3EF, 0xC2B8B0, 0xAEA39B, h(0xFFE3CF), 0xFF9C63, 0x2B1002),
            Theme::Moss => dark(0x0D1812, 0xF0F6EF, 0xB0C0B3, 0x9FB0A3, h(0xD5F5D9), 0xC3DE7A, 0x1A2405),
            Theme::Paper => Palette {
                bg: h(0xFAF8F4),
                text: h(0x1C1B19),
                text2: h(0x504C46),
                text3: h(0x5A554E),
                fill: h(0x3A2E1C).alpha(0.065),
                fill2: h(0x3A2E1C).alpha(0.12),
                line: h(0x3A2E1C).alpha(0.11),
                edge: Color::WHITE.alpha(0.55),
                accent: h(0x2F4FA8),
                on_accent: Color::WHITE,
                warn: h(0x8F5200),
                danger: h(0xB3261E),
                rain: h(0x1F5FA8),
                gold: h(0xE8960C),
                shadow: 0.20,
                dark: false,
            },
        }
    }
    /// Lo que debe leerse sobre la tarjeta.
    pub fn inks(&self) -> [Color; 6] {
        [self.text, self.text2, self.text3, self.accent, self.danger, self.rain]
    }
    /// Color de portada legible también en el tema claro.
    pub fn cover(&self, c: Option<[f32; 3]>) -> Color {
        let Some(c) = c.map(Color::from) else { return self.accent };
        if self.dark {
            return c;
        }
        // Oscurecer apaga el tono: antes se aviva un poco.
        let l = c.luminance().sqrt();
        let vivid = |v: f32| (l + (v - l) * 1.6).clamp(0.0, 1.0);
        let c = Color::rgb(vivid(c.r), vivid(c.g), vivid(c.b));
        (0..=20).map(|i| c.mix(Color::BLACK, i as f32 / 20.0)).find(|k| k.contrast(self.bg) >= 5.0).unwrap_or(self.accent)
    }
}
