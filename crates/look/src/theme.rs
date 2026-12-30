//! Temas propios. El usuario elige dos colores; todo lo demás se deriva de ellos y se ajusta hasta que cada texto pasa
//! AA (4.5) sobre lo más claro y lo más oscuro que puede tener debajo, también con escena o vidrio. Lógica pura.
use crate::{color::{Hsv, Rgb}, glass::Material, scene::Scene};
use islet_gfx::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub bg: Rgb,
    pub accent: Rgb,
    #[serde(default)]
    pub scene: Option<Scene>,
    #[serde(default)]
    pub material: Material,
}

/// Los mismos nombres y papeles que la paleta de `app`, más lo que piden la escena y el vidrio.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub bg2: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub fill: Color,
    pub fill2: Color,
    pub line: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub good: Color,
    pub warn: Color,
    pub danger: Color,
    pub shadow: f32,
    pub dark: bool,
    /// Opacidad del velo de color `bg` sobre la escena.
    pub veil: f32,
    /// Opacidad del fondo cuando hay vidrio debajo; 1 sin él.
    pub density: f32,
}

/// Contraste mínimo, con un margen para el redondeo a 8 bits.
const AA: f32 = 4.6;
/// Tinte más fuerte que la interfaz pone sobre una tarjeta (la fila de un agente que espera).
const TINT: f32 = 0.07;
/// Hasta dónde puede aclararse (u oscurecerse) lo que queda bajo el texto, en luminancia. El vidrio se permite más.
const SCENE_LIMIT: (f32, f32) = (0.082, 0.54);
const GLASS_LIMIT: (f32, f32) = (0.105, 0.44);

pub(crate) fn over(top: Color, base: Color) -> Color {
    Color { a: 1.0, ..base.mix(Color { a: 1.0, ..top }, top.a) }
}
/// Lleva `c` hacia blanco (o negro) solo lo necesario para leerse sobre todos los `backs`.
fn readable(c: Color, backs: &[Color], min: f32, dark: bool) -> Color {
    let end = if dark { Color::WHITE } else { Color::BLACK };
    let ok = |c: &Color| backs.iter().all(|b| c.contrast(*b) >= min);
    (0..=50).map(|i| c.mix(end, i as f32 / 50.0)).find(ok).unwrap_or(end)
}
/// Como `readable`, para colores con nombre propio: conserva el tono y lo mantiene vivo en vez de agrisarlo.
fn vivid(c: Color, backs: &[Color], dark: bool) -> Color {
    let k = Hsv::from(c);
    // Un gris elegido a propósito sigue gris; los demás ganan saturación al oscurecerse.
    let rich = if k.s < 0.12 { k.s } else { k.s.max(0.82) };
    let at = |t: f32| match dark {
        true if t < 0.5 => Hsv { v: k.v + (1.0 - k.v) * t * 2.0, ..k },
        true => Hsv { v: 1.0, s: k.s * (2.0 - t * 2.0), ..k },
        false => Hsv { s: k.s + (rich - k.s) * (t * 3.0).min(1.0), v: k.v * (1.0 - t), ..k },
    };
    let ok = |c: &Color| backs.iter().all(|b| c.contrast(*b) >= AA);
    std::iter::once(c).chain((1..=60).map(|i| at(i as f32 / 60.0).into())).find(ok).unwrap_or(if dark { Color::WHITE } else { Color::BLACK })
}
/// Todo lo que puede haber bajo un texto cuando el fondo desnudo es `b`.
fn layers(b: Color, fill: Color, fill2: Color, warn: Color) -> [Color; 4] {
    let card = over(fill, b);
    [b, card, over(fill.mix(fill2, 0.9), b), over(warn.alpha(TINT), card)]
}

impl Theme {
    pub const MAX_NAME: usize = 24;
    const TAG: &'static str = "islet-tema:1";

