//! Un sitio con sesión guardada: qué direcciones acepta, qué archivos no deja bajar y dónde vive su carpeta.
use crate::{address, profile};
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

#[derive(Clone)]
pub struct Site {
    /// Nombre de su carpeta: letras minúsculas, cifras y guiones.
    pub id: String,
    pub name: String,
    pub url: String,
    /// Direcciones que se abren dentro: el sitio y sus páginas de inicio de sesión.
    pub allows: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}
impl std::fmt::Debug for Site {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Site").field("id", &self.id).finish_non_exhaustive()
    }
}
impl Site {
    pub(crate) fn accepts(&self, url: &str) -> bool {
        url.eq_ignore_ascii_case(address::BLANK) || (address::is_web(url) && (self.allows)(url))
    }
}

/// None si el nombre pudiera salirse de la carpeta de datos.
pub(crate) fn folder(data_dir: &Path, id: &str) -> Option<PathBuf> {
    let ok = !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then(|| data_dir.join("chats").join(id))
}
/// Si ese sitio ya guardó algo en esta PC.
pub fn has_site_data(data_dir: &Path, id: &str) -> bool {
    folder(data_dir, id).is_some_and(|d| d.exists() || doomed(&d).exists())
}
/// Lo que se está borrando. El punto no cabe en el `id` de un sitio: no puede ser la carpeta de otro.
fn doomed(dir: &Path) -> PathBuf {
    dir.with_extension("borrar")
}
/// Cierra la sesión guardada de un sitio borrando su carpeta. Bloquea hasta 15 s, lo que tarda en cerrar su navegador; su
/// `Browser` ya debe estar soltado. false si no se pudo: o no se borró nada, o quedan restos que ya no son una sesión.
pub fn erase_site(data_dir: &Path, id: &str) -> bool {
    folder(data_dir, id).is_some_and(|d| erase(&d, Duration::from_secs(15)))
}
fn erase(dir: &Path, limit: Duration) -> bool {
    use std::io::ErrorKind::NotFound;
    let (until, doomed) = (Instant::now() + limit, doomed(dir));
    loop {
        // Windows no deja renombrar una carpeta con archivos abiertos: así no se borra a medias bajo un navegador vivo.
        let clean = std::fs::remove_dir_all(&doomed).map_or_else(|e| e.kind() == NotFound, |_| true);
        match clean.then(|| std::fs::rename(dir, &doomed)) {
            Some(Ok(())) => return profile::remove_session(&doomed, None),
            Some(Err(e)) if e.kind() == NotFound => return true,
            _ if Instant::now() < until => std::thread::sleep(Duration::from_millis(150)),
            _ => return false,
        }
    }
}

/// Archivos que ejecutan algo al abrirlos, o que los esconden dentro de una imagen de disco.
const PROGRAMS: [&str; 75] = [
    "exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "msp", "mst", "com", "scr", "pif", "cpl", "bat", "cmd", "ps1", "psm1", "psd1", "vbs",
    "vbe", "js", "jse", "wsf", "wsh", "hta", "sct", "reg", "lnk", "url", "scf", "inf", "jar", "jnlp", "dll", "ocx", "sys", "drv", "msc", "application", "gadget",
    "appref-ms", "settingcontent-ms", "chm", "iso", "img", "vhd", "vhdx", "library-ms", "search-ms", "searchconnector-ms", "xll", "wll", "xlam", "ppam", "diagcab", "diagcfg", "diagpkg", "cab",
    "py", "pyw", "pyc", "pyz", "pyzw", "wsc", "ps1xml", "psc1", "cdxml", "rdp", "theme", "themepack", "deskthemepack", "website", "hlp", "rgs", "udl",
];
pub(crate) fn is_program(path: &str) -> bool {
    // Windows ignora los puntos y espacios del final, y lo que sigue a `:` es otro flujo del mismo archivo.
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default().split(':').next().unwrap_or_default().trim_end_matches(['.', ' ']);
    name.rsplit_once('.').is_some_and(|(_, e)| PROGRAMS.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programas() {
        for p in [r"C:\D\a.exe", "x.EXE", "informe.pdf.scr", "a.exe. ", "a.bat::$DATA", "disco.iso", "x/y.js", "codigo.py", "suma.xll", "PC.rdp", "a.diagcab"] {
            assert!(is_program(p), "{p}");
        }
        for p in [r"C:\D.exe\foto.png", "informe.pdf", "datos.json", "exe", "", "codigo.rs", "a.exe.txt"] {
            assert!(!is_program(p), "{p}");
        }
    }
    #[test]
    fn la_carpeta_no_se_sale() {
        let d = Path::new("d");
        assert_eq!(folder(d, "chatgpt"), Some(d.join("chats").join("chatgpt")));
        for bad in ["", "..", "a/b", r"a\b", "C:", "A", "a."] {
            assert_eq!(folder(d, bad), None, "{bad}");
        }
        let root = std::env::temp_dir().join(format!("islet-web-sitio-{}", std::process::id()));
        std::fs::create_dir_all(root.join("chats/uno/x")).expect("crear");
        std::fs::create_dir_all(root.join("chats/dos")).expect("crear");
        assert!(has_site_data(&root, "uno") && erase_site(&root, "uno") && !has_site_data(&root, "uno") && has_site_data(&root, "dos"));
        assert!(!erase_site(&root, ".."));
        std::fs::remove_dir_all(&root).expect("limpiar");
    }
    /// Un navegador que todavía cierra tiene archivos abiertos: no se borra a medias, y al soltarlos sí.
    #[test]
    fn borrar_espera_a_que_suelte_los_archivos() {
        let root = std::env::temp_dir().join(format!("islet-web-borrar-{}", std::process::id()));
        let dir = root.join("chats/uno");
        std::fs::create_dir_all(dir.join("x")).expect("crear");
        std::fs::write(dir.join("a"), "galleta").expect("crear");
        let open = std::fs::File::create(dir.join("x/en-uso")).expect("crear");
        assert!(!erase(&dir, Duration::from_millis(300)));
        assert!(dir.join("a").exists() && has_site_data(&root, "uno"), "nada a medias");
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(open);
        });
        assert!(erase(&dir, Duration::from_secs(10)) && !has_site_data(&root, "uno"));
        closing.join().expect("hilo");
        // Restos de un borrado que no terminó.
        std::fs::create_dir_all(doomed(&dir)).expect("crear");
        assert!(has_site_data(&root, "uno") && erase_site(&root, "uno") && !has_site_data(&root, "uno"));
        std::fs::remove_dir_all(&root).expect("limpiar");
    }
    #[test]
    fn solo_sus_paginas() {
        let s = Site { id: "x".into(), name: "X".into(), url: "https://x.test/".into(), allows: Arc::new(|u| u.starts_with("https://x.test/") || u.starts_with("file:")) };
        assert!(s.accepts("https://x.test/a") && s.accepts("about:blank"));
        assert!(!s.accepts("https://y.test/") && !s.accepts("file:///C:/x"), "aunque la regla lo aceptara");
    }
}
