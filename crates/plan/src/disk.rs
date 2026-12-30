//! Archivos propios: guardado medio segundo después del último cambio y lectura que aparta lo dañado sin perderlo.
use crate::time::Now;
use islet_core::files;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
    },
};

const DELAY: Duration = Duration::from_millis(500);
/// Escribir sin parar no puede aplazar el guardado para siempre.
const MAX_DELAY: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(3);

pub struct Disk {
    path: PathBuf,
    /// Mientras el archivo exista y no se haya podido leer ni apartar, no se escribe encima.
    read: bool,
    first: Option<Instant>,
    last: Option<Instant>,
    retry: Option<Instant>,
    failing: bool,
}
#[derive(Debug, PartialEq)]
pub enum Read<T> {
    Got(T),
    /// Esto se entendió; el original quedó en `.bak`.
    Damaged(T),
    Busy,
}
/// Convierte lo que se pueda. Lo que no, pone `bad`.
pub fn take<T: DeserializeOwned>(v: Value, bad: &mut bool) -> Option<T> {
    let r = serde_json::from_value(v).ok();
    *bad |= r.is_none();
    r
}
pub fn take_list<T: DeserializeOwned>(v: Value, bad: &mut bool) -> Vec<T> {
    match v {
        Value::Array(a) => a.into_iter().filter_map(|v| take(v, bad)).collect(),
        Value::Null => Vec::new(),
        _ => {
            *bad = true;
            Vec::new()
        }
    }
}
impl Disk {
    pub fn new(path: PathBuf) -> Self {
        Self { path, read: false, first: None, last: None, retry: None, failing: false }
    }
    pub fn read<T>(&mut self, now: Now, convert: impl Fn(Value, &mut bool) -> T) -> Read<T> {
        let mut bad = false;
        let v = match files::read(&self.path) {
            Ok(None) => Value::Null,
            Ok(Some(b)) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                bad = true;
                Value::Null
            }),
            Err(_) => {
                self.retry = Some(now.mono + RETRY);
                return Read::Busy;
            }
        };
        let t = convert(v, &mut bad);
        if bad && files::back_up(&self.path).is_err() {
            self.retry = Some(now.mono + RETRY);
            return Read::Busy;
        }
        (self.read, self.retry) = (true, None);
        if bad {
            Read::Damaged(t)
        } else {
            Read::Got(t)
        }
    }
    pub fn pending_read(&self, now: Now) -> bool {
        !self.read && self.retry.is_none_or(|r| r <= now.mono)
    }
    /// Último intento antes de cerrar.
    pub fn hurry(&mut self) {
        if !self.read {
            self.retry = None;
        }
    }
    pub fn touch(&mut self, now: Now) {
        self.first.get_or_insert(now.mono);
        self.last = Some(now.mono);
    }
    pub fn due(&self) -> Option<Instant> {
        if !self.read || self.retry.is_some() {
            return self.retry;
        }
        Some((self.last? + DELAY).min(self.first? + MAX_DELAY))
    }
    /// Guarda si toca o si `force`. `true`: acaba de empezar a fallar y conviene avisar.
    pub fn save<T: Serialize>(&mut self, now: Now, force: bool, value: impl FnOnce() -> T) -> bool {
        if !self.read || self.first.is_none() || !(force || self.due().is_some_and(|d| d <= now.mono)) {
            return false;
        }
        let ok = serde_json::to_vec_pretty(&value()).is_ok_and(|b| files::write_atomic(&self.path, &b).is_ok());
        if ok {
            (self.first, self.last, self.retry, self.failing) = (None, None, None, false);
            return false;
        }
        self.retry = Some(now.mono + RETRY);
        !std::mem::replace(&mut self.failing, true)
    }
}

