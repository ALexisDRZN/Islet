//! Colores del cuentagotas: escritura en HEX, RGB y HSL, y los últimos elegidos.
use islet_core::files;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
}
impl ColorFormat {
    pub const ALL: [Self; 3] = [Self::Hex, Self::Rgb, Self::Hsl];
}
impl Rgb {
    pub fn write(self, f: ColorFormat) -> String {
        let Rgb(r, g, b) = self;
        match f {
            ColorFormat::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            ColorFormat::Rgb => format!("rgb({r}, {g}, {b})"),
            ColorFormat::Hsl => {
                let (h, s, l) = self.hsl();
                format!("hsl({h}, {s}%, {l}%)")
            }
        }
    }
    /// Tono en grados, saturación y luz en %.
    pub fn hsl(self) -> (u32, u32, u32) {
        let [r, g, b] = [self.0, self.1, self.2].map(|v| v as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let (l, d) = ((max + min) / 2.0, max - min);
        if d == 0.0 {
            return (0, 0, (l * 100.0).round() as u32);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        ((h * 60.0).round() as u32 % 360, (s * 100.0).round() as u32, (l * 100.0).round() as u32)
    }
}

const KEEP: usize = 12;
/// Últimos colores, el más nuevo primero. En `colores.json`.
pub struct History {
    file: PathBuf,
    pub colors: Vec<Rgb>,
}
impl History {
    pub fn load(dir: &Path) -> Self {
        let file = dir.join("colores.json");
        let colors = match files::read(&file) {
            Ok(Some(b)) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                let _ = files::back_up(&file);
                Vec::new()
            }),
            _ => Vec::new(),
        };
        let mut h = Self { file, colors };
        h.colors.truncate(KEEP);
        h
    }
    pub fn add(&mut self, c: Rgb) {
        self.colors.retain(|x| *x != c);
        self.colors.insert(0, c);
        self.colors.truncate(KEEP);
        if let Ok(b) = serde_json::to_vec(&self.colors) {
            // Sin disco, el historial sigue en memoria.
            let _ = files::write_atomic(&self.file, &b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatos() {
        let c = Rgb(0x3D, 0x9B, 0xFF);
        assert_eq!(ColorFormat::ALL.map(|f| c.write(f)), ["#3D9BFF", "rgb(61, 155, 255)", "hsl(211, 100%, 62%)"]);
        assert_eq!([Rgb(0, 0, 0), Rgb(255, 255, 255), Rgb(255, 0, 0), Rgb(0, 255, 0), Rgb(0, 0, 255), Rgb(128, 128, 128), Rgb(255, 0, 1)].map(|c| c.hsl()),
            [(0, 0, 0), (0, 0, 100), (0, 100, 50), (120, 100, 50), (240, 100, 50), (0, 0, 50), (0, 100, 50)]);
    }
    #[test]
    fn historial() {
        let d = std::env::temp_dir().join(format!("islet-capture-colores-{}", std::process::id()));
        let mut h = History::load(&d);
        (0..15).for_each(|i| h.add(Rgb(i, 0, 0)));
        h.add(Rgb(10, 0, 0));
        assert_eq!((h.colors.len(), h.colors[0], h.colors[1]), (12, Rgb(10, 0, 0), Rgb(14, 0, 0)));
        assert_eq!(History::load(&d).colors, h.colors);
        std::fs::write(d.join("colores.json"), b"roto").unwrap();
        assert!(History::load(&d).colors.is_empty());
        assert_eq!(std::fs::read(d.join("colores.json.bak")).unwrap(), b"roto");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
