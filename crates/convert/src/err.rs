//! Errores con mensaje listo para mostrar y contexto de una conversión.
use crate::Options;
use std::{io, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}};

#[derive(Debug, PartialEq)]
pub(crate) enum Fail { Cancelled, Msg(String), /** Error de un archivo concreto entre varios. */ In(PathBuf, String) }
impl Fail {
    pub fn of(self, file: &Path) -> Self { if let Fail::Msg(m) = self { Fail::In(file.to_owned(), m) } else { self } }
}
pub(crate) type Res<T> = Result<T, Fail>;
impl From<&str> for Fail { fn from(s: &str) -> Self { Fail::Msg(s.into()) } }
impl From<String> for Fail { fn from(s: String) -> Self { Fail::Msg(s) } }

fn known(code: u32) -> Option<&'static str> {
    Some(match code {
        0x88982F50 => "A Windows le falta el códec para este formato (se instala gratis desde Microsoft Store).",
        0x88982F07 | 0x88982F60 | 0x88982F61 | 0x88982F62 | 0x88982F63 | 0x88982F70 | 0x88982F72 => "La imagen está dañada o no es del tipo que indica su nombre.",
        0x88982F8B | 0xC00D5212 => "A Windows le falta el códec para este formato (se instala gratis desde Microsoft Store).",
        0x80070005 => "Windows no dio permiso para leer el archivo o escribir en su carpeta.",
        0x80070020 | 0x80070021 => "Otro programa tiene abierto el archivo.",
        0x80070002 | 0x80070003 => "El archivo ya no está en su lugar.",
        0x80070070 | 0x80070027 => "No hay espacio suficiente en el disco.",
        0x8007000E => "No hay memoria suficiente para este archivo.",
        0x80070013 => "El disco está protegido contra escritura.",
        0x8007052B | 0x80048040 => "El PDF está protegido con contraseña. Quítasela y vuelve a intentarlo.",
        _ => return None,
    })
}
impl From<windows::core::Error> for Fail {
    fn from(e: windows::core::Error) -> Self {
        let code = e.code().0 as u32;
        Fail::Msg(known(code).map(str::to_owned).unwrap_or_else(|| format!("Windows no pudo completar la conversión (0x{code:08X}).")))
    }
}
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        let hr = e.raw_os_error().map(|c| 0x80070000 | (c as u32 & 0xFFFF));
        Fail::Msg(hr.and_then(known).map(str::to_owned).unwrap_or_else(|| match e.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => "El archivo está incompleto o dañado.".into(),
            _ => format!("No se pudo leer o escribir el archivo ({}).", e.raw_os_error().map(|c| c.to_string()).unwrap_or_else(|| e.kind().to_string())),
        }))
    }
}
impl From<lopdf::Error> for Fail {
    fn from(e: lopdf::Error) -> Self {
        match e {
            lopdf::Error::IO(e) => e.into(),
            lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_) => "El PDF está protegido con contraseña. Quítasela y vuelve a intentarlo.".into(),
            lopdf::Error::Unimplemented(_) => "El PDF usa una función que Islet todavía no entiende.".into(),
            _ => "El PDF está dañado o no se puede leer.".into(),
        }
    }
}

pub(crate) struct Ctx<'a> {
    pub cancel: &'a AtomicBool,
    pub opts: &'a Options,
    pub report: &'a (dyn Fn(f32) + Sync),
    pub note: &'a (dyn Fn(String) + Sync),
}
impl Ctx<'_> {
    pub fn check(&self) -> Res<()> { if self.cancel.load(Ordering::Relaxed) { Err(Fail::Cancelled) } else { Ok(()) } }
    pub fn progress(&self, f: f32) -> Res<()> { self.check()?; (self.report)(f.clamp(0.0, 1.0)); Ok(()) }
    /// Subtramo del progreso de este contexto.
    pub fn part<R>(&self, from: f32, to: f32, f: impl FnOnce(&Ctx) -> R) -> R {
        f(&Ctx { report: &|p| (self.report)(from + (to - from) * p), ..*self })
    }
}

#[cfg(test)]
pub(crate) fn test_ctx<R>(opts: &Options, f: impl FnOnce(&Ctx) -> R) -> R {
    f(&Ctx { cancel: &AtomicBool::new(false), opts, report: &|_| (), note: &|_| () })
}