    pub fn new(name: &str, bg: Rgb, accent: Rgb) -> Self {
        Self { name: name.into(), bg, accent, scene: None, material: Material::Solid }
    }
    /// ¿Texto claro sobre fondo oscuro? Lo decide el fondo elegido.
    pub fn is_dark(&self) -> bool {
        let bg = Color::from(self.bg);
        bg.contrast(Color::WHITE) >= bg.contrast(Color::BLACK)
    }
    pub fn palette(&self) -> Palette {
        let dark = self.is_dark();
        let end = if dark { Color::WHITE } else { Color::BLACK };
        // Un gris medio no deja leer ni en blanco ni en negro: se lleva a su lado, sin cambiarle el tono.
        let far = if dark { Color::BLACK } else { Color::WHITE };
        // Con escena el vidrio no se vería: manda la escena. Con vidrio va algo más lejos, para poder transparentarse.
        let glass = self.material != Material::Solid && self.scene.is_none();
        let deep = |c: &Color| if dark { c.luminance() <= if glass { 0.022 } else { 0.028 } } else { c.luminance() >= if glass { 0.84 } else { 0.74 } };
        let bg = (0..=50).map(|i| Color::from(self.bg).mix(far, i as f32 / 50.0)).find(deep).unwrap_or(far);
        let bg2 = bg.mix(Color::BLACK, if dark { 0.22 } else { 0.035 });

        let glaze = bg.mix(end, 0.86);
        let k = if dark { [0.06, 0.115, 0.085, 0.125] } else { [0.055, 0.10, 0.10, 0.16] };
        let [fill, fill2, line, edge] = k.map(|a| glaze.alpha(a));
        let [good, warn, danger] = if dark { [0x7FDDB0, 0xFFB65C, 0xFF7F78] } else { [0x2C6B45, 0x8F5200, 0xB3261E] }.map(Color::hex);

        // Lo menos opaco que deja lo de detrás dentro del límite.
        let cover = |behind: &[Color], (max, min): (f32, f32)| {
            let fine = |a: &f32| {
                behind.iter().flat_map(|b| [bg, bg2].map(|c| over(c.alpha(*a), *b))).flat_map(|b| layers(b, fill, fill2, warn)).all(|b| if dark { b.luminance() <= max } else { b.luminance() >= min })
            };
            (0..=100).map(|i| i as f32 / 100.0).find(fine).unwrap_or(1.0)
        };
        let ends = self.scene.map(|s| s.extremes(dark));
        let veil = ends.map_or(0.0, |e| cover(&e, SCENE_LIMIT));
        let density = if glass { cover(&[Color::WHITE, Color::BLACK], GLASS_LIMIT) } else { 1.0 };

        let mut bare = vec![bg, bg2];
        for b in ends.into_iter().flatten() {
            bare.extend([bg, bg2].map(|c| over(c.alpha(veil), b)));
        }
        if glass {
            bare.extend([Color::WHITE, Color::BLACK].into_iter().flat_map(|b| [bg, bg2].map(|c| over(c.alpha(density), b))));
        }
        let backs = |warn: Color| bare.iter().flat_map(move |b| layers(*b, fill, fill2, warn));
        // El aviso también tiñe tarjetas: cuenta el tono con el que queda, no solo el de partida.
        let first: Vec<Color> = backs(warn).collect();
        let backs: Vec<Color> = backs(vivid(warn, &first, dark)).chain(first).collect();
        let fit = |c: Color| readable(c, &backs, AA, dark);
        let text = readable(bg.mix(end, if dark { 0.95 } else { 0.90 }), &backs, 7.0, dark);
        let tone = |c: Color| vivid(c, &backs, dark);
        let accent = tone(self.accent.into());
        let ink = accent.mix(Color::BLACK, 0.86);
        let on_accent = [ink, Color::WHITE, Color::BLACK].into_iter().find(|c| c.contrast(accent) >= AA).unwrap_or(Color::BLACK);
        Palette {
            bg,
            bg2,
            text,
            text2: fit(bg.mix(text, if dark { 0.72 } else { 0.74 })),
            text3: fit(bg.mix(text, if dark { 0.58 } else { 0.66 })),
            fill,
            fill2,
            line,
            edge,
            accent,
            on_accent,
            good: tone(good),
            warn: tone(warn),
            danger: tone(danger),
            shadow: if dark { 0.42 } else { 0.24 },
            dark,
            veil,
            density,
        }
    }

