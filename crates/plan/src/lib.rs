//! Notas, Pomodoro, cronómetro, alarmas y calendarios iCal. Los temporizadores y recordatorios sueltos viven en
//! `islet-system`.
//!
//! Todo ocurre en un hilo que duerme hasta el próximo instante que importa. La interfaz recibe estados con instantes
//! (`Instant`) y calcula ella misma el tiempo que muestra.
mod alarms;
mod calendar;
mod core;
mod disk;
mod focus;
mod iana;
mod ics;
mod link;
mod notes;
mod rule;
mod time;
mod worker;

pub use alarms::{Alarm, AlarmSpec};
pub use calendar::{CalendarError, CalendarSource, CalendarView, SourceStatus};
pub use focus::{Cause, Phase, Pomodoro, PomodoroSettings, Status, Stopwatch};
pub use ics::{CalEvent, Warning};
pub use link::{Join, LinkError};
pub use notes::{search, Note};

use crate::core::{Button, Cmd};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::Instant,
};

pub type Callback = Arc<dyn Fn(PlanEvent) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum PlanEvent {
    /// Fijadas primero y luego las editadas hace menos.
    Notes(Arc<Vec<Note>>),
    Pomodoro(Pomodoro),
    PhaseChanged { from: Phase, to: Phase, cause: Cause },
    /// `Some(fin)`: encender No molestar hasta ese instante. `None`: quitarlo.
    Focus(Option<Instant>),
    Stopwatch(Stopwatch),
    Alarms(Vec<Alarm>),
    AlarmRang(Alarm),
    /// Debió sonar en `at` (segundos desde 1970), con la PC apagada o suspendida.
    AlarmMissed { alarm: Alarm, at: u64 },
    Calendar(CalendarView),
    /// Empieza en 10 minutos o menos.
    EventSoon(CalEvent),
    Problem(Problem),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotSaved,
    Damaged,
    Full,
    Repeated,
    NotSealed,
}
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Problem::NotSaved => "No se pudo guardar en el disco. Se seguirá intentando.",
            Problem::Damaged => "Un archivo de Islet estaba dañado. Se rescató lo posible y quedó una copia .bak.",
            Problem::Full => "Ya no caben más.",
            Problem::Repeated => "Ese calendario ya está en la lista.",
            Problem::NotSealed => "Windows no pudo cifrar el enlace, así que no se guardó.",
        })
    }
}

/// Ningún método espera: encolan y vuelven. Al soltarlo se guarda lo pendiente y se detienen los hilos.
///
/// El callback llega desde el hilo del servicio: debe encolar y volver, sin esperar a quien suelta `Plan`.
pub struct Plan {
    shared: Arc<worker::Shared>,
    thread: Option<JoinHandle<()>>,
}
impl Plan {
    /// Publica enseguida el estado completo. `islet_net::set_offline` debe estar decidido antes.
    pub fn start(callback: Callback) -> std::io::Result<Self> {
        Self::start_in(&islet_core::config::data_dir(), callback, calendar::net())
    }
    fn start_in(dir: &Path, callback: Callback, net: calendar::Net) -> std::io::Result<Self> {
        let shared = Arc::new(worker::Shared::new()?);
        let (s, dir) = (shared.clone(), dir.to_owned());
        let thread = thread::Builder::new().name("islet-plan".into()).spawn(move || worker::run(&dir, &s, &callback, net))?;
        Ok(Self { shared, thread: Some(thread) })
    }
    fn send(&self, c: Cmd) {
        self.shared.send(c);
    }

