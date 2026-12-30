//! Nombres y carpetas de lo que se guarda.
use std::{os::windows::ffi::OsStrExt, path::{Path, PathBuf}, time::Duration};
use windows::{core::{GUID, PCWSTR}, Win32::{Storage::FileSystem::GetDiskFreeSpaceExW, System::{Com::CoTaskMemFree, SystemInformation::GetLocalTime}, UI::Shell::*}};

fn known(id: &GUID, env: &str) -> PathBuf {
    // SAFETY: Windows reserva el texto y aquí se libera tras copiarlo.
    let found = unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s
        })
    };
    found.map_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(env), PathBuf::from)
}
pub fn pictures() -> PathBuf {
    known(&FOLDERID_Pictures, "Pictures").join("Islet")
}
pub fn videos() -> PathBuf {
    known(&FOLDERID_Videos, "Videos").join("Islet")
}
/// Bytes que el usuario puede escribir en esa carpeta. Si no se sabe, no estorba.
pub fn free_space(dir: &Path) -> u64 {
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut n = u64::MAX;
    // SAFETY: texto terminado en cero y puntero a una variable local.
    let _ = unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut n), None, None) };
    n
}
/// `Captura 2026-03-09 18-04-31.png`, o con ` (2)` si ya existe.
pub fn free_name(dir: &Path, what: &str, ext: &str) -> PathBuf {
    let t = unsafe { GetLocalTime() };
    let stamp = format!("{what} {:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    unused(dir, &stamp, ext)
}
fn unused(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..).map(|i| dir.join(if i == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({i}).{ext}") })).find(|p| !p.exists()).unwrap_or_default()
}
/// Guarda con un nombre libre. De uno en uno: dos capturas del mismo segundo elegirían el mismo.
pub fn save_new(dir: &Path, what: &str, ext: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = free_name(dir, what, ext);
    islet_core::files::write_atomic(&path, data)?;
    Ok(path)
}
/// Un antivirus puede tener abierto un archivo recién escrito.
pub fn rename(from: &Path, to: &Path) -> bool {
    (0..20).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::rename(from, to).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_la_vez_no_se_pisan() {
        let d = std::env::temp_dir().join(format!("islet-capture-a-la-vez-{}", std::process::id()));
        std::thread::scope(|s| (0..12u8).for_each(|i| drop(s.spawn({ let d = &d; move || save_new(d, "Captura", "png", &[i]).unwrap() }))));
        let mut all: Vec<u8> = std::fs::read_dir(&d).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap()[0]).collect();
        all.sort();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(all, (0..12).collect::<Vec<_>>());
    }
    #[test]
    fn nombres_libres() {
        let d = std::env::temp_dir().join(format!("islet-capture-nombres-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(unused(&d, "a", "png"), d.join("a.png"));
        std::fs::write(d.join("a.png"), b"x").unwrap();
        assert_eq!(unused(&d, "a", "png"), d.join("a (2).png"));
        let n = free_name(&d, "Captura", "png").file_name().unwrap().to_string_lossy().into_owned();
        assert!(n.starts_with("Captura 20") && n.len() == "Captura 2026-03-09 18-04-31.png".len(), "{n}");
        assert!(free_space(&d) > 0);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