    /// Nombre presentable, o `None` si no queda nada. Quita lo invisible y lo que voltea el sentido del texto.
    pub fn clean_name(s: &str) -> Option<String> {
        let bad = |c: char| c.is_control() || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFF0}'..='\u{FFFF}' | '\u{E0000}'..='\u{E0FFF}');
        let words: String = s.chars().filter(|c| !bad(*c) || c.is_whitespace()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let name: String = words.chars().take(Self::MAX_NAME).collect();
        let name = name.trim_end().to_string();
        (!name.is_empty()).then_some(name)
    }
    /// Una línea para compartir: solo el nombre y los dos colores.
    pub fn export(&self) -> String {
        let name = Self::clean_name(&self.name).unwrap_or_else(|| "Tema".into()).replace('%', "%25").replace(';', "%3B");
        format!("{};{name};{};{}", Self::TAG, self.bg, self.accent)
    }
    /// Lee lo que dio `export`. Cualquier cosa de más o de menos se rechaza.
    pub fn import(line: &str) -> Result<Self, &'static str> {
        const BAD: &str = "Eso no es un tema de Islet";
        let line = line.trim();
        if line.len() > 256 || line.contains(['\n', '\r']) {
            return Err(BAD);
        }
        let mut f = line.split(';');
        let (Some(Self::TAG), Some(name), Some(bg), Some(accent), None) = (f.next(), f.next(), f.next(), f.next(), f.next()) else { return Err(BAD) };
        let color = |s: &str| (s.len() == 6).then(|| Rgb::parse(s)).flatten().ok_or("El tema tiene un color no válido");
        let name = Self::clean_name(&name.replace("%3B", ";").replace("%25", "%")).ok_or("El tema no tiene nombre")?;
        Ok(Self::new(&name, color(bg)?, color(accent)?))
    }
    /// Uno por escena, para la galería.
    pub fn seasons() -> [Self; 6] {
        Scene::ALL.map(|s| {
            let (bg, accent) = s.colors();
            Self { scene: Some(s), ..Self::new(s.name(), bg, accent) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Todo lo que puede haber bajo un texto con esta paleta.
    fn backs(t: &Theme, p: &Palette) -> Vec<Color> {
        let mut v = vec![p.bg, p.bg2];
        for b in t.scene.map(|s| s.extremes(p.dark)).into_iter().flatten() {
            v.extend([p.bg, p.bg2].map(|c| over(c.alpha(p.veil), b)));
        }
        if p.density < 1.0 {
            for i in 0..=8 {
                let b = Color::BLACK.mix(Color::WHITE, i as f32 / 8.0);
                v.extend([p.bg, p.bg2].map(|c| over(c.alpha(p.density), b)));
            }
        }
        v.iter().flat_map(|b| layers(*b, p.fill, p.fill2, p.warn)).collect()
    }
    fn check(t: &Theme) {
        let p = t.palette();
        for b in backs(t, &p) {
            for (n, c) in [("text", p.text), ("text2", p.text2), ("text3", p.text3), ("accent", p.accent), ("good", p.good), ("warn", p.warn), ("danger", p.danger)] {
                assert!(c.contrast(b) >= 4.5, "{t:?} {n} {:.2}", c.contrast(b));
            }
        }
        assert!(p.on_accent.contrast(p.accent) >= 4.5, "{t:?}");
        assert!(p.density < 0.9 || p.density == 1.0, "vidrio que no se ve: {t:?} {}", p.density);
    }
    #[test]
    fn aa_con_cualquier_color() {
        let steps = [0u8, 40, 90, 128, 170, 215, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    let bg = Rgb(r, g, b);
                    for (accent, material) in [(bg, Material::Solid), (Rgb(b, r, g), Material::Frost), (Rgb(255 - r, 128, g), Material::Liquid)] {
                        check(&Theme { material, ..Theme::new("x", bg, accent) });
                    }
                }
            }
        }
    }
    #[test]
    fn aa_con_escena_sobre_claro_y_oscuro() {
        for s in Scene::ALL {
            for bg in [0x0C0D0F, 0x3A1020, 0x103A60, 0xFAF8F4, 0xCFE8FF, 0x808080] {
                check(&Theme { scene: Some(s), ..Theme::new("x", Rgb::hex(bg), Rgb::hex(0x7755CC)) });
            }
        }
        Theme::seasons().iter().for_each(check);
    }
    #[test]
    fn respeta_lo_que_ya_se_lee() {
        let p = Theme::new("Tinta", Rgb::hex(0x0C0D0F), Rgb::hex(0x74E4BC)).palette();
        assert_eq!((Rgb::from(p.bg), Rgb::from(p.accent)), (Rgb::hex(0x0C0D0F), Rgb::hex(0x74E4BC)));
        assert!(p.text.contrast(p.bg) > p.text2.contrast(p.bg) && p.text2.contrast(p.bg) > p.text3.contrast(p.bg));
    }
    #[test]
    fn compartir() {
        let t = Theme { scene: Some(Scene::Sea), ..Theme::new("Mar; 100% ñandú 🌊", Rgb::hex(0x0B1D2A), Rgb::hex(0x5BC8D8)) };
        let line = t.export();
        assert_eq!(line, "islet-tema:1;Mar%3B 100%25 ñandú 🌊;0B1D2A;5BC8D8");
        let back = Theme::import(&format!("  {line}\r\n")).unwrap();
        assert_eq!((back.name.as_str(), back.bg, back.accent, back.scene), (t.name.as_str(), t.bg, t.accent, None));
        // Un nombre que ya parece escapado también vuelve igual.
        let raro = Theme::new("a%3Bb", t.bg, t.accent);
        assert_eq!(Theme::import(&raro.export()).unwrap().name, "a%3Bb");
    }
    #[test]
    fn importar_rechaza_lo_demas() {
        let largo = format!("islet-tema:1;{};000000;FFFFFF", "a".repeat(400));
        for s in ["", "hola", "islet-tema:2;a;000000;FFFFFF", "islet-tema:1;a;000000", "islet-tema:1;a;000000;FFFFFF;", "islet-tema:1;a;000000;FFFFFF;calc.exe", "islet-tema:1;;000000;FFFFFF",
            "islet-tema:1;\u{202E}\u{200B};000000;FFFFFF", "islet-tema:1;a;00000;FFFFFF", "islet-tema:1;a;#00000;FFFFFF", "islet-tema:1;a;GG0000;FFFFFF", "islet-tema:1;a\nb;000000;FFFFFF", largo.as_str()] {
            assert!(Theme::import(s).is_err(), "{s}");
        }
        assert_eq!(Theme::import("islet-tema:1;a\u{202E}b\u{0007}  c;000000;FFFFFF").unwrap().name, "ab c");
        assert_eq!(Theme::import(&format!("islet-tema:1;{};000000;FFFFFF", "é".repeat(60))).unwrap().name.chars().count(), Theme::MAX_NAME);
    }
    #[test]
    fn guardar_y_leer() {
        let t = Theme { scene: Some(Scene::Autumn), material: Material::Liquid, ..Theme::new("Mío", Rgb(1, 2, 3), Rgb(4, 5, 6)) };
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Theme>(&s).unwrap(), t);
        // De una versión sin escena ni vidrio.
        assert_eq!(serde_json::from_str::<Theme>(r##"{"name":"a","bg":"#000000","accent":"#FFFFFF"}"##).unwrap().material, Material::Solid);
    }
}