    /// Devuelve el número de la nota. Una en blanco no se guarda en el disco hasta que tenga texto.
    pub fn create_note(&self, text: impl Into<String>) -> u64 {
        let id = notes::new_id();
        self.send(Cmd::CreateNote(id, text.into()));
        id
    }
    /// Se puede llamar a cada tecla: el disco se toca medio segundo después de la última.
    pub fn edit_note(&self, id: u64, text: impl Into<String>) {
        self.send(Cmd::EditNote(id, text.into()));
    }
    pub fn pin_note(&self, id: u64, pinned: bool) {
        self.send(Cmd::PinNote(id, pinned));
    }
    pub fn delete_note(&self, id: u64) {
        self.send(Cmd::DeleteNote(id));
    }
    /// Recupera una de las últimas 20 borradas, mientras Islet siga abierto.
    pub fn undo_delete_note(&self, id: u64) {
        self.send(Cmd::UndoNote(id));
    }

    /// Empieza o continúa.
    pub fn start_pomodoro(&self) {
        self.send(Cmd::Pomodoro(Button::Start));
    }
    pub fn pause_pomodoro(&self) {
        self.send(Cmd::Pomodoro(Button::Pause));
    }
    /// Pasa a la fase siguiente; la sesión saltada no cuenta.
    pub fn skip_pomodoro(&self) {
        self.send(Cmd::Pomodoro(Button::Next));
    }
    /// Vuelve a la primera sesión de trabajo, sin empezar.
    pub fn reset_pomodoro(&self) {
        self.send(Cmd::Pomodoro(Button::Reset));
    }
    pub fn set_pomodoro(&self, s: PomodoroSettings) {
        self.send(Cmd::PomodoroSettings(s));
    }

    pub fn start_stopwatch(&self) {
        self.send(Cmd::Stopwatch(Button::Start));
    }
    pub fn pause_stopwatch(&self) {
        self.send(Cmd::Stopwatch(Button::Pause));
    }
    pub fn lap_stopwatch(&self) {
        self.send(Cmd::Stopwatch(Button::Next));
    }
    pub fn reset_stopwatch(&self) {
        self.send(Cmd::Stopwatch(Button::Reset));
    }

    pub fn add_alarm(&self, spec: AlarmSpec) -> u64 {
        let id = notes::new_id();
        self.send(Cmd::AddAlarm(id, spec));
        id
    }
    pub fn change_alarm(&self, id: u64, spec: AlarmSpec) {
        self.send(Cmd::ChangeAlarm(id, spec));
    }
    pub fn enable_alarm(&self, id: u64, on: bool) {
        self.send(Cmd::EnableAlarm(id, on));
    }
    pub fn delete_alarm(&self, id: u64) {
        self.send(Cmd::DeleteAlarm(id));
    }
    pub fn snooze_alarm(&self, id: u64, minutes: u32) {
        self.send(Cmd::SnoozeAlarm(id, minutes));
    }
    /// Cancela lo pospuesto.
    pub fn dismiss_alarm(&self, id: u64) {
        self.send(Cmd::DismissAlarm(id));
    }

    /// Enlace iCal secreto (https o webcal). Se comprueba aquí; se guarda cifrado y no vuelve a salir por la API.
    pub fn add_calendar_link(&self, link: &str) -> Result<u64, LinkError> {
        let secret = link::Secret::parse(link)?;
        let id = notes::new_id();
        self.send(Cmd::AddLink(id, secret));
        Ok(id)
    }
    /// Archivo .ics local: se lee donde está, sin moverlo.
    pub fn add_calendar_file(&self, path: PathBuf) -> u64 {
        let id = notes::new_id();
        self.send(Cmd::AddFile(id, path.to_string_lossy().into_owned()));
        id
    }
    pub fn remove_calendar(&self, id: u64) {
        self.send(Cmd::RemoveCalendar(id));
    }
    /// Consulta ya todos los calendarios. Llamarlo también al apagar "Sin internet".
    pub fn refresh_calendar(&self) {
        self.send(Cmd::Refresh);
    }
}
impl Drop for Plan {
    fn drop(&mut self) {
        self.send(Cmd::Stop);
        // Si se suelta desde el propio callback, el hilo termina solo al volver.
        if let Some(t) = self.thread.take().filter(|t| t.thread().id() != thread::current().id()) {
            let _ = t.join();
        }
    }
}
