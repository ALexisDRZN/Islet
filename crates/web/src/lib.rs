//! Navegador flotante de Islet: ventana propia, privada y siempre visible, con WebView2 dentro.
//!
//! ```no_run
//! use islet_web::{Browser, Options, ScreenRect, WebEvent};
//! let web = Browser::start(Options::default(), std::sync::Arc::new(|e: WebEvent| { let _ = e; }))?;
//! web.toggle(ScreenRect::new(865, 8, 1055, 44)); // rectángulo de la isla, en píxeles físicos de pantalla
//! # Ok::<(), windows::core::Error>(())
//! ```
//! La sesión es siempre InPrivate, en una carpeta temporal que se borra al cerrar. No hay red hasta que el usuario abre
//! una página, y WebView2 no se inicia antes de eso. Con [`Options::site`] es lo contrario: la ventana queda atada a un
//! sitio y conserva su sesión en una carpeta propia hasta que [`erase_site`] la borre.
mod address;
mod layout;
mod paint;
mod profile;
mod site;
mod view;
mod window;

pub use address::SearchEngine;
pub use layout::{ScreenRect, DEFAULT_SIZE};
pub use paint::Style;
pub use site::{erase_site, has_site_data, Site};
use std::{path::{Path, PathBuf}, sync::{mpsc, Arc}, thread::JoinHandle, time::{Duration, Instant}};
use window::{Command, Mailbox};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebError {
    /// No está instalado Microsoft Edge WebView2 Runtime.
    RuntimeMissing,
    /// Está, pero no ofrece modo privado.
    RuntimeOutdated,
    /// WebView2 no arrancó; código HRESULT.
    Start(i32),
    DataFolder,
    /// Se cerró solo el proceso de la página.
    Crashed,
}

