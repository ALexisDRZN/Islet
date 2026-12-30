//! Carpeta temporal de WebView2. Cada sesión usa una propia y se borra al cerrar: nada queda en disco.
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT},
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};

const PREFIX: &str = "sesion-";
static NEXT: AtomicU32 = AtomicU32::new(1);

/// `raiz/sesion-<pid>-<n>`. Todavía no existe; la crea WebView2.
pub fn session_dir(root: &Path) -> PathBuf {
    loop {
        // Windows reutiliza los pid: una carpeta que ya exista es resto de otra ejecución.
        let dir = root.join(format!("{PREFIX}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        if !dir.exists() {
            return dir;
        }
    }
}
/// WebView2 crea dentro rutas largas y, si pasan del límite de Windows, falla o se queda sin contestar.
/// Comprobado: con 199 funciona y con 235 no.
pub fn fits(dir: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    dir.as_os_str().encode_wide().count() <= 200
}
/// Proceso dueño de una carpeta de sesión; None si la carpeta no es nuestra.
fn owner(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix(PREFIX)?.split_once('-')?;
    n.parse::<u32>().ok()?;
    pid.parse().ok()
}

pub struct Process(HANDLE);
// SAFETY: un HANDLE de proceso se puede usar desde cualquier hilo.
unsafe impl Send for Process {}
impl Process {
    pub fn open(pid: u32) -> Option<Self> {
        // SAFETY: solo pide permiso para esperar a que termine.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok().map(Self)
    }
    /// true si terminó dentro del plazo.
    pub fn wait(&self, limit: Duration) -> bool {
        // SAFETY: el HANDLE vive mientras exista `self`.
        unsafe { WaitForSingleObject(self.0, limit.as_millis() as u32) != WAIT_TIMEOUT }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: es nuestro y se cierra una sola vez.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Espera a que el navegador suelte los archivos y borra la carpeta. Bloquea: usar en un hilo aparte.
pub fn remove_session(dir: &Path, browser: Option<Process>) -> bool {
    if let Some(p) = browser {
        p.wait(Duration::from_secs(10));
    }
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(150)),
            // La siguiente vez que arranque Islet se recoge.
            Err(_) => return false,
        }
    }
}
/// Borra lo que dejó una ejecución que terminó mal. No toca sesiones vivas ni carpetas ajenas.
pub fn purge(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(owner) else { continue };
        let alive = pid == std::process::id() || Process::open(pid).is_some_and(|p| !p.wait(Duration::ZERO));
        if !alive && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_recoge_sesiones_muertas() {
        let root = std::env::temp_dir().join(format!("islet-web-prueba-{}", std::process::id()));
        let live = session_dir(&root);
        // Los pid de Windows son múltiplos de 4: este no existe.
        let dead = root.join("sesion-4294967291-1");
        let other = root.join("fotos");
        for d in [&live, &dead, &other] {
            std::fs::create_dir_all(d.join("x")).expect("crear");
        }
        purge(&root);
        assert!(live.exists() && other.exists() && !dead.exists());
        assert!(remove_session(&live, None) && !live.exists());
        assert!(remove_session(&live, None), "borrar dos veces no falla");
        std::fs::remove_dir_all(&root).expect("limpiar");
    }
    #[test]
    fn no_reutiliza_carpetas_ni_acepta_rutas_enormes() {
        let root = std::env::temp_dir().join(format!("islet-web-reuso-{}", std::process::id()));
        let n = NEXT.load(Ordering::Relaxed);
        for i in n..n + 20 {
            std::fs::create_dir_all(root.join(format!("{PREFIX}{}-{i}", std::process::id()))).expect("crear");
        }
        assert!(!session_dir(&root).exists());
        std::fs::remove_dir_all(&root).expect("limpiar");
        assert!(fits(Path::new(r"C:\Users\alguien\AppData\Local\Islet\web\sesion-1-1")) && !fits(&Path::new("C:").join("ñ".repeat(230))));
    }
    #[test]
    fn nombres() {
        assert_eq!(owner("sesion-12-3"), Some(12));
        for n in ["sesion-", "sesion-x-1", "sesion-1", "otra-1-2", "sesion-1-x"] {
            assert_eq!(owner(n), None, "{n}");
        }
    }
}
