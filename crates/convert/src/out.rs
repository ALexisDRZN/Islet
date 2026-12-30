//! Salidas seguras: todo se escribe en una carpeta temporal oculta junto al destino y se mueve al final sin sobrescribir.
use crate::err::{Fail, Res};
use std::{cell::Cell, collections::BTreeSet, ffi::OsStr, fs::{self, File}, marker::PhantomData, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt}, path::{Path, PathBuf}, sync::{atomic::{AtomicU32, Ordering}, Condvar, Mutex}, time::Duration};
use windows::{core::{HRESULT, PCWSTR}, Win32::{Foundation::CloseHandle, System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION}, Storage::FileSystem::{MoveFileExW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, MOVE_FILE_FLAGS}, System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX}}};

/// Ruta terminada en cero; con prefijo `\\?\` si es larga.
pub(crate) fn wide(p: &Path) -> Vec<u16> {
    let mut v: Vec<u16> = p.as_os_str().encode_wide().collect();
    let slash = b'\\' as u16;
    if v.len() >= 240 && p.is_absolute() && !v.starts_with(&[slash, slash, b'?' as u16]) {
        v.iter_mut().for_each(|c| if *c == b'/' as u16 { *c = slash });
        let (prefix, skip) = if v.starts_with(&[slash, slash]) { (r"\\?\UNC\", 2) } else { (r"\\?\", 0) };
        v = OsStr::new(prefix).encode_wide().chain(v[skip..].iter().copied()).collect();
    }
    v.push(0);
    v
}

/// Dentro de la carpeta temporal, abierto en exclusiva mientras se usa: así se sabe si sigue viva, también desde otra PC en una
/// carpeta de red o cuando Windows ya reutilizó el número de proceso.
const LOCK: &str = ".en-uso";
pub(crate) struct Work { dir: PathBuf, dest: PathBuf, lock: Option<File> }
impl Work {
    pub fn new(dest: &Path) -> Res<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        sweep(dest);
        for _ in 0..1000 {
            let dir = dest.join(format!("~islet-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            match fs::create_dir(&dir) {
                Ok(()) => {
                    let w = wide(&dir);
                    // SAFETY: `w` termina en cero y vive durante la llamada. Ocultarla es solo estético.
                    let _ = unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_ATTRIBUTE_HIDDEN) };
                    let lock = File::options().write(true).create_new(true).share_mode(0).open(dir.join(LOCK)).ok();
                    return Ok(Self { dir, dest: dest.to_owned(), lock });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("La carpeta de destino ya no existe.".into()),
                Err(e) => return Err(e.into()),
            }
        }
        Err("No se pudo crear la carpeta temporal.".into())
    }
    pub fn path(&self, name: &str) -> PathBuf { self.dir.join(name) }
    /// Mueve `name` (archivo o carpeta) a su lugar con un nombre libre.
    pub fn publish(&self, name: &str, stem: &str, ext: &str) -> Res<PathBuf> {
        let from = wide(&self.path(name));
        let mut busy = 0;
        let mut n = 1;
        while n < 10_000 {
            let to = self.dest.join(numbered(stem, ext, n));
            if to.symlink_metadata().is_ok() { n += 1; continue; }
            let w = wide(&to);
            // SAFETY: ambas cadenas terminan en cero. Sin REPLACE_EXISTING, Windows falla si el nombre se ocupó entretanto.
            match unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(w.as_ptr()), MOVE_FILE_FLAGS(0)) } {
                Ok(()) => return Ok(to),
                Err(e) if [win32(183), win32(80)].contains(&e.code()) => n += 1,
                // El antivirus o el indexador pueden retener un archivo recién escrito.
                Err(e) if [win32(32), win32(5)].contains(&e.code()) && busy < 20 => { busy += 1; std::thread::sleep(Duration::from_millis(50)); }
                Err(e) => return Err(e.into()),
            }
        }
        Err("No se encontró un nombre libre para guardar el resultado.".into())
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.lock = None;
        for _ in 0..20 {
            if fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
/// Borra las carpetas temporales que dejó un Islet que se cerró de golpe. Una sola vez por carpeta de destino.
static SEEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
fn sweep(dest: &Path) {
    if !SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(dest.to_owned()) { return; }
    for e in fs::read_dir(dest).into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(owner).filter(|p| *p != std::process::id()) else { continue };
        let lock = e.path().join(LOCK);
        let orphan = if lock.exists() { File::options().write(true).share_mode(0).open(&lock).is_ok() } else { !alive(pid) };
        if orphan && e.file_type().is_ok_and(|t| t.is_dir()) { let _ = fs::remove_dir_all(e.path()); }
    }
}
/// Proceso dueño de una carpeta `~islet-<pid>-<n>`; `None` si el nombre no es exactamente así.
fn owner(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix("~islet-")?.split_once('-')?;
    n.parse::<u32>().ok()?;
    pid.parse().ok()
}
fn alive(pid: u32) -> bool {
    // SAFETY: solo consulta; el identificador se cierra enseguida. Ante la duda (sin permiso) se da por vivo.
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => { let _ = CloseHandle(h); true }
            Err(e) => e.code() != win32(87),
        }
    }
}
fn win32(code: u32) -> HRESULT { HRESULT((0x80070000 | code) as i32) }

