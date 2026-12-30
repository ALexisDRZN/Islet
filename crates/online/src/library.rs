//! Archivos de música de una carpeta del usuario. Solo se leen nombres; nada se modifica ni se copia.
use crate::{problem::fold, worker::Worker};
use serde::{Deserialize, Serialize};
use std::{
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};

const TYPES: [&str; 8] = ["mp3", "m4a", "aac", "flac", "wav", "wma", "ogg", "opus"];
const MAX: usize = 5000;
const MAX_DEPTH: usize = 8;
/// Enlaces (podrían dar vueltas) y archivos que solo están en la nube: abrirlos los descargaría.
const SKIP: u32 = 0x400 | 0x1000 | 0x4_0000 | 0x40_0000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub path: PathBuf,
    /// Nombre del archivo sin extensión; el título de verdad aparece al sonar.
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Scanned {
    pub folder: PathBuf,
    /// Por carpeta y nombre; como mucho 5000.
    pub songs: Arc<Vec<Song>>,
}
pub struct Library {
    worker: Worker<PathBuf>,
}
impl Library {
    /// El callback llega desde otro hilo: encolar y volver.
    pub fn start(callback: Arc<dyn Fn(Scanned) + Send + Sync>) -> std::io::Result<Self> {
        let worker = Worker::spawn("islet-carpeta", move |folder: &PathBuf, turn| {
            let mut songs = Vec::new();
            walk(folder, 0, &mut songs, &|| turn.cancelled());
            if !turn.cancelled() {
                callback(Scanned { folder: folder.clone(), songs: Arc::new(songs) });
            }
            None
        })?;
        Ok(Self { worker })
    }
    /// Busca música en la carpeta y sus subcarpetas; una petición nueva reemplaza a la anterior.
    pub fn scan(&self, folder: PathBuf) {
        self.worker.set(Some(folder));
    }
}
/// Las que tienen todas las palabras en la ruta dentro de `folder`, sin mirar acentos.
pub fn search<'a>(songs: &'a [Song], folder: &Path, query: &str) -> Vec<&'a Song> {
    let words: Vec<_> = query.split_whitespace().map(fold).collect();
    songs.iter().filter(|s| { let p = fold(&s.path.strip_prefix(folder).unwrap_or(&s.path).to_string_lossy()); words.iter().all(|w| p.contains(w)) }).collect()
}
fn walk(folder: &Path, depth: usize, out: &mut Vec<Song>, stop: &dyn Fn() -> bool) {
    let Ok(dir) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = dir.flatten().filter_map(|e| Some((e.metadata().ok()?, e.path()))).filter(|(m, _)| m.file_attributes() & SKIP == 0).collect();
    entries.sort_by_cached_key(|(m, p)| (m.is_dir(), natural(&p.file_name().unwrap_or_default().to_string_lossy())));
    for (m, path) in entries {
        if out.len() >= MAX || stop() {
            return;
        }
        if m.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, depth + 1, out, stop);
            }
        } else if path.extension().is_some_and(|x| TYPES.contains(&x.to_string_lossy().to_lowercase().as_str())) {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            out.push(Song { path, name });
        }
    }
}
/// "2 - B" antes que "10 - A".
fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out = vec![(0u64, String::new())];
    for c in s.to_lowercase().chars() {
        let last = out.last_mut().expect("nunca vacía");
        match c.to_digit(10) {
            Some(d) if last.1.is_empty() => last.0 = last.0.saturating_mul(10).saturating_add(d.into()),
            Some(d) => out.push((d.into(), String::new())),
            None => last.1.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};
    #[test]
    fn encuentra_ordena_y_filtra() {
        let dir = std::env::temp_dir().join(format!("islet-musica-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Álbum")).unwrap();
        for f in ["10 - Zeta.mp3", "2 - Beta.FLAC", "notas.txt", "Álbum/1 - Canción.ogg", "sin extension"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let (tx, rx) = channel();
        let l = Library::start(Arc::new(move |s| drop(tx.send(s)))).unwrap();
        l.scan(dir.clone());
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got.songs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["2 - Beta", "10 - Zeta", "1 - Canción"]);
        assert_eq!(search(&got.songs, &dir, "album cancion").len(), 1);
        assert_eq!(search(&got.songs, &dir, "").len(), 3);
        l.scan(dir.join("no existe"));
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().songs.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
