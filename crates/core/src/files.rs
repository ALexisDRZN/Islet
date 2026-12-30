//! Archivos propios (configuración, recordatorios, estante): leer sin confundir "ocupado" con "vacío" y guardar sin dejar nada a medias.
use std::{io::{self, ErrorKind, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, time::Duration};

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

/// `None`: el archivo no existe. `Err`: existe, pero ni reintentando ~1.5 s se pudo leer; quien llama no debe guardar encima.
/// Quita la marca BOM que anteponen el Bloc de notas y PowerShell.
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(b.strip_prefix(b"\xEF\xBB\xBF").map(<[u8]>::to_vec).unwrap_or(b))),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if tries >= 30 => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Copia lo que no se entendió a `<archivo>.bak`, para no perderlo al volver a guardar.
pub fn back_up(path: &Path) -> io::Result<()> {
    std::fs::copy(path, with_suffix(path, ".bak")).map(|_| ())
}

/// Escribe aparte, lo asienta en el disco y renombra: ni un corte de luz deja un archivo a medias.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = with_suffix(path, &format!(".{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        // Un antivirus o un lector puede tener abierto el destino un instante.
        let mut tries = 0;
        loop {
            match std::fs::rename(&tmp, path) {
                Err(e) if tries < 10 && e.kind() != ErrorKind::NotFound => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(15));
                }
                r => return r,
            }
        }
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
