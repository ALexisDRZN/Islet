//! Capturas, editor, texto y códigos en pantalla, cuentagotas y grabación.
//!
//! ```no_run
//! use islet_capture::{Capture, CaptureEvent, Options, Then};
//! let options = Options { theme: islet_core::Theme::Ink, own_windows: vec![/* HWND de la isla */], ..Options::default() };
//! let capture = Capture::start(options, std::sync::Arc::new(|e: CaptureEvent| { let _ = e; /* encolar y despertar */ }))?;
//! capture.region(Then::Edit);
//! # Ok::<(), windows::core::Error>(())
//! ```
//! Nada sale de la PC. Los eventos solo llevan una miniatura de lo guardado o copiado; el texto reconocido solo va al portapapeles cuando el usuario lo copia.
mod clip;
mod codes;
mod color;
mod editor;
mod files;
mod image;
#[cfg(test)]
mod live;
mod ocr;
mod os;
mod record;
mod shots;
mod style;
#[cfg(test)]
mod testkit;
mod ui;
mod veil;
mod zone;

pub use clip::{Clipboard, SystemClipboard};
pub use codes::{decode as decode_codes, Code, CodeKind};
pub use color::{ColorFormat, Rgb};
pub use ocr::OcrLanguage;
pub use record::{End, Fps, Progress, Recorded, VideoOptions};
#[doc(hidden)]
pub use shots::{shot, NAMES as SHOTS};
pub use zone::Zone;

use islet_core::Pixels;
use std::{path::PathBuf, sync::{mpsc, Arc}, thread::JoinHandle, time::{Duration, Instant}};
use ui::Mailbox;

#[derive(Clone, Debug)]
pub struct Options {
    pub theme: islet_core::Theme,
    /// Carpeta de datos de Islet: aquí va `colores.json`.
    pub data_dir: PathBuf,
    /// Se crean al guardar por primera vez.
    pub images: PathBuf,
    pub videos: PathBuf,
    /// Ventanas de Islet (valor del HWND) que no deben salir en las capturas. No se ocultan al usuario.
    pub own_windows: Vec<isize>,
    /// Idioma para leer texto, como `es-MX`. `None`: los del usuario.
    pub ocr_language: Option<String>,
    pub color_format: ColorFormat,
    pub video: VideoOptions,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            theme: Default::default(),
            data_dir: islet_core::config::data_dir(),
            images: files::pictures(),
            videos: files::videos(),
            own_windows: Vec::new(),
            ocr_language: None,
            color_format: ColorFormat::Hex,
            video: VideoOptions::default(),
        }
    }
}

