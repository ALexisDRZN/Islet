//! Widgets de escritorio de Islet: tarjetas en ventanas propias, encima del escritorio y debajo de todo lo demás.
//!
//! ```no_run
//! use islet_widgets::{Action, Data, Widgets};
//! let w = Widgets::start(islet_core::Theme::Ink, |a| match a {
//!     Action::PlayPause => { /* encolar en la app */ }
//!     _ => {}
//! });
//! w.set_data(Data { h24: true, ..Data::default() });
//! w.edit(true); // abre la paleta para agregar el primero
//! ```
//!
//! Todas las ventanas viven en un hilo. Sin widgets, ese hilo solo duerme: ni ventanas a la vista, ni tarjeta de video, ni avisos.
#[doc(hidden)]
pub mod demo;

mod calc;
mod clip;
mod desk;
mod editor;
mod glass;
mod grid;
mod input;
mod loopback;
mod model;
mod moon;
mod panel;
mod picture;
mod spectrum;
mod store;
mod theme;
mod time;
mod ui;
mod views;
mod window;

pub use model::{Action, App, Channel, Data, Day, Device, Event, Hour, Kind, Note, Size, Sky, Stopwatch, Todo, Weather};
#[doc(hidden)]
pub use store::Opts;
pub use theme::Palette;

use std::{path::PathBuf, sync::Arc, thread::JoinHandle, time::Duration};
use window::{Mail, Msg};

/// Los widgets en marcha. Al soltarlo se guardan y desaparecen.
pub struct Widgets {
    mail: Arc<Mail>,
    thread: Option<JoinHandle<()>>,
}
impl Widgets {
    /// Coloca los widgets guardados en `widgets.json`. `callback` llega desde el hilo de los widgets y no debe bloquear.
    pub fn start(theme: impl Into<Palette>, callback: impl Fn(Action) + Send + Sync + 'static) -> Self {
        Self::start_at(islet_core::config::data_dir().join("widgets.json"), theme.into(), callback)
    }
    /// Los tipos que hay guardados, sin encender nada: si no hay ninguno, no hace falta `start`.
    pub fn saved() -> Vec<Kind> {
        let list = store::load(&islet_core::config::data_dir().join("widgets.json")).0.widgets;
        Kind::ALL.into_iter().filter(|k| list.iter().any(|w| w.kind == *k)).collect()
    }
    fn start_at(path: PathBuf, theme: Palette, callback: impl Fn(Action) + Send + Sync + 'static) -> Self {
        let mail = Arc::new(Mail::default());
        let (call, inbox): (window::Callback, _) = (Arc::new(callback), mail.clone());
        let thread = std::thread::Builder::new().name("islet-widgets".into()).spawn(move || {
            let again = call.clone();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| window::run(path, theme, call, inbox)));
            if !matches!(r, Ok(Ok(()))) {
                again(Action::Failed("Los widgets se cerraron por un error. Reinicia Islet para recuperarlos.".into()));
            }
        });
        Self { mail, thread: thread.ok() }
    }
    /// Datos nuevos. Solo se redibuja el widget al que le cambió algo, y solo si se ve.
    pub fn set_data(&self, d: Data) {
        self.mail.send(Msg::Data(Box::new(d)));
    }
    pub fn set_theme(&self, t: impl Into<Palette>) {
        self.mail.send(Msg::Theme(Box::new(t.into())));
    }
    /// Los tipos que ofrece la paleta; al empezar, todos. Los ya puestos no se tocan.
    pub fn offer(&self, kinds: Vec<Kind>) {
        self.mail.send(Msg::Offer(kinds));
    }
    /// Pone uno en el primer hueco y deja abierto el modo edición para acomodarlo.
    pub fn add(&self, kind: Kind) {
        self.mail.send(Msg::Add(kind));
    }
    /// Quita todos.
    pub fn clear(&self) {
        self.mail.send(Msg::Clear);
    }
    /// Abre o cierra el modo edición, con la paleta para agregar. También se abre con clic derecho en un widget.
    pub fn edit(&self, on: bool) {
        self.mail.send(Msg::Edit(on));
    }
    /// Esconde todos sin perderlos.
    pub fn set_shown(&self, on: bool) {
        self.mail.send(Msg::Shown(on));
    }
    /// Solo pruebas: dibuja como si nada las tapara, sin subirlas.
    #[doc(hidden)]
    pub fn pretend(&self, on: bool) {
        self.mail.send(Msg::Pretend(on));
    }
    #[doc(hidden)]
    pub fn probe(&self) -> Option<Probe> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.mail.send(Msg::Probe(tx));
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }
}
impl Drop for Widgets {
    fn drop(&mut self) {
        self.mail.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Estado interno, para las pruebas en vivo.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Probe {
    pub cards: Vec<Seen>,
    /// Cuadros dibujados desde el arranque.
    pub drawn: u64,
    pub editing: bool,
    pub raised: bool,
    pub listening: bool,
    /// Con sesión abierta y pantalla encendida.
    pub active: bool,
    pub panel: Option<isize>,
}
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Seen {
    pub kind: Kind,
    pub size: Size,
    pub hwnd: isize,
    /// Izquierda, arriba, derecha, abajo.
    pub rect: [i32; 4],
    pub seen: bool,
    pub glass: bool,
}