const ENTROPY: &[u8] = b"Islet calendario";
fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 }
}
/// SAFETY: `b` debe venir de DPAPI, que reserva con LocalAlloc.
unsafe fn collect(b: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    unsafe {
        let v = std::slice::from_raw_parts(b.pbData, b.cbData as usize).to_vec();
        std::ptr::write_bytes(b.pbData, 0, b.cbData as usize);
        LocalFree(Some(HLOCAL(b.pbData as _)));
        v
    }
}
/// Cifra para este usuario de Windows; en hexadecimal.
pub fn protect(text: &str) -> Option<String> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: las entradas viven durante la llamada; la salida es nuestra si tuvo éxito.
    let b = unsafe {
        CryptProtectData(&blob(text.as_bytes()), PCWSTR::null(), Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        collect(out)
    };
    Some(b.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn unprotect(hex: &str) -> Option<String> {
    if hex.len() % 2 != 0 || !hex.is_ascii() {
        return None;
    }
    let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16)).collect::<Result<_, _>>().ok()?;
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: igual que en `protect`.
    let b = unsafe {
        CryptUnprotectData(&blob(&b), None, Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        collect(out)
    };
    String::from_utf8(b).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// Carpeta temporal que se borra sola.
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("islet-plan-{}-{name}", std::process::id()));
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
    fn after(n: Now, ms: u64) -> Now {
        Now { mono: n.mono + Duration::from_millis(ms), ..n }
    }
    #[test]
    fn dpapi_ida_y_vuelta() {
        let h = protect("https://a.com/ñ").unwrap();
        assert!(h.len() > 100 && !h.contains("a.com"));
        assert_eq!(unprotect(&h).as_deref(), Some("https://a.com/ñ"));
        let mut other = h.clone().into_bytes();
        let i = other.len() - 9;
        other[i] = if other[i] == b'0' { b'1' } else { b'0' };
        for bad in ["", "0", "zz", "ñ", "00ff", std::str::from_utf8(&other).unwrap()] {
            assert_eq!(unprotect(bad), None);
        }
    }
    #[test]
    fn se_guarda_medio_segundo_despues() {
        let t = Temp::new("demora");
        let f = t.0.join("a.json");
        let mut d = Disk::new(f.clone());
        let n = Now::read();
        assert_eq!(d.read(n, take_list::<u32>), Read::Got(vec![]));
        assert!(d.due().is_none());
        d.touch(n);
        d.touch(after(n, 300));
        d.save(after(n, 700), false, || [1]);
        assert!(!f.exists());
        d.save(after(n, 800), false, || [1]);
        assert_eq!(std::fs::read_to_string(&f).unwrap().split_whitespace().collect::<String>(), "[1]");
        // Escribiendo sin parar, a los 5 s se guarda igual.
        (0..25).for_each(|i| d.touch(after(n, 1000 + i * 200)));
        assert_eq!(d.due(), Some(after(n, 6000).mono));
    }
    #[test]
    fn danado_se_aparta_y_se_rescata_lo_sano() {
        let t = Temp::new("rescate");
        let f = t.0.join("a.json");
        std::fs::write(&f, br#"[1,"x",3]"#).unwrap();
        assert_eq!(Disk::new(f.clone()).read(Now::read(), take_list::<u32>), Read::Damaged(vec![1, 3]));
        assert_eq!(std::fs::read(t.0.join("a.json.bak")).unwrap(), br#"[1,"x",3]"#);
        std::fs::write(&f, b"[1,").unwrap();
        assert_eq!(Disk::new(f).read(Now::read(), take_list::<u32>), Read::Damaged(vec![]));
    }
    #[test]
    fn si_no_se_puede_guardar_avisa_una_vez_y_reintenta() {
        let t = Temp::new("falla");
        let f = t.0.join("a.json");
        let mut d = Disk::new(f.clone());
        let n = Now::read();
        d.read(n, take_list::<u32>);
        // Una carpeta con ese nombre impide el renombrado.
        std::fs::create_dir(&f).unwrap();
        d.touch(n);
        assert!(d.save(after(n, 600), false, || [1]));
        assert_eq!(d.due(), Some(after(n, 3600).mono));
        assert!(!d.save(after(n, 3600), false, || [1]));
        std::fs::remove_dir(&f).unwrap();
        d.save(after(n, 7000), false, || [1]);
        assert!(f.is_file() && d.due().is_none());
    }
}
