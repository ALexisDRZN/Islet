//! Convertidor de archivos local: imágenes (WIC), PDF (Windows.Data.Pdf + lopdf), documentos (Office
//! instalado) y audio/video (ffmpeg). Nada se envía fuera y el original nunca se toca.
#![warn(clippy::undocumented_unsafe_blocks)]
mod err;
mod ffmpeg;
mod ico;
mod imgpdf;
mod office;
mod offline;
mod out;
mod pdf;
mod pdftext;
mod queue;
mod render;
mod targets;
mod wic;

// La unión con el resto de Islet se hace en `app`; de momento no se usa nada de `core`.
use islet_core as _;

pub use queue::Converter;
pub use targets::{accepts, engines, targets_for, Engines};

use std::{path::PathBuf, sync::Arc, time::Duration};

/// Formato de destino. El motor se elige según el archivo de origen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Png, Jpg, Webp, Bmp, Tiff, Gif, Ico,
    /// Cada archivo a su propio PDF.
    Pdf,
    /// Todos los archivos, en el orden dado, en un solo PDF.
    MergePdf,
    /// Un PDF por página.
    SplitPdf,
    Txt, Docx,
    Mp4, Mov, Mkv, Webm,
    Mp3, Wav, M4a, Flac,
}
impl Target {
    pub const ALL: [Target; 20] = [
        Target::MergePdf, Target::Pdf, Target::Docx, Target::Txt, Target::Jpg, Target::Png, Target::Webp, Target::Ico, Target::Tiff,
        Target::Bmp, Target::SplitPdf, Target::Mp4, Target::Gif, Target::Mov, Target::Mkv, Target::Webm, Target::Mp3, Target::M4a, Target::Wav, Target::Flac,
    ];
    pub fn extension(self) -> &'static str {
        match self {
            Target::Png => "png", Target::Jpg => "jpg", Target::Webp => "webp", Target::Bmp => "bmp", Target::Tiff => "tif",
            Target::Gif => "gif", Target::Ico => "ico", Target::Pdf | Target::MergePdf | Target::SplitPdf => "pdf",
            Target::Txt => "txt", Target::Docx => "docx", Target::Mp4 => "mp4", Target::Mov => "mov", Target::Mkv => "mkv",
            Target::Webm => "webm", Target::Mp3 => "mp3", Target::Wav => "wav", Target::M4a => "m4a", Target::Flac => "flac",
        }
    }
    /// Texto para el botón.
    pub fn label(self) -> &'static str {
        match self {
            Target::Png => "PNG", Target::Jpg => "JPG", Target::Webp => "WebP", Target::Bmp => "BMP", Target::Tiff => "TIFF",
            Target::Gif => "GIF", Target::Ico => "Icono", Target::Pdf => "PDF", Target::MergePdf => "Unir en un PDF",
            Target::SplitPdf => "Separar páginas", Target::Txt => "Texto", Target::Docx => "Word", Target::Mp4 => "MP4", Target::Mov => "MOV",
            Target::Mkv => "MKV", Target::Webm => "WebM", Target::Mp3 => "MP3", Target::Wav => "WAV", Target::M4a => "M4A", Target::Flac => "FLAC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageSize {
    /// A4 vertical u horizontal según la imagen, centrada y sin recortar.
    #[default]
    A4,
    /// Página del tamaño de la imagen según sus ppp.
    Original,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// 1..=100
    pub quality: u8,
    /// Resolución al pasar PDF a imagen (36..=600).
    pub dpi: u32,
    pub page: PageSize,
    /// Imágenes que no son JPEG dentro de un PDF: `false` = sin pérdida; `true` = JPEG con `quality`, mucho más liviano para fotos.
    pub pdf_photos_as_jpeg: bool,
    /// Recodifica a H.264 al crear MP4 o MOV aunque el original sea HEVC: tarda más, pero se abre en cualquier parte.
    pub force_h264: bool,
    pub gif_fps: u32,
    pub gif_width: u32,
    /// Un GIF más largo sería enorme: se recorta y se avisa en `notes`.
    pub gif_seconds: u32,
    /// Carpeta de salida; `None` = junto al original.
    pub out_dir: Option<PathBuf>,
    /// Límite por documento para Office.
    pub office_timeout: Duration,
}
impl Default for Options {
    fn default() -> Self {
        Self { quality: 90, dpi: 200, page: PageSize::A4, pdf_photos_as_jpeg: false, force_h264: false, gif_fps: 12, gif_width: 480, gif_seconds: 60, out_dir: None, office_timeout: Duration::from_secs(180) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure { pub file: PathBuf, pub message: String }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Archivos creados (o una carpeta, cuando un documento produce varias páginas), en el orden de entrada.
    pub outputs: Vec<PathBuf>,
    pub failures: Vec<Failure>,
    /// Archivos que ya estaban en el formato pedido.
    pub skipped: Vec<PathBuf>,
    /// Avisos para el usuario que no impiden usar el resultado.
    pub notes: Vec<String>,
    pub cancelled: bool,
    pub elapsed: Duration,
}

#[derive(Clone, Debug)]
pub enum ConvertEvent {
    Queued { id: JobId, target: Target, files: usize },
    Started { id: JobId },
    /// `fraction` va de 0 a 1 y nunca retrocede. `done` y `total` cuentan archivos.
    Progress { id: JobId, fraction: f32, done: usize, total: usize },
    /// Siempre es el último evento de un trabajo, también al cancelar o fallar.
    Finished { id: JobId, outcome: Outcome },
}
/// Se llama desde los hilos de trabajo; no debe bloquear ni soltar el `Converter`.
pub type Callback = Arc<dyn Fn(ConvertEvent) + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Ruta a ffmpeg.exe elegida por el usuario; si no sirve, se busca en los lugares conocidos.
    pub ffmpeg: Option<PathBuf>,
}
