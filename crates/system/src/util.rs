//! Piezas compartidas: hora, guardado atómico, señales e hilos con cierre acotado.
use islet_core::files;
use serde::de::DeserializeOwned;
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::Threading::{CreateEventW, SetEvent},
};

/// Segundos desde 1970 (UTC).
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Un hilo caído no debe arrastrar a los demás: se ignora el envenenamiento.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Recorta a `max` caracteres y quita los de control (salvo salto de línea y tabulador).
pub fn clean(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(max).collect()
}

pub use islet_core::files::write_atomic;

/// Lee un JSON propio. (valor, si se puede guardar encima). Si está dañado lo aparta como `.bak`; si no se deja leer ni
/// reintentando, no se debe escribir en él: estar ocupado no es estar vacío.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> (T, bool) {
    match files::read(path) {
        Ok(None) => (T::default(), true),
        Ok(Some(b)) => match serde_json::from_slice(&b) {
            Ok(v) => (v, true),
            Err(_) => (T::default(), files::back_up(path).is_ok()),
        },
        Err(_) => (T::default(), false),
    }
}

/// Evento de Windows de reinicio automático: despierta a un hilo que espera varias cosas a la vez.
pub struct Signal(HANDLE);
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}
impl Signal {
    pub fn new() -> windows::core::Result<Self> {
        Ok(Self(unsafe { CreateEventW(None, false, false, None)? }))
    }
    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
    pub fn handle(&self) -> HANDLE {
        self.0
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Hilo con cierre acotado: si Windows lo tiene retenido (disco de red, app colgada), se abandona.
pub struct Worker(Option<JoinHandle<()>>);
impl Worker {
    pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Self {
        Self(std::thread::Builder::new().name(format!("islet-{name}")).spawn(f).ok())
    }
    pub fn finish(&mut self, deadline: Instant) {
        let Some(h) = self.0.take() else { return };
        while !h.is_finished() {
            if Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        let _ = h.join();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// Carpeta temporal que se borra sola.
    pub struct Temp(pub std::path::PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("islet-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn guardado_atomico_reemplaza_y_no_deja_restos() {
        let t = Temp::new("atomico");
        let f = t.0.join("sub").join("a.json");
        write_atomic(&f, b"[1]").unwrap();
        write_atomic(&f, b"[1,2]").unwrap();
        assert_eq!(load_json::<Vec<u32>>(&f), (vec![1, 2], true));
        assert_eq!(std::fs::read_dir(f.parent().unwrap()).unwrap().count(), 1);
    }
    #[test]
    fn json_danado_se_respalda() {
        let t = Temp::new("danado");
        let f = t.0.join("a.json");
        std::fs::write(&f, b"[1,").unwrap();
        assert_eq!(load_json::<Vec<u32>>(&f), (vec![], true));
        assert_eq!(std::fs::read(t.0.join("a.json.bak")).unwrap(), b"[1,");
    }
    /// Abierto sin compartir, como lo tendría un antivirus o un respaldo.
    pub fn hold(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }
    #[test]
    fn ocupado_no_es_vacio() {
        let t = Temp::new("ocupado");
        let f = t.0.join("a.json");
        std::fs::write(&f, b"[1]").unwrap();
        let h = hold(&f);
        assert_eq!(load_json::<Vec<u32>>(&f), (vec![], false));
        let free = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(h);
        });
        assert_eq!(load_json::<Vec<u32>>(&f), (vec![1], true));
        free.join().unwrap();
    }
    #[test]
    fn limpia_texto() {
        assert_eq!(clean("  a\u{7}b\nc  ", 10), "ab\nc");
        assert_eq!(clean("áéíóú", 3), "áéí");
    }
}
