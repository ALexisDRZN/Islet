//! Favoritos en disco, sin salir de la PC: canciones que gustan, emisoras y archivos propios.
//!
//! ```no_run
//! use islet_online::favorites::{Favorites, Liked};
//! let likes = Favorites::<Liked>::open();
//! let now_liked = likes.toggle(Liked { title: "Título".into(), artist: "Artista".into() });
//! ```
use crate::{library::Song, problem::fold, radio::Station};
use islet_core::files;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Sender},
        Mutex, MutexGuard, PoisonError,
    },
    thread::JoinHandle,
};

const MAX: usize = 1000;

pub trait Favorite: Clone + PartialEq + Serialize + DeserializeOwned + Send + 'static {
    /// Nombre del archivo dentro de la carpeta de datos.
    const FILE: &'static str;
    /// Dos con la misma clave son el mismo favorito.
    fn key(&self) -> String;
}

/// Una canción marcada con "me gusta", la toque el programa que la toque.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Liked {
    pub title: String,
    pub artist: String,
}
impl Favorite for Liked {
    const FILE: &'static str = "me-gusta.json";
    fn key(&self) -> String {
        // Un título solo con signos no puede chocar con otro.
        let f = |s: &str| Some(fold(s)).filter(|f| !f.is_empty()).unwrap_or_else(|| s.to_owned());
        format!("{}\n{}", f(&self.artist), f(&self.title))
    }
}
impl Favorite for Station {
    const FILE: &'static str = "emisoras.json";
    fn key(&self) -> String {
        self.url.clone()
    }
}
impl Favorite for Song {
    const FILE: &'static str = "canciones-propias.json";
    fn key(&self) -> String {
        self.path.to_string_lossy().to_lowercase()
    }
}

/// La lista vive en memoria y se guarda en otro hilo; soltarla espera a que termine de escribirse.
pub struct Favorites<T: Favorite> {
    items: Mutex<Vec<T>>,
    save: Option<Sender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}
impl<T: Favorite> Favorites<T> {
    pub fn open() -> Self {
        Self::open_at(islet_core::config::data_dir().join(T::FILE))
    }
    fn open_at(path: PathBuf) -> Self {
        let (items, writable) = match files::read(&path) {
            Ok(None) => (Vec::new(), true),
            Ok(Some(b)) => {
                let all: Option<Vec<Value>> = serde_json::from_slice(&b).ok();
                let total = all.as_ref().map(Vec::len);
                let items: Vec<T> = all.unwrap_or_default().into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
                // Si algo no se entendió, el original se aparta antes de escribir encima.
                let whole = total == Some(items.len());
                (items, whole || files::back_up(&path).is_ok())
            }
            Err(_) => (Vec::new(), false),
        };
        // Sin haber podido leer el archivo no se guarda nada: se perdería lo que tenga.
        let (save, thread) = if writable { Self::saver(path) } else { (None, None) };
        Self { items: Mutex::new(items), save, thread }
    }
    fn saver(path: PathBuf) -> (Option<Sender<Vec<u8>>>, Option<JoinHandle<()>>) {
        let (tx, rx) = channel::<Vec<u8>>();
        let thread = std::thread::Builder::new().name("islet-favoritos".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                let last = rx.try_iter().last().unwrap_or(first);
                let _ = files::write_atomic(&path, &last);
            }
        });
        (Some(tx), thread.ok())
    }
    fn lock(&self) -> MutexGuard<'_, Vec<T>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// El más reciente primero.
    pub fn list(&self) -> Vec<T> {
        self.lock().clone()
    }
    pub fn contains(&self, item: &T) -> bool {
        let key = item.key();
        self.lock().iter().any(|i| i.key() == key)
    }
    /// Lo agrega o lo quita; devuelve si quedó como favorito.
    pub fn toggle(&self, item: T) -> bool {
        let key = item.key();
        let mut items = self.lock();
        let before = items.len();
        items.retain(|i| i.key() != key);
        let added = items.len() == before;
        if added {
            items.insert(0, item);
            items.truncate(MAX);
        }
        if let (Some(tx), Ok(b)) = (&self.save, serde_json::to_vec_pretty(&*items)) {
            let _ = tx.send(b);
        }
        added
    }
    /// `false`: el archivo existe, pero no se pudo leer, así que los cambios no se guardan.
    pub fn is_saved(&self) -> bool {
        self.save.is_some()
    }
}
impl<T: Favorite> Drop for Favorites<T> {
    fn drop(&mut self) {
        self.save = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn se_guardan_y_un_archivo_roto_no_se_pierde() {
        let dir = std::env::temp_dir().join(format!("islet-favoritos-{}", std::process::id()));
        let path = dir.join("me-gusta.json");
        let l = |t: &str, a: &str| Liked { title: t.into(), artist: a.into() };
        let f = Favorites::open_at(path.clone());
        assert!(f.toggle(l("Luna de Papel", "Los Inventados")) && f.toggle(l("Otra", "Nadie")));
        assert!(f.contains(&l("LUNA DE PAPEL", "los inventados")));
        assert!(!f.toggle(l("otra", "nadie")));
        assert!(f.toggle(l("!!!", "???")) && !f.contains(&l("...", "???")));
        drop(f);
        let f = Favorites::<Liked>::open_at(path.clone());
        assert_eq!(f.list(), [l("!!!", "???"), l("Luna de Papel", "Los Inventados")]);
        drop(f);
        let odd = br#"[{"title":"A","artist":"B"},7]"#;
        std::fs::write(&path, odd).unwrap();
        let f = Favorites::<Liked>::open_at(path.clone());
        assert_eq!(f.list(), [l("A", "B")]);
        f.toggle(l("C", "D"));
        drop(f);
        assert_eq!(std::fs::read(dir.join("me-gusta.json.bak")).unwrap(), odd);
        let f = Favorites::<Liked>::open_at(path);
        for i in 0..MAX + 10 {
            f.toggle(l(&format!("t{i}"), "x"));
        }
        assert_eq!(f.list().len(), MAX);
        drop(f);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