pub(crate) fn numbered(stem: &str, ext: &str, n: u32) -> String {
    let mut s = stem.trim_end_matches(['.', ' ']).to_owned();
    // Deja sitio al número y la extensión dentro de los 255 UTF-16 que admite NTFS.
    while s.encode_utf16().count() > 220 { s.pop(); }
    if s.is_empty() { s.push_str("archivo"); }
    if n > 1 { s.push_str(&format!(" ({n})")); }
    if !ext.is_empty() { s.push('.'); s.push_str(ext); }
    s
}
pub(crate) fn stem(p: &Path) -> String { p.file_stem().unwrap_or_default().to_string_lossy().into_owned() }

/// Presupuesto global de memoria para mapas de bits completos: varias fotos enormes a la vez esperan su turno.
pub(crate) struct Mem(u64, PhantomData<*const ()>);
static USED: Mutex<u64> = Mutex::new(0);
static FREED: Condvar = Condvar::new();
thread_local! { /** Lo que este hilo ya tiene reservado. */ static MINE: Cell<u64> = const { Cell::new(0) }; }
fn physical() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: estructura propia con dwLength correcto.
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() { return (8 << 30, 2 << 30); }
    (m.ullTotalPhys, m.ullAvailPhys)
}
pub(crate) fn reserve(bytes: u64, check: &dyn Fn() -> Res<()>) -> Res<Mem> {
    let (total, free) = physical();
    if bytes > 64 << 20 && bytes > free / 10 * 8 { return Err("La imagen es demasiado grande para la memoria libre de esta PC.".into()); }
    wait_turn(bytes, total / 6, check)
}
fn wait_turn(bytes: u64, limit: u64, check: &dyn Fn() -> Res<()>) -> Res<Mem> {
    let mut used = USED.lock().unwrap_or_else(|e| e.into_inner());
    // Quien ya tiene una reserva no espera otra: dos hilos así se esperarían mutuamente para siempre.
    while MINE.get() == 0 && *used > 0 && *used + bytes > limit {
        check()?;
        used = FREED.wait_timeout(used, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
    }
    *used += bytes;
    MINE.set(MINE.get() + bytes);
    Ok(Mem(bytes, PhantomData))
}
impl Drop for Mem {
    fn drop(&mut self) {
        MINE.set(MINE.get() - self.0);
        *USED.lock().unwrap_or_else(|e| e.into_inner()) -= self.0;
        FREED.notify_all();
    }
}

/// Reparte `n` tareas entre hilos y devuelve los resultados en orden; se detiene al primer error.
pub(crate) fn parallel<T: Send, S>(n: usize, threads: usize, init: impl Fn() -> Res<S> + Sync, run: impl Fn(&mut S, usize) -> Res<T> + Sync) -> Res<Vec<T>> {
    let next = AtomicU32::new(0);
    let failed: Mutex<Option<Fail>> = Mutex::new(None);
    let done: Mutex<Vec<Option<T>>> = Mutex::new((0..n).map(|_| None).collect());
    let work = || {
        let result = (|| {
            let mut state = init()?;
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                if i >= n || failed.lock().is_ok_and(|f| f.is_some()) { return Ok(()); }
                let r = run(&mut state, i)?;
                done.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
            }
        })();
        if let Err(e) = result { failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e); }
    };
    let threads = threads.clamp(1, n.max(1));
    std::thread::scope(|s| {
        for _ in 1..threads { let _ = std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(s, work); }
        work();
    });
    if let Some(e) = failed.into_inner().unwrap_or_else(|e| e.into_inner()) { return Err(e); }
    done.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().map(|x| x.ok_or_else(|| "La conversión quedó incompleta.".into())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nombres() {
        assert_eq!(numbered("foto", "pdf", 1), "foto.pdf");
        assert_eq!(numbered("foto", "pdf", 2), "foto (2).pdf");
        assert_eq!(numbered("notas (páginas)", "", 3), "notas (páginas) (3)");
        assert_eq!(numbered("raro. ", "txt", 1), "raro.txt");
        assert!(numbered(&"ñ".repeat(400), "docx", 12).encode_utf16().count() < 255);
    }
    #[test]
    fn solo_barre_lo_suyo() {
        assert_eq!(owner("~islet-123-0"), Some(123));
        for n in ["~islet-", "~islet-123", "~islet-a-0", "~islet-1-0-copia", "islet-1-0", "~islet-1-x"] { assert_eq!(owner(n), None, "{n}"); }
        assert!(alive(std::process::id()) && !alive(u32::MAX - 3));
        let dir = std::env::temp_dir().join(format!("islet-barre-{}", std::process::id()));
        for d in ["~islet-4294967292-0", "~islet-mio", "otra"] { fs::create_dir_all(dir.join(d)).unwrap(); fs::write(dir.join(d).join("x"), "x").unwrap(); }
        sweep(&dir);
        assert!(!dir.join("~islet-4294967292-0").exists() && dir.join("~islet-mio/x").exists() && dir.join("otra/x").exists());
        // Un proceso que no existe aquí, pero con la carpeta en uso (otra PC): no se toca hasta que la suelte.
        let mine = Work::new(&dir).unwrap();
        let other = dir.join("~islet-4294967292-7");
        fs::create_dir(&other).unwrap();
        let busy = File::options().write(true).create_new(true).share_mode(0).open(other.join(LOCK)).unwrap();
        let again = || { SEEN.lock().unwrap().remove(&dir); sweep(&dir) };
        again();
        assert!(other.exists());
        drop(busy);
        again();
        assert!(!other.exists() && mine.path("").exists());
        drop(mine);
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn reservas_sin_abrazo_mortal() {
        // Cada hilo guarda una reserva y pide otra; juntas pasan del límite.
        let go = std::sync::Arc::new(std::sync::Barrier::new(3));
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..3 {
            let (go, tx) = (go.clone(), tx.clone());
            std::thread::spawn(move || {
                let a = wait_turn(100, u64::MAX, &|| Ok(())).unwrap();
                go.wait();
                let b = wait_turn(100, 250, &|| Ok(())).unwrap();
                drop((a, b));
                tx.send(()).unwrap();
            });
        }
        for _ in 0..3 { rx.recv_timeout(Duration::from_secs(5)).expect("se quedaron esperando"); }
    }
    #[test]
    fn no_sobrescribe_y_limpia() {
        let dir = std::env::temp_dir().join(format!("islet-out-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), "original").unwrap();
        {
            let w = Work::new(&dir).unwrap();
            fs::write(w.path("x"), "nuevo").unwrap();
            assert_eq!(w.publish("x", "a", "txt").unwrap(), dir.join("a (2).txt"));
            fs::write(w.path("y"), "abandonado").unwrap();
        }
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "original");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn en_paralelo_conserva_orden_y_corta() {
        assert_eq!(parallel(50, 4, || Ok(()), |_, i| Ok(i * 2)).unwrap(), (0..50).map(|i| i * 2).collect::<Vec<_>>());
        assert_eq!(parallel(50, 4, || Ok(()), |_, i| if i == 7 { Err::<(), _>("x".into()) } else { Ok(()) }), Err("x".into()));
    }
}