/// Avisos para la isla. Nunca llevan direcciones ni títulos. La propia ventana ya explica los errores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebEvent {
    Shown,
    /// Oculta, pero la página sigue lista para volver.
    Hidden,
    /// Pasó `destroy_after` oculta: se liberó la memoria. Al mostrarla vuelve a abrir la misma dirección, sin sesión.
    Unloaded,
    /// Cerrada y borrada.
    Closed,
    /// Se pidió mostrarla con "Sin internet" activo: no se abrió.
    Offline,
    Failed(WebError),
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Carpeta de datos de Islet; aquí se crea `web\` para las sesiones temporales.
    pub data_dir: PathBuf,
    pub engine: SearchEngine,
    pub theme: islet_core::Theme,
    pub offline: bool,
    /// Un solo sitio con sesión guardada, en vez del navegador privado.
    pub site: Option<Site>,
    /// Cuánto puede estar oculta antes de liberar toda su memoria.
    pub destroy_after: Duration,
    /// Runtime de WebView2 en otra carpeta. Solo para pruebas.
    #[doc(hidden)]
    pub runtime_folder: Option<PathBuf>,
    /// Destino de las descargas en vez de la carpeta Descargas. Solo para pruebas.
    #[doc(hidden)]
    pub download_folder: Option<PathBuf>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            data_dir: islet_core::config::data_dir(),
            engine: SearchEngine::default(),
            theme: islet_core::Theme::default(),
            offline: false,
            site: None,
            destroy_after: Duration::from_secs(180),
            runtime_folder: None,
            download_folder: None,
        }
    }
}

/// ¿Está el motor de las páginas (Microsoft Edge WebView2 Runtime)?
pub fn installed() -> bool {
    view::runtime_version(None).is_some()
}

/// Las órdenes solo se encolan: se pueden llamar desde cualquier hilo y no bloquean. Al soltarlo se cierra todo.
pub struct Browser {
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}

impl Browser {
    /// `callback` corre en el hilo del navegador: debe encolar y volver enseguida.
    pub fn start(options: Options, callback: Arc<dyn Fn(WebEvent) + Send + Sync>) -> windows::core::Result<Self> {
        let mailbox = Arc::new(Mailbox::default());
        let (tx, rx) = mpsc::channel();
        let m = mailbox.clone();
        let thread = std::thread::Builder::new().name("islet-web".into()).spawn(move || {
            window::run(options, callback, m, move |r| {
                let _ = tx.send(r);
            })
        })?;
        rx.recv().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_UNEXPECTED.into()))?;
        Ok(Self { mailbox, thread: Some(thread) })
    }
    /// La muestra bajo la isla y le da el foco. Si ya tenía página, sigue donde estaba.
    pub fn show(&self, island: ScreenRect) {
        self.mailbox.send(Command::Show { island, input: None });
    }
    /// La muestra y abre `input`: una dirección o una búsqueda.
    pub fn open(&self, island: ScreenRect, input: impl Into<String>) {
        self.mailbox.send(Command::Show { island, input: Some(input.into()) });
    }
    pub fn toggle(&self, island: ScreenRect) {
        self.mailbox.send(Command::Toggle(island));
    }
    /// La oculta sin perder la página.
    pub fn hide(&self) {
        self.mailbox.send(Command::Hide);
    }
    /// La cierra y borra la sesión, igual que el botón. Si hay una descarga, pregunta (y para eso la muestra si estaba
    /// oculta). Soltar `Browser` no pregunta: cancela.
    pub fn close(&self) {
        self.mailbox.send(Command::Close);
    }
    pub fn set_engine(&self, e: SearchEngine) {
        self.mailbox.send(Command::SetEngine(e));
    }
    pub fn set_theme(&self, t: islet_core::Theme) {
        self.mailbox.send(Command::SetTheme(t));
    }
    /// Colores de un tema propio, por encima de `set_theme`. `None`: los de siempre.
    pub fn set_style(&self, s: Option<Style>) {
        self.mailbox.send(Command::SetStyle(s));
    }
    /// true la cierra en el acto, aunque haya descargas, y no deja abrirla hasta volver a false.
    pub fn set_offline(&self, on: bool) {
        self.mailbox.send(Command::SetOffline(on));
    }
    #[doc(hidden)]
    pub fn probe(&self) -> Option<Probe> {
        let (tx, rx) = mpsc::channel();
        self.mailbox.send(Command::Probe(Box::new(move |p| {
            let _ = tx.send(p);
        })));
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }
    #[doc(hidden)]
    pub fn capture(&self, path: &Path) -> bool {
        let (tx, rx) = mpsc::channel();
        self.mailbox.send(Command::Capture(path.into(), Box::new(move |ok| {
            let _ = tx.send(ok);
        })));
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.mailbox.send(Command::Quit);
        let Some(t) = self.thread.take() else { return };
        // Con plazo: cerrar Islet no debe quedarse colgado por el navegador.
        let until = Instant::now() + Duration::from_secs(10);
        while !t.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if t.is_finished() {
            let _ = t.join();
        }
    }
}

/// El equipo al que lleva de verdad una dirección http(s), para mostrarlo antes de abrirla.
pub fn host_of(url: &str) -> Option<String> {
    address::is_web(url).then(|| address::shown(url).host).filter(|h| !h.is_empty())
}

/// Estado interno para las pruebas.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Probe {
    pub hwnd: isize,
    pub visible: bool,
    pub url: String,
    pub loading: bool,
    pub has_page: bool,
    pub suspended: bool,
    pub editing: bool,
    pub session: Option<PathBuf>,
    pub drawing: bool,
    pub can_go_back: bool,
    pub fullscreen: bool,
    pub prompt: bool,
    pub downloads: u32,
    /// Ventana emergente de inicio de sesión a la vista.
    pub popup: bool,
    pub notice: Option<&'static str>,
    pub browser: Option<u32>,
}

/// Dibuja la barra (y su aviso o panel) con datos de ejemplo. `name`: page, loading, insecure, permission, blocked, empty,
/// opening, missing, crashed, folder, long-origin, site, site-opening o site-blocked. Devuelve false si no existe.
pub fn shot(gfx: &islet_gfx::Gfx, name: &str, theme: islet_core::Theme, scale: f32, path: &Path) -> windows::core::Result<bool> {
    let Some(c) = window::sample(theme, name) else { return Ok(false) };
    let h = if c.panel.is_some() { DEFAULT_SIZE.1 } else { layout::bar_height(c.prompt.is_some()) };
    gfx.render_to_png(DEFAULT_SIZE.0 as u32, h as u32, scale, path, |canvas| paint::paint(canvas, &c))?;
    Ok(true)
}
