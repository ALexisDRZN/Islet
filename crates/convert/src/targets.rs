//! Qué se puede hacer con cada archivo en esta PC.
use crate::{ffmpeg, office::App, wic::Wic, Target};
use std::{path::{Path, PathBuf}, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind { Image, Pdf, Word, Excel, PowerPoint, Video, Audio }

pub(crate) fn ext(p: &Path) -> String { p.extension().unwrap_or_default().to_string_lossy().to_lowercase() }

struct Codecs { read: Vec<String>, webp: bool }
static CODECS: OnceLock<Codecs> = OnceLock::new();
fn codecs() -> &'static Codecs {
    // En un hilo aparte: quien llama puede ser el de la interfaz, con otro modo de COM.
    CODECS.get_or_init(|| std::thread::spawn(|| Wic::new().ok().map(|w| Codecs { read: w.extensions(), webp: w.can_encode_webp() })).join().ok().flatten().unwrap_or(Codecs { read: ["png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "ico"].map(String::from).into(), webp: false }))
}
pub(crate) fn wic_webp() -> bool { codecs().webp }

pub(crate) fn kind(p: &Path) -> Option<Kind> {
    let e = ext(p);
    Some(match e.as_str() {
        "" => return None,
        "pdf" => Kind::Pdf,
        "docx" | "doc" | "rtf" | "odt" | "txt" => Kind::Word,
        "xlsx" | "xls" => Kind::Excel,
        "pptx" | "ppt" => Kind::PowerPoint,
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "mpg" | "mpeg" | "ts" | "m2ts" | "3gp" | "flv" => Kind::Video,
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "ogg" | "oga" | "opus" | "wma" | "aiff" | "aif" => Kind::Audio,
        // Con ffmpeg estas se abren aunque Windows no tenga el códec.
        "webp" | "heic" | "heif" | "avif" if ffmpeg::tool().is_some() => Kind::Image,
        _ if codecs().read.contains(&e) => Kind::Image,
        _ => return None,
    })
}
/// Qué motores hay en esta PC, para mostrarlo en Ajustes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engines { pub ffmpeg: Option<PathBuf>, pub word: bool, pub excel: bool, pub powerpoint: bool, pub webp: bool }
/// Adelanta lo que no arranca procesos.
pub(crate) fn warm() { codecs(); App::Word.installed(); }
/// ¿`targets_for`, `accepts` y `engines` responden ya sin esperar? La primera búsqueda puede tardar varios segundos en frío.
pub(crate) fn ready() -> bool { CODECS.get().is_some() && ffmpeg::known() && App::known() }
/// Puede bloquear mientras `Converter::ready` sea falso (`Converter::start` adelanta la búsqueda en segundo plano).
pub fn engines() -> Engines {
    Engines { ffmpeg: ffmpeg::tool().map(|t| t.exe.clone()), word: App::Word.installed(), excel: App::Excel.installed(), powerpoint: App::PowerPoint.installed(), webp: wic_webp() || ffmpeg::can_webp() }
}

fn one(k: Kind, e: &str, has: &Engines) -> Vec<Target> {
    use Target::*;
    let av = has.ffmpeg.is_some();
    match k {
        Kind::Image => {
            let mut v = vec![Png, Jpg, Bmp, Tiff, Gif, Ico, Pdf];
            if has.webp { v.push(Webp); }
            if e == "gif" && av { v.extend([Mp4, Webm]); }
            v
        }
        // PDF aparece para poder mezclarlo con documentos; si todos ya son PDF se quita después.
        Kind::Pdf => { let mut v = vec![Png, Jpg, Txt, SplitPdf, Pdf]; if has.word { v.push(Docx); } v }
        Kind::Word if has.word => vec![Pdf],
        Kind::Excel if has.excel => vec![Pdf],
        Kind::PowerPoint if has.powerpoint => vec![Pdf],
        Kind::Video if av => vec![Mp4, Mov, Mkv, Webm, Gif, Mp3, M4a, Wav, Flac],
        Kind::Audio if av => vec![Mp3, M4a, Wav, Flac],
        _ => Vec::new(),
    }
}
/// ¿El archivo ya está en ese formato?
pub(crate) fn is_already(p: &Path, t: Target) -> bool {
    let e = ext(p);
    match t {
        Target::Jpg => matches!(e.as_str(), "jpg" | "jpeg" | "jpe" | "jfif"),
        Target::Tiff => matches!(e.as_str(), "tif" | "tiff"),
        Target::MergePdf | Target::SplitPdf => false,
        _ => e == t.extension(),
    }
}
fn common(files: &[PathBuf], has: &Engines) -> Vec<Target> {
    let Some(kinds) = files.iter().map(|f| Some((kind(f)?, ext(f)))).collect::<Option<Vec<_>>>().filter(|k| !k.is_empty()) else { return Vec::new() };
    let lists: Vec<_> = kinds.iter().map(|(k, e)| one(*k, e, has)).collect();
    let merge = files.len() > 1 && kinds.iter().all(|(k, _)| matches!(k, Kind::Image | Kind::Pdf));
    Target::ALL.into_iter().filter(|t| match t {
        Target::MergePdf => merge,
        t => lists.iter().all(|l| l.contains(t)) && !files.iter().all(|f| is_already(f, *t)),
    }).collect()
}
/// Formatos posibles para **todos** los archivos, en orden de utilidad. Mira solo nombres, no abre los archivos.
/// Si alguno ya está en un formato ofrecido, se omite al convertir (`Outcome::skipped`).
pub fn targets_for(files: &[PathBuf]) -> Vec<Target> { common(files, &engines()) }
/// ¿Hay algo que hacer con este archivo? Rápido, para decidir mientras se arrastra.
pub fn accepts(file: &Path) -> bool { kind(file).is_some() }

#[cfg(test)]
mod tests {
    use super::*;
    use Target::*;
    fn all(names: &[&str], full: bool) -> Vec<Target> {
        common(&names.iter().map(PathBuf::from).collect::<Vec<_>>(), &Engines { ffmpeg: full.then(|| "f".into()), word: full, excel: full, powerpoint: full, webp: full })
    }
    #[test]
    fn solo_lo_comun() {
        assert!(all(&["a.PNG"], false).contains(&Jpg));
        assert!(!all(&["a.png"], true).contains(&Png));
        assert!(!all(&["a.jpeg"], true).contains(&Jpg));
        assert_eq!(all(&["a.png", "b.docx"], true), vec![Pdf]);
        assert_eq!(all(&["a.png", "b.mp3"], true), vec![]);
        assert_eq!(all(&["a.xyz"], true), vec![]);
        assert_eq!(all(&[], true), vec![]);
        assert_eq!(all(&["a.png", "carpeta"], true), vec![]);
    }
    #[test]
    fn unir() {
        assert_eq!(all(&["a.pdf", "b.jpg"], true)[0], MergePdf);
        assert!(!all(&["a.pdf"], true).contains(&MergePdf));
        let two = all(&["a.pdf", "b.pdf"], true);
        assert!(two.contains(&MergePdf) && !two.contains(&Pdf));
        assert!(!all(&["a.pdf", "b.docx"], true).contains(&MergePdf));
    }
    #[test]
    fn sin_motores_se_ocultan() {
        assert_eq!(all(&["a.mp4"], false), vec![]);
        assert_eq!(all(&["a.docx"], false), vec![]);
        assert!(!all(&["a.pdf"], false).contains(&Docx));
        assert!(!all(&["a.png"], false).contains(&Webp));
        assert!(all(&["a.gif"], true).contains(&Mp4) && !all(&["a.gif"], false).contains(&Mp4));
    }
}
