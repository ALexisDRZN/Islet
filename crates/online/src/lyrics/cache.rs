//! Letras ya pedidas, un archivo por canción. Sin títulos ni artistas: el nombre es un resumen de ambos.
use super::{Line, Lyrics};
use islet_core::files;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

const MAX_FILES: usize = 300;
/// Pasado este tiempo se vuelve a preguntar por una que no estaba.
const MISSING: Duration = Duration::from_secs(3 * 86_400);

#[derive(Serialize, Deserialize)]
struct Saved {
    /// Segundo resumen, para no confundir dos canciones que coincidan en el nombre de archivo.
    check: u64,
    found: bool,
    synced: bool,
    instrumental: bool,
    lines: Vec<(u64, String)>,
}

#[derive(Clone)]
pub struct Cache {
    folder: PathBuf,
}
impl Cache {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }
    fn path(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{:016x}.json", hash(key, 0)))
    }
    /// `None`: no se sabe. `Some(None)`: se preguntó hace poco y no estaba.
    pub fn get(&self, key: &str) -> Option<Option<Lyrics>> {
        let path = self.path(key);
        let s: Saved = serde_json::from_slice(&files::read(&path).ok()??).ok()?;
        if s.check != hash(key, 1) {
            return None;
        }
        if !s.found {
            let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
            return (age < MISSING).then_some(None);
        }
        // La fecha marca el último uso: al llenarse se borran las que hace más que no suenan.
        let _ = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
        let lines = s.lines.into_iter().map(|(ms, text)| Line { at: Duration::from_millis(ms), text }).collect();
        Some(Some(Lyrics { lines, synced: s.synced, instrumental: s.instrumental }))
    }
    /// Si no se puede guardar, la próxima vez se vuelve a pedir: no merece un aviso.
    pub fn put(&self, key: &str, l: Option<&Lyrics>) {
        let lines = l.map(|l| l.lines.iter().map(|x| (x.at.as_millis() as u64, x.text.clone())).collect()).unwrap_or_default();
        let s = Saved { check: hash(key, 1), found: l.is_some(), synced: l.is_some_and(|l| l.synced), instrumental: l.is_some_and(|l| l.instrumental), lines };
        if let Ok(b) = serde_json::to_vec(&s) {
            let _ = files::write_atomic(&self.path(key), &b);
        }
        self.trim();
    }
    fn files(&self) -> Vec<(SystemTime, PathBuf)> {
        let Ok(dir) = std::fs::read_dir(&self.folder) else { return Vec::new() };
        dir.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect()
    }
    fn trim(&self) {
        let mut all = self.files();
        if all.len() > MAX_FILES {
            all.sort();
            for (_, p) in &all[..all.len() - MAX_FILES] {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    pub fn clear(&self) {
        for (_, p) in self.files() {
            let _ = std::fs::remove_file(p);
        }
    }
}
/// FNV-1a: estable entre versiones, a diferencia del de la biblioteca estándar.
fn hash(s: &str, seed: u8) -> u64 {
    std::iter::once(seed).chain(s.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarda_recuerda_y_no_crece_sin_fin() {
        let dir = std::env::temp_dir().join(format!("islet-letras-{}", std::process::id()));
        let c = Cache::new(dir.clone());
        let l = Lyrics { lines: vec![Line { at: Duration::from_millis(1500), text: "verso inventado".into() }], synced: true, instrumental: false };
        assert_eq!(c.get("a"), None);
        c.put("a", Some(&l));
        c.put("b", None);
        c.put("c", Some(&Lyrics { instrumental: true, ..Default::default() }));
        assert_eq!(c.get("a"), Some(Some(l.clone())));
        assert_eq!(c.get("b"), Some(None));
        assert!(c.get("c").unwrap().unwrap().instrumental);
        let old = SystemTime::now() - Duration::from_secs(4 * 86_400);
        let age = |k: &str| std::fs::File::options().write(true).open(c.path(k)).unwrap().set_modified(old).unwrap();
        age("b");
        assert_eq!(c.get("b"), None, "lo que no estaba caduca");
        std::fs::write(c.path("a"), b"{roto").unwrap();
        assert_eq!(c.get("a"), None);
        c.put("a", Some(&l));
        age("a");
        for i in 0..MAX_FILES + 5 {
            c.put(&format!("x{i}"), None);
        }
        assert_eq!(c.files().len(), MAX_FILES);
        assert_eq!(c.get("a"), None, "sale la más vieja");
        c.clear();
        assert!(c.files().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