/// Qué hacer con lo que se elija.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Edit,
    Copy,
    Save,
    /// Guardar y copiar.
    Keep,
    /// Abre el editor con el texto ya reconocido, para copiarlo todo o seleccionar una parte.
    Text,
    /// Busca códigos QR y de barras; responde con `CaptureEvent::Codes`.
    Code,
    Record,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// En píxeles físicos del escritorio. Si toca varios monitores, se graba el que más ocupe.
    Zone(Zone),
    /// Valor del HWND: sigue a la ventana aunque se mueva o la tapen.
    Window(isize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CaptureEvent {
    /// Se cerró el selector sin elegir.
    Cancelled,
    /// Con una miniatura.
    CopiedImage(Arc<Pixels>),
    CopiedText,
    /// `copied`: también está en el portapapeles.
    Saved { path: PathBuf, thumb: Arc<Pixels>, copied: bool },
    /// El selector no pudo abrirse: no se llegó a elegir nada.
    NoPicker(String),
    /// El usuario quiere traducir este texto leído en el editor. Aquí no se envía a ninguna parte.
    Translate(String),
    /// `copied` es false si otro programa tenía ocupado el portapapeles. `recent`: hasta 12, el más nuevo primero.
    Color { color: Rgb, text: String, copied: bool, recent: Vec<Rgb> },
    /// Vacío si no se encontró ninguno. Ver `Code::is_link` antes de ofrecer abrirlo.
    Codes(Vec<Code>),
    /// Se eligió qué grabar; la grabación empieza de verdad con el primer `Recording`, alrededor de un segundo después.
    Starting,
    Recording(Progress),
    Recorded(Recorded),
    /// Se detuvo antes de que empezara.
    RecordCancelled,
    /// La grabación no empezó, o terminó sin archivo. Mensaje listo para mostrar.
    RecordFailed(String),
    /// Lo demás que salga mal. Una grabación en curso sigue.
    Failed(String),
}

/// Las órdenes solo se encolan: se pueden llamar desde cualquier hilo y no bloquean. Al soltarlo se cierran las ventanas y,
/// si se estaba grabando, el video queda guardado.
pub struct Capture {
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}
impl Capture {
    /// `callback` corre en el hilo de las ventanas: debe encolar y volver enseguida.
    pub fn start(options: Options, callback: Arc<dyn Fn(CaptureEvent) + Send + Sync>) -> windows::core::Result<Self> {
        Self::start_with(options, Arc::new(SystemClipboard), callback)
    }
    /// Con otro portapapeles.
    pub fn start_with(options: Options, clipboard: Arc<dyn Clipboard>, callback: Arc<dyn Fn(CaptureEvent) + Send + Sync>) -> windows::core::Result<Self> {
        Self::launch(options, clipboard, callback, false)
    }
    fn launch(options: Options, clipboard: Arc<dyn Clipboard>, callback: Arc<dyn Fn(CaptureEvent) + Send + Sync>, quiet: bool) -> windows::core::Result<Self> {
        let mailbox = Arc::new(Mailbox::default());
        let (tx, rx) = mpsc::channel();
        let m = mailbox.clone();
        let thread = std::thread::Builder::new().name("islet-captura".into()).spawn(move || {
            ui::run(options, clipboard, callback, m, quiet, move |r| {
                let _ = tx.send(r);
            })
        })?;
        rx.recv().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_UNEXPECTED.into()))?;
        Ok(Self { mailbox, thread: Some(thread) })
    }
    /// Congela la pantalla y deja elegir: clic = ventana, arrastrar = zona, Esc = nada.
    pub fn region(&self, then: Then) {
        self.mailbox.send(move |ui| ui.pick(veil::Purpose::Zone(then)));
    }
    /// El monitor donde está el puntero.
    pub fn screen(&self, then: Then) {
        self.mailbox.send(move |ui| ui.screen(then));
    }
    pub fn pick_color(&self) {
        self.mailbox.send(|ui| ui.pick(veil::Purpose::Color));
    }
    /// Abre el editor con una imagen opaca cualquiera (BGRA), por ejemplo una del historial del portapapeles.
    pub fn edit(&self, image: Arc<Pixels>) {
        self.mailbox.send(move |ui| {
            let (x, y) = os::cursor();
            ui.edit(image, Zone::new(x, y, 1, 1), false);
        });
    }
    pub fn record(&self, target: Target) {
        self.mailbox.send(move |ui| ui.record(target));
    }
    pub fn pause_recording(&self, on: bool) {
        self.mailbox.send(move |ui| ui.pause(on));
    }
    /// El resultado llega como `CaptureEvent::Recorded`.
    pub fn stop_recording(&self) {
        self.mailbox.send(|ui| ui.stop(End::Asked));
    }
    /// La PC se va a suspender: cierra el video y espera hasta `limit` a que quede completo. true si no hay nada a medias.
    pub fn finish_before_sleep(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let (tx, rx) = mpsc::channel();
        self.mailbox.send(move |ui| {
            ui.stop(End::Suspended);
            let _ = tx.send(ui.recording());
        });
        let Ok(done) = rx.recv_timeout(limit) else { return false };
        let done = move || done.as_ref().is_none_or(|d| d.load(std::sync::atomic::Ordering::SeqCst));
        while !done() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }
    /// Cierra el micrófono por lo que queda de la grabación en curso.
    pub fn close_microphone(&self) {
        self.mailbox.send(|ui| ui.hush(VideoOptions { system_sound: true, microphone: false, ..Default::default() }));
    }
    /// Valen desde la próxima captura o grabación. En el acto, el tema y apagar el micrófono o el sonido de la PC.
    pub fn set_options(&self, options: Options) {
        self.mailbox.send(move |ui| {
            ui.hush(options.video);
            *ui.options.borrow_mut() = options;
            ui.restyle();
        });
    }
    /// Idiomas que Windows sabe leer en esta PC. Tarda unas decenas de milisegundos.
    pub fn ocr_languages() -> Vec<OcrLanguage> {
        std::thread::spawn(|| {
            let _com = os::Com::new();
            ocr::languages()
        }).join().unwrap_or_default()
    }
    /// ¿Trae Windows con qué hacer un video? A las ediciones N les falta hasta instalar el paquete multimedia.
    pub fn can_record() -> bool {
        record::has_encoder()
    }
    /// Últimos colores elegidos, leídos del disco.
    pub fn recent_colors(data_dir: &std::path::Path) -> Vec<Rgb> {
        color::History::load(data_dir).colors
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.mailbox.send(|ui| ui.quit());
        let Some(t) = self.thread.take() else { return };
        // Con plazo: cerrar un video tarda décimas, pero un controlador colgado no debe retener a Islet.
        let until = Instant::now() + Duration::from_secs(12);
        while !t.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if t.is_finished() {
            let _ = t.join();
        }
    }
}
