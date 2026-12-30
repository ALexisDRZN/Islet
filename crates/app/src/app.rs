//! Comportamiento: une eventos, puntero y teclado con la isla. No toca Windows; lo que haga falta lo pide en `out`.
use crate::{activity::{self, Live, Notice}, activity_b::Told, clock::Now, field::Move, front::{Ghost, Pass}, hub::{activity::{HubLive, HubNotice}, HubNews, HubOut}, os::Choose, parse, services::News, shell::Shell, state::{Job, Meter, Offer, Sky, State}, ui::{caret_phase, id, Cmd, FieldId, Hit, Id, Kind, Knob, Slide, SortList, Sorting, Stop, Ui, Zone}, views::{media, View}};
use islet_convert::{ConvertEvent, JobId, Target};
use islet_control::MixerEvent;
use islet_core::{config::{Todo, BAR_MAX, EXTRA_WIDTH, FAVORITES_MAX, LIST_MAX}, Action, AgentStatus, Chord, Config, Event, Shortcut};
use islet_live::{fps::FpsEvent, notifications::NotificationEvent};
use islet_weather::WeatherEvent;
use islet_web::WebEvent;
use islet_gfx::{Canvas, Rect};
use std::{path::PathBuf, time::Instant};

#[path = "app_b.rs"]
mod extra;
#[path = "hub/logic.rs"]
pub mod hub_logic;
mod style;
pub use extra::Do;
pub use style::copied_id;
/// Lo que la ventana debe hacer por la app.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Para los servicios.
    Act(Action),
    Focus(bool),
    Drag(Vec<PathBuf>),
    /// Puede que haya que convertir: ir preparándolo.
    Warm,
    Convert(Vec<PathBuf>, Target),
    CancelJob(JobId),
    Choose(Choose),
    OpenFile(PathBuf),
    RevealFile(PathBuf),
    SearchCity(String),
    RefreshWeather,
    /// Abrir el navegador flotante, con algo o como estaba.
    Web(Option<String>),
    /// Solo tras un clic: Windows muestra su pregunta.
    AskAccess,
    AccessSettings,
    OpenNote(u32),
    RemoveNote(u32),
    ClearNotes,
    /// Solo tras un clic: Windows pide permiso de administrador.
    Fps(bool),
    Snip,
    OpenFolder,
    Autostart(bool),
    Copy(String),
    /// Copiar y, solo si se pudo, borrar la selección (`cut_done`).
    Cut(String),
    Paste,
    /// Olvidar textos e imágenes ya dibujados.
    Trim,
    Beep,
    StatsActive(bool),
    /// Cambió la configuración: guardar y recolocar.
    Config,
    /// La isla se va con el puntero.
    Grab,
    /// La soltaron. `calm`: se perdió la captura, así que nada de impulso ni de esconderla.
    LetGo { calm: bool },
    /// Empezó o terminó de grabarse un atajo.
    Learning,
    /// Ocultarse ante el programa que estaba delante.
    HideFront,
    /// Cambiaron los temas propios: guardarlos.
    Themes,
    /// Leer un tema del portapapeles (`pasted_theme`).
    PasteTheme,
    Desk(crate::desk::Order),
    /// Una dirección https en el navegador del usuario. Solo tras un clic con ella a la vista.
    OpenLink(String),
    Extra(crate::services_b::Order),
    Hub(HubOut),
    Menu,
    Quit,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Space,
    Esc,
    Tab,
    Back,
    Delete,
    All,
    Copy,
    Cut,
    Paste,
    Undo,
}
struct Down {
    hit: Hit,
    x: f32,
    y: f32,
}
/// Un lugar y cuándo se llegó a él.
type Spot = (f64, f32, f32);
fn near(s: &Spot, x: f32, y: f32) -> bool {
    (x - s.1).hypot(y - s.2) <= STILL
}

/// Se abre cuando el puntero se queda quieto (dentro de esto) lo que diga `Config::open_delay`; cruzar la isla no cuenta.
const STILL: f32 = 8.0;
const LINGER: f64 = 0.38;
/// Con archivos esperando que se elija su formato, da tiempo de volver.
const LINGER_CHOICE: f64 = 8.0;
/// Conversiones terminadas que se recuerdan.
const JOBS: usize = 20;
/// Recién abierta bajo el puntero, un clic en el mismo sitio iba para la compacta, no para lo que quedó debajo.
const GRACE: f64 = 0.6;
/// Al reabrir enseguida se vuelve a donde se estaba.
const REMEMBER: f64 = 25.0;
/// Clic en la bandeja: al bajar el botón la isla pierde el foco y se cierra; al soltarlo no debe reabrirse.
const TRAY: f64 = 0.6;
/// Espera del segundo clic de «¿Vaciar?», y lo mínimo entre los dos para que un doble clic no cuente.
const ASK: f64 = 3.0;
const ASK_MIN: f64 = 0.35;
/// Lo que hay que mover el puntero apretado para que sea arrastrar y no un clic; desde la isla abierta, más.
const PULL: f32 = 6.0;
const PULL_OPEN: f32 = 14.0;
/// Opacidad mientras cede el paso.
const FAINT: f32 = 0.12;
/// Lo que tarda en aparecer el nombre de un icono.
const TIP: f64 = 0.45;
/// Tras esta pausa en la rueda se olvida la fracción acumulada.
const WHEEL_PAUSE: f64 = 0.6;
/// Un aviso que venció hace más que esto no lo vio nadie: la PC estaba dormida.
const ASLEEP: f64 = 5.0;

pub struct App {
    pub s: State,
    pub shell: Shell,
    pub ui: Ui,
    pub out: Vec<Out>,
    pub dirty: bool,
    notice: Option<(Notice, f64)>,
    /// Aviso que llegó con la isla abierta en otra vista: se da al cerrarla.
    waiting: Option<Notice>,
    live: (Live, Option<Live>),
    pointer: Option<(f32, f32)>,
    /// Dónde está quieto el puntero dentro de la isla.
    rest: Option<Spot>,
    outside_since: Option<f64>,
    /// En false no se abre sola hasta que el puntero salga: tras cerrar con Esc, usar la rueda o atender un aviso.
    armed: bool,
    /// Dónde estaba el puntero cuando la isla se abrió debajo de él.
    grace: Option<Spot>,
    /// Abierta con el teclado o la bandeja: no se cierra porque el puntero no esté.
    pinned: bool,
    closed_at: f64,
    blurred_at: f64,
    /// Rueda sin aplicar todavía, en puntos de volumen, y cuándo se movió.
    wheel: (f32, f64),
    /// De dónde se agarró la barra de una lista.
    grab: f32,
    down: Option<Down>,
    /// Apretado donde no hay nada que activar (la barra de la abierta, o recién abierta): puede ser un arrastre.
    loose: Option<(f32, f32)>,
    /// La isla va en la mano.
    grabbed: bool,
    /// Ancho de más que tenía al empezar a jalarle un lado.
    stretch: Option<f32>,
    /// Cede el paso al puntero que la cruza volando.
    ghost: Option<Ghost>,
    /// Se reordenó una fila y todavía no se dibuja.
    stale: bool,
    /// Vista que había antes de que llegara un archivo arrastrado.
    before: Option<View>,
    known: Known,
    t: f64,
}
/// Lo primero que informa cada servicio es el punto de partida, no una novedad.
#[derive(Default)]
struct Known {
    battery: bool,
    clips: bool,
    agents: bool,
    audio: bool,
}

impl App {
    pub fn new(config: Config, reduce_motion: bool) -> Self {
        Self {
            s: State { base: islet_core::State { config, ..Default::default() }, ..Default::default() },
            shell: Shell::default(),
            ui: if reduce_motion { Ui::still() } else { Ui::default() },
            out: vec![Out::StatsActive(false)],
            dirty: true,
            notice: None,
            waiting: None,
            live: (Live::Clock, None),
            pointer: None,
            rest: None,
            outside_since: None,
            armed: true,
            grace: None,
            pinned: false,
            closed_at: -1000.0,
            blurred_at: -1000.0,
            wheel: (0.0, 0.0),
            grab: 0.0,
            down: None,
            loose: None,
            grabbed: false,
            stretch: None,
            ghost: None,
            stale: false,
            before: None,
            known: Known::default(),
            t: 0.0,
        }
    }
    #[cfg(test)]
    fn is_open(&self) -> bool {
        self.shell.open
    }
    /// Pone en hora a la app antes de darle la entrada: tras dormir, su último instante conocido es viejo.
    pub fn wake(&mut self, t: f64) {
        self.t = t;
    }
    pub fn say(&mut self, n: Notice) {
        self.dirty = true;
        self.react(&n);
        if !self.shell.open {
            // Al despertar llegan juntos el video que se cerró al suspender y la fase o la alarma que venció: uno tras otro.
            if let (Some((Notice::Extra(old @ Told::Saved(_)), _)), Notice::Hub(HubNotice::Phase(..) | HubNotice::Missed { .. })) = (&self.notice, &n) {
                self.waiting = Some(Notice::Extra(old.clone()));
            }
            self.notice = Some((n.clone(), self.t + n.seconds()));
            return;
        }
        if self.toast(&n) {
            return;
        }
        // Abierta no hay dónde avisar: si la vista actual no lo muestra ya, espera a que se cierre.
        match n {
            Notice::Agent(_) if self.shell.view != View::Agents => {
                self.ui.news = true;
                self.waiting = Some(n);
            }
            Notice::LowBattery if self.shell.view != View::Home => self.waiting = Some(n),
            Notice::Converted(_) if self.shell.view != View::Convert => self.waiting = Some(n),
            Notice::Widgets(_) if self.shell.view != View::Widgets => self.waiting = Some(n),
            Notice::NoBrowser | Notice::Unsaved | Notice::Extra(_) => self.waiting = Some(n),
            _ => {}
        }
    }

    // --- Servicios ---

    pub fn news(&mut self, n: News) {
        let at = self.shell.open.then_some(self.shell.view);
        let shows = |v: View| at == Some(v);
        // Los niveles que se mueven con el sonido no salen en ningún widget.
        self.s.desk.stale |= !matches!(n, News::Hub(HubNews::Mixer(MixerEvent::Peaks(_))));
        self.dirty |= match &n {
            // Su propia función decide.
            News::Core(_) => false,
            News::Desk(_) => false,
            News::Fps(FpsEvent::Sample(_)) => shows(View::Stats) || self.s.fps.game().is_some(),
            News::Gpu(_) => shows(View::Stats) || self.s.fps.game().is_some(),
            _ => true,
        };
        match n {
            News::Core(e) => self.event(e),
            News::Convert(e) => self.converted(e),
            News::Weather(e) => match e {
                WeatherEvent::Updated(f) => {
                    // Una respuesta de la ciudad anterior ya no interesa.
                    if self.s.config.place.as_ref() == Some(&f.place) {
                        (self.s.sky.forecast, self.s.sky.error) = (Some(f), None);
                    }
                }
                WeatherEvent::Failed(e) => self.s.sky.error = Some(e),
                WeatherEvent::Search { id, result } => {
                    if self.s.sky.waiting == Some(id) {
                        (self.s.sky.waiting, self.s.sky.found) = (None, Some(result));
                    }
                }
            },
            News::Web(e) => match e {
                WebEvent::Shown | WebEvent::Hidden | WebEvent::Unloaded => self.s.page_open = true,
                WebEvent::Closed | WebEvent::Offline => self.s.page_open = false,
                WebEvent::Failed(_) => {
                    self.s.page_open = false;
                    self.say(Notice::NoBrowser);
                }
            },
            News::Notes(e) => self.noted(e),
            News::Fps(e) => {
                let f = &mut self.s.fps;
                // Lo que llegue tras apagarlo ya no cuenta.
                if !f.meter.on() {
                    return;
                }
                match e {
                    FpsEvent::Running => f.meter = Meter::Running,
                    FpsEvent::Sample(v) => {
                        self.dirty |= f.game().is_some() != v.as_ref().is_some_and(|v| v.game);
                        f.sample = v;
                    }
                    FpsEvent::Declined => (f.meter, f.sample) = (Meter::Declined, None),
                    FpsEvent::Failed(n) => (f.meter, f.sample) = (Meter::Failed(n), None),
                }
            }
            News::Gpu(g) => self.s.gpu = g,
            News::Icons(v) => self.s.icons.extend(v),
            News::Extra(n) => self.news_b(n),
            News::Hub(n) => self.hub_news(n),
            News::Desk(a) => self.widget(a),
        }
    }
    fn noted(&mut self, e: NotificationEvent) {
        if !self.s.config.notifications {
            return;
        }
        let n = &mut self.s.notes;
        match e {
            NotificationEvent::Access(a) => n.access = Some(a),
            NotificationEvent::List(l) => {
                if l.len() < n.list.len() {
                    // Lo descartado no debe quedar en las cachés de dibujo.
                    self.out.push(Out::Trim);
                }
                n.fresh &= !l.is_empty();
                n.list = l;
            }
            NotificationEvent::Arrived(a) => {
                if !(self.shell.open && self.shell.view == View::Notifications) {
                    n.fresh = true;
                    self.say(Notice::Toast(a));
                }
            }
            NotificationEvent::Quiet(q) => n.quiet = q,
        }
    }
    fn forget_notes(&mut self) {
        self.s.notes = Default::default();
        self.notice.take_if(|n| matches!(n.0, Notice::Toast(_)));
        self.out.push(Out::Trim);
        self.dirty = true;
    }

    pub fn event(&mut self, e: Event) {
        self.dirty |= !matches!(e, Event::Stats(_)) || (self.shell.open && self.shell.view == View::Stats);
        match e {
            Event::Media(m) => {
                if m.as_ref().map(|m| &m.title) != self.s.media.as_ref().map(|m| &m.title) {
                    self.ui.seek = None;
                }
                self.s.media = m;
                self.follow_song(false);
            }
            Event::Audio(a) => {
                let old = std::mem::replace(&mut self.s.audio, a);
                let new = &self.s.audio;
                let moved = (old.volume - new.volume).abs() > 0.004 || old.muted != new.muted;
                if self.known.audio && moved && self.down.is_none() && self.s.config.modules.levels {
                    self.say(Notice::Volume);
                }
                self.known.audio = true;
            }
            Event::Stats(s) => {
                self.s.stats = s.clone();
                self.s.stats_history.push(s);
                self.ui.stats_at.push(self.t);
                // Un minuto, y una muestra más para que la línea llegue hasta el borde.
                let old = self.ui.stats_at.iter().filter(|t| self.t - **t >= 60.0).count().saturating_sub(1);
                let n = old.max(self.ui.stats_at.len().saturating_sub(90));
                let len = self.s.stats_history.len();
                self.s.stats_history.drain(..n.min(len));
                self.ui.stats_at.drain(..n);
            }
            Event::Battery(b) => {
                let n = activity::battery_notice(self.s.battery, b).filter(|_| self.known.battery);
                (self.s.battery, self.known.battery) = (b, true);
                n.into_iter().for_each(|n| self.say(n));
            }
            Event::Clipboard(c) => {
                let n = activity::copied_notice(&self.s.clips, &c).filter(|_| (self.known.clips || !c.is_empty()) && !self.told_copy());
                if c.len() < self.s.clips.len() {
                    // Lo borrado no debe quedar en las cachés de dibujo.
                    self.out.push(Out::Trim);
                }
                (self.s.clips, self.known.clips) = (c, true);
                n.into_iter().for_each(|n| self.say(n));
            }
            Event::Shelf(s) => self.s.shelf = s,
            Event::Reminders(r) => self.s.reminders = r,
            Event::ReminderFired(_) => self.out.push(Out::Beep),
            Event::Agents(a) => {
                let n = activity::agent_notice(&self.s.agents, &a).filter(|_| self.known.agents);
                (self.s.agents, self.known.agents) = (a, true);
                n.into_iter().for_each(|n| self.say(n));
            }
        }
    }

    // --- Convertidor ---

    fn converted(&mut self, e: ConvertEvent) {
        let at = |id: JobId, jobs: &[Job]| jobs.iter().position(|j| j.id == id);
        let jobs = &mut self.s.convert.jobs;
        match e {
            ConvertEvent::Queued { .. } | ConvertEvent::Started { .. } => {}
            ConvertEvent::Progress { id, fraction, done, .. } => {
                if let Some(i) = at(id, jobs) {
                    (jobs[i].fraction, jobs[i].done) = (fraction, done);
                }
            }
            ConvertEvent::Finished { id, outcome } => {
                let Some(i) = at(id, jobs) else { return };
                // Cancelar algo que no alcanzó a crear nada no deja nada que contar.
                if outcome.cancelled && outcome.outputs.is_empty() && outcome.failures.is_empty() {
                    jobs.remove(i);
                    return;
                }
                jobs[i].fraction = 1.0;
                jobs[i].outcome = Some(outcome);
                self.say(Notice::Converted(id));
            }
        }
    }
    /// La ventana ya encoló el trabajo. None: el convertidor no pudo arrancar.
    pub fn job_started(&mut self, id: Option<JobId>, files: Vec<PathBuf>, target: Target) {
        self.dirty = true;
        let Some(id) = id else {
            self.s.convert.choice = Some(Offer { files, targets: Some(Vec::new()) });
            return;
        };
        let jobs = &mut self.s.convert.jobs;
        jobs.insert(0, Job { id, files, target, fraction: 0.0, done: 0, outcome: None });
        let mut n = 0;
        jobs.retain(|j| {
            n += 1;
            n <= JOBS || j.outcome.is_none()
        });
        self.ui.scrolls.remove(&id_of_jobs());
    }
    /// Archivos de los que falta saber a qué se pueden convertir.
    pub fn unknown(&self) -> Option<&[PathBuf]> {
        let c = &self.s.convert;
        [&c.drag, &c.choice].into_iter().flatten().find(|o| o.targets.is_none()).map(|o| o.files.as_slice())
    }
    pub fn known_targets(&mut self, files: &[PathBuf], t: Vec<Target>) {
        let c = &mut self.s.convert;
        for o in [&mut c.drag, &mut c.choice].into_iter().flatten().filter(|o| o.files == files) {
            o.targets = Some(t.clone());
        }
        self.dirty = true;
    }
    /// Ofrece los formatos para `files` en la vista Convertir.
    pub fn offer(&mut self, o: Offer) {
        if o.files.is_empty() {
            return;
        }
        self.s.convert.choice = Some(o);
        self.out.push(Out::Warm);
        self.open(View::Convert, false);
        if self.pointer.is_none() {
            self.outside_since = Some(self.t);
        }
    }

    // --- Abrir y cerrar ---

    pub fn open(&mut self, v: View, pinned: bool) {
        self.pinned |= pinned;
        self.dirty = true;
        self.ghost = None;
        self.untuck();
        self.forget_keys();
        self.hub_opening(v);
        self.leave_editor(v, self.ui.section);
        if self.shell.open {
            self.shell.go(v);
        } else {
            self.shell.view = v;
            self.shell.set_open(true);
            self.notice = None;
            self.outside_since = None;
        }
        if v == View::Notifications {
            self.s.notes.fresh = false;
        }
        if v == View::Weather && self.s.config.place.is_some() && !self.s.config.offline {
            self.out.push(Out::RefreshWeather);
        }
        if v == View::Convert {
            self.waiting.take_if(|n| matches!(n, Notice::Converted(_)));
        }
        if v == View::Agents {
            self.ui.news = false;
            self.waiting.take_if(|n| matches!(n, Notice::Agent(_)));
        }
        (self.ui.tip_on, self.ui.asking) = (false, None);
        self.opened(v);
        self.watch_stats();
    }
    pub fn close(&mut self) {
        if !self.shell.open {
            return;
        }
        self.hub_closing();
        self.shell.set_open(false);
        self.closed_at = self.t;
        (self.ui.dropping, self.ui.zone) = (false, None);
        self.s.sky.editing = false;
        (self.pinned, self.armed, self.rest, self.grace) = (false, self.pointer.is_none(), None, None);
        (self.ui.tip_on, self.ui.asking) = (false, None);
        self.drop_hold();
        self.forget_keys();
        (self.ui.key_focus, self.ui.focus) = (None, None);
        if let Some(f) = self.ui.fields.get_mut(&FieldId::Search) {
            f.clear();
        }
        self.out.push(Out::Focus(false));
        self.watch_stats();
        self.dirty = true;
        let current = |n: &Notice| match n {
            Notice::Agent(id) => self.s.agents.iter().any(|a| a.id == *id && a.status != AgentStatus::Working),
            Notice::Converted(id) => self.s.convert.job(*id).is_some(),
            _ => true,
        };
        if let Some(n) = self.waiting.take().filter(current) {
            self.ui.news = false;
            self.say(n);
        }
    }
    fn watch_stats(&mut self) {
        self.out.push(Out::StatsActive(self.watches_stats()));
    }
    /// ¿Alguien mira las gráficas, en la isla o en el escritorio?
    pub fn watches_stats(&self) -> bool {
        (self.shell.open && self.shell.view == View::Stats) || self.s.desk.shows(islet_widgets::Kind::System)
    }
    /// Suelta lo que el puntero tuviera agarrado.
    fn drop_hold(&mut self) {
        if self.down.take().is_some() && !self.s.extra.voice.key {
            self.listen(false, false);
        }
        (self.loose, self.stretch) = (None, None);
        (self.ui.pressed, self.ui.seek, self.ui.knob, self.ui.sorting) = (None, None, None, None);
    }
    fn untuck(&mut self) {
        if std::mem::replace(&mut self.s.config.tucked, false) {
            self.out.push(Out::Config);
        }
    }
    /// Esconderla en su tira, o sacarla.
    pub fn tuck(&mut self, on: bool) {
        self.dirty = true;
        if on {
            self.close();
        }
        if self.s.config.tucked != on {
            self.s.config.tucked = on;
            self.out.push(Out::Config);
        }
        // Lo que asoma bajo el puntero no debe abrirse solo.
        self.armed = false;
    }
    /// Atajo global.
    pub fn shortcut(&mut self, k: Shortcut) {
        match k {
            Shortcut::Open if self.hush() => {}
            Shortcut::Open => self.toggle(),
            Shortcut::Tuck => self.tuck(!self.s.config.tucked),
            Shortcut::Screen => self.act_b(Do::Screen),
            Shortcut::Voice => self.listen(true, true),
            k => {
                if let Some(a) = shortcut_action(k) {
                    self.act(a);
                }
            }
        }
    }
    /// Combinación pulsada mientras se graba un atajo. `types`: el carácter que escribe con AltGr.
    pub fn learn(&mut self, c: Chord, types: Option<char>) {
        const ESC: u8 = 0x1B;
        const BACK: u8 = 0x08;
        const DELETE: u8 = 0x2E;
        let Some(k) = self.ui.learning else { return };
        let bare = !(c.ctrl || c.alt || c.shift);
        self.dirty = true;
        let c = match c.key {
            ESC if bare => return self.forget_keys(),
            BACK | DELETE if bare => None,
            _ => Some(c),
        };
        let refusal = c.and_then(|c| match (c.check(), types, self.s.config.shortcuts.owner(c, k)) {
            (Err(e), ..) => Some(e.message().to_owned()),
            (_, Some(t), _) => Some(format!("Con AltGr escribe «{t}» en tu teclado")),
            (.., Some(o)) => Some(format!("Ya es de «{}»", shortcut_name(o))),
            _ => None,
        });
        if let Some(text) = refusal {
            self.ui.refused = Some((k, text));
            return;
        }
        let mut new = self.s.config.clone();
        new.shortcuts.set(k, c);
        self.forget_keys();
        self.configure(new);
    }
    /// Deja de esperar una combinación.
    fn forget_keys(&mut self) {
        self.ui.refused = None;
        if self.ui.learning.take().is_some() {
            self.out.push(Out::Learning);
        }
    }
    /// Clic en el icono de la bandeja.
    pub fn tray(&mut self) {
        if self.shell.open || self.closed_at < self.blurred_at || self.t - self.blurred_at > TRAY {
            self.toggle();
        }
    }
    /// Atajo global o segunda instancia.
    pub fn toggle(&mut self) {
        if self.shell.open {
            self.greeted();
            self.close();
        } else {
            self.show();
        }
    }
    pub fn show(&mut self) {
        let v = self.natural_view();
        self.open(v, true);
        self.out.push(Out::Focus(true));
    }
    /// La vista que toca al abrir sin decir cuál.
    fn natural_view(&self) -> View {
        if !self.s.config.welcomed {
            return View::Welcome;
        }
        if self.s.convert.choice.is_some() {
            return View::Convert;
        }
        if let Some(v) = self.ready_view() {
            return v;
        }
        if self.t - self.closed_at < REMEMBER && !matches!(self.shell.view, View::Drop | View::Welcome | View::Command) {
            return self.shell.view;
        }
        match &self.live.0 {
            Live::Clock => View::Home,
            l => activity::pill(l, &self.s, &Now { unix: 0.0, local: Default::default(), inst: Instant::now(), t: 0.0 }, &self.palette()).view,
        }
    }
    /// La bienvenida se da por leída en cuanto se cierra a propósito o se va a otra parte.
    fn greeted(&mut self) {
        if !std::mem::replace(&mut self.s.config.welcomed, true) {
            self.out.push(Out::Config);
        }
    }
    /// Un aviso con botones no se abre solo al pasar el puntero: se irían de debajo del dedo.
    fn has_buttons(&self) -> bool {
        match &self.live.0 {
            Live::Notice(Notice::Extra(t)) => t.has_buttons(),
            Live::Notice(Notice::Hub(n)) => n.has_buttons(),
            l => matches!(l, Live::Due(_) | Live::Recording | Live::Notice(Notice::Agent(_) | Notice::Converted(_) | Notice::Toast(_)) | Live::Hub(HubLive::Alarm(_))),
        }
    }
    /// La ventana perdió el foco porque el usuario se fue a otra.
    pub fn blur(&mut self) {
        if self.shell.open {
            self.blurred_at = self.t;
        }
        (self.ui.focus, self.ui.key_focus) = (None, None);
        self.forget_keys();
        self.pinned = false;
        self.dirty = true;
    }

    // --- Puntero ---

    fn rehover(&mut self) {
        let h = self.pointer.filter(|_| self.down.is_none()).and_then(|(x, y)| self.ui.at(x, y)).map(|h| h.id);
        if self.down.is_none() && h != self.ui.hover {
            // De un icono a su vecino, el nombre cambia sin volver a esperar.
            self.ui.tip_on &= h.is_some();
            self.ui.hover_at = self.t;
            self.ui.hover = h;
            self.dirty = true;
        }
    }
    /// ¿Entrar ahora en la isla sería la primera noticia del puntero, y puede hacerse a un lado?
    pub fn may_yield(&self) -> bool {
        !self.shell.open && self.pointer.is_none() && self.ghost.is_none() && !self.grabbed && self.down.is_none() && !self.s.config.tucked && !self.has_buttons()
    }
    /// El puntero venía volando: casi transparente y sin clics hasta que salga o se detenga.
    pub fn give_way(&mut self, x: f32, y: f32) {
        if self.shell.contains(x, y) {
            (self.ghost, self.dirty) = (Some(Ghost::new(self.t, x, y)), true);
        }
    }
    pub fn yielding(&self) -> bool {
        self.ghost.is_some()
    }
    /// Por dónde va el puntero mientras se le cede el paso.
    pub fn passing(&mut self, p: Option<(f32, f32)>) {
        let p = p.filter(|(x, y)| self.shell.contains(*x, *y));
        let pass = match &mut self.ghost {
            Some(g) => g.step(self.t, p),
            None => return,
        };
        if pass == Pass::Going {
            return;
        }
        (self.ghost, self.dirty) = (None, true);
        self.pointer(p);
        if let (Pass::Stayed(since), Some((x, y))) = (pass, p) {
            // El rato que ya lleva quieto cuenta para abrirse.
            self.rest = Some((since, x, y));
        }
    }
    pub fn pointer(&mut self, p: Option<(f32, f32)>) {
        if self.grabbed {
            return;
        }
        let p = p.filter(|(x, y)| self.down.is_some() || self.loose.is_some() || self.shell.contains(*x, *y));
        match p {
            Some((x, y)) => {
                if self.pointer.is_none() {
                    self.outside_since = None;
                }
                if self.pointer.is_none() || !self.rest.is_some_and(|r| near(&r, x, y)) {
                    self.rest = Some((self.t, x, y));
                }
                self.grace.take_if(|g| !near(g, x, y));
            }
            None => {
                (self.rest, self.grace, self.armed) = (None, None, true);
                self.outside_since.get_or_insert(self.t);
            }
        }
        self.pointer = p;
        if let (Some((x, y)), Some(d)) = (p, &self.down) {
            let (dx, dy) = (x - d.x, y - d.y);
            let far = dx.hypot(dy) > PULL;
            match d.hit.kind.clone() {
                // De la tira se jala hacia abajo.
                Kind::Pill(_) if self.s.config.tucked => {
                    if dy > PULL_OPEN {
                        self.drop_hold();
                        self.tuck(false);
                    }
                }
                Kind::Pill(_) if far && !self.s.config.locked => return self.grab(),
                Kind::Edge(side, _) if self.stretch.is_some() || dx.abs() > PULL / 2.0 => {
                    let from = *self.stretch.get_or_insert(self.s.config.extra_width);
                    // Va centrada: crece lo mismo por los dos lados.
                    self.s.config.extra_width = (from + 2.0 * side * dx).round().clamp(*EXTRA_WIDTH.start(), *EXTRA_WIDTH.end());
                    self.dirty = true;
                }
                Kind::Sort { list, .. } if (far || self.ui.sorting.is_some()) && !self.s.extra.voice.held => {
                    let s = Sorting { list, id: d.hit.id, x, grip: d.x - d.hit.rect.x };
                    self.sort(s, d.hit.rect.w);
                }
                Kind::Slider(k, track) => self.slide(k, (x - track.x) / track.w.max(1.0)),
                Kind::Area(r) => self.picked(|p| p.drag_area(r, x, y)),
                Kind::Scroll(id, track, h, max) => self.drag_scroll(id, track, h, max, y),
                Kind::Field(FieldId::Note, _) => {
                    self.ui.hub.editor.click(x, y, true, false);
                    self.dirty = true;
                }
                Kind::Field(f, _) => {
                    self.ui.point = Some((f, x, true));
                    self.dirty = true;
                }
                Kind::Drag(path, _) if far => {
                    (self.down, self.ui.pressed) = (None, None);
                    self.dirty = true;
                    self.out.push(Out::Drag(path));
                }
                _ => {}
            }
        }
        if let (Some((x, y)), Some(l)) = (p, self.loose) {
            if !self.s.config.locked && (x - l.0).hypot(y - l.1) > PULL_OPEN {
                self.close();
                return self.grab();
            }
        }
        self.rehover();
    }
    fn grab(&mut self) {
        self.drop_hold();
        (self.grabbed, self.armed, self.ui.hover, self.dirty) = (true, false, None, true);
        self.out.push(Out::Grab);
    }
    /// Cambia de lugar lo que se arrastra en cuanto su centro pasa el de un vecino.
    fn sort(&mut self, s: Sorting, w: f32) {
        (self.ui.sorting, self.dirty) = (Some(s), true);
        // Con el orden recién cambiado, las zonas son las de antes hasta que se vuelva a dibujar.
        if self.stale {
            return;
        }
        let row: Vec<(Id, usize, f32)> = self.ui.hits.iter().filter_map(|h| if let Kind::Sort { list, at, .. } = h.kind { (list == s.list).then_some((h.id, at, h.rect.center().0)) } else { None }).collect();
        let Some(from) = row.iter().find(|r| r.0 == s.id).map(|r| r.1) else { return };
        let middle = s.x - s.grip + w / 2.0;
        let mut others: Vec<_> = row.iter().filter(|r| r.0 != s.id).collect();
        others.sort_by_key(|r| r.1);
        let before = others.iter().rev().find(|r| r.2 < middle).map(|r| r.1 + 1);
        let Some(to) = before.or(others.first().map(|r| r.1)) else { return };
        self.stale = true;
        let c = &mut self.s.config;
        match s.list {
            SortList::Bar => shift(&mut c.bar, from, to),
            SortList::Home => shift(&mut c.home_buttons, from, to),
            SortList::Favorites => shift(&mut c.favorites, from, to),
        }
    }
    /// ¿La isla se acaba de abrir justo debajo de este punto y el puntero no se ha movido?
    fn just_opened(&self, x: f32, y: f32) -> bool {
        self.shell.open && self.grace.is_some_and(|g| self.t - g.0 < GRACE && near(&g, x, y))
    }
    pub fn press(&mut self, x: f32, y: f32, double: bool) {
        (self.ui.tip_on, self.ui.hover_at) = (false, f64::INFINITY);
        if self.just_opened(x, y) {
            self.loose = Some((x, y));
            return;
        }
        let Some(hit) = self.ui.at(x, y).cloned() else {
            // Clic en una zona vacía de la isla: suelta el campo.
            self.unfocus();
            self.loose = self.shell.on_handle(x, y).then_some((x, y));
            return;
        };
        // El segundo clic de un doble clic tampoco quita lo que subió al hueco de lo que quitó el primero.
        if double && matches!(&hit.kind, Kind::Button(c) if c.removes()) {
            return;
        }
        self.dirty = true;
        self.ui.key_focus = None;
        self.ui.pressed = Some(hit.id);
        match &hit.kind {
            Kind::Slider(k, track) => self.slide(*k, (x - track.x) / track.w.max(1.0)),
            Kind::Area(r) => self.picked(|p| p.drag_area(*r, x, y)),
            Kind::Scroll(id, track, h, max) => {
                let at = self.ui.scrolls.get(id).map_or(0.0, |s| s.value);
                let top = track.y + (track.h - h) * (at / max.max(1.0)).clamp(0.0, 1.0);
                // Fuera de la barra, el carril la trae hasta el puntero.
                self.grab = if (top..=top + h).contains(&y) { y - top } else { h / 2.0 };
                self.drag_scroll(*id, *track, *h, *max, y);
            }
            Kind::Field(FieldId::Note, _) => {
                self.focus(FieldId::Note);
                self.ui.hub.editor.click(x, y, false, double);
            }
            Kind::Field(f, _) => {
                self.focus(*f);
                if double {
                    self.ui.field(*f).select_all();
                } else {
                    self.ui.point = Some((*f, x, false));
                }
            }
            _ => {
                if self.ui.focus.is_some() && !matches!(hit.kind, Kind::Button(Cmd::Submit(_) | Cmd::ClearField(_))) {
                    self.unfocus();
                }
            }
        }
        if self.s.config.tools.voice && Self::is_mic(&hit.kind) {
            self.listen(true, false);
        }
        // El segundo clic de un doble clic solo cuenta en los campos.
        self.down = Some(Down { hit, x, y });
    }
    pub fn release(&mut self, x: f32, y: f32) {
        self.ui.pressed = None;
        self.dirty = true;
        if self.let_go(false) {
            return;
        }
        self.loose = None;
        let Some(d) = self.down.take() else { return };
        let (stretched, sorted) = (self.stretch.take().is_some(), self.ui.sorting.take().is_some());
        match d.hit.kind {
            _ if self.s.extra.voice.held && !self.s.extra.voice.key => self.listen(false, false),
            Kind::Slider(Slide::Seek, _) => self.finish_seek(),
            Kind::Slider(Slide::Knob(k), _) => {
                if let Some((_, f)) = self.ui.knob.take() {
                    self.turn(k, f);
                }
            }
            _ if stretched || sorted => {
                // Quien acaba de ajustarla no quería abrirla.
                self.armed &= !stretched;
                self.out.push(Out::Config);
            }
            Kind::Button(cmd) | Kind::Drag(_, cmd) | Kind::Pill(cmd) | Kind::Edge(_, cmd) | Kind::Sort { cmd, .. } if self.ui.at(x, y).is_some_and(|h| h.id == d.hit.id) => {
                let was = self.shell.open;
                if !was && self.ui.buddy.seen.is_some_and(|r| r.contains(x, y)) {
                    self.ui.buddy.poke(self.t);
                }
                self.run(cmd);
                if self.shell.open && !was {
                    // El segundo clic de un doble clic tampoco debe caer en lo que aparece debajo.
                    self.grace = Some((self.t, x, y));
                }
            }
            _ => {}
        }
        self.pointer(Some((x, y)));
    }
    /// Se perdió la captura a medio clic.
    pub fn cancel(&mut self) {
        self.let_go(true);
        if self.stretch.is_some() || self.ui.sorting.is_some() {
            // Lo ya cambiado se ve: se guarda como quedó.
            self.out.push(Out::Config);
        }
        self.drop_hold();
        self.dirty = true;
    }
    /// true si la llevaban en la mano. Se queda donde está hasta que el puntero salga y vuelva.
    fn let_go(&mut self, calm: bool) -> bool {
        if !std::mem::take(&mut self.grabbed) {
            return false;
        }
        (self.armed, self.dirty) = (false, true);
        self.out.push(Out::LetGo { calm });
        true
    }
    fn turn(&mut self, k: Knob, f: f32) {
        let mut c = self.s.config.clone();
        k.set(&mut c, f);
        if c != self.s.config {
            self.configure(c);
        }
    }
    fn slide(&mut self, k: Slide, f: f32) {
        let f = f.clamp(0.0, 1.0);
        self.dirty = true;
        match k {
            Slide::Volume => self.set_volume(f),
            Slide::Seek => self.ui.seek = Some(f),
            Slide::Knob(k) => self.ui.knob = Some((k, f)),
            Slide::Hub(h) => self.hub_slide(h, f),
            Slide::Hue => self.picked(|p| p.hsv.h = f.min(0.9999)),
        }
    }
    fn drag_scroll(&mut self, id: Id, track: Rect, h: f32, max: f32, y: f32) {
        if let Some(s) = self.ui.scrolls.get_mut(&id) {
            s.snap(((y - self.grab - track.y) / (track.h - h).max(1.0)).clamp(0.0, 1.0) * max);
            self.dirty = true;
        }
    }
    /// Volumen elegido por el usuario. Uno mayor que cero quita el silencio, sea cual sea el que había guardado.
    fn set_volume(&mut self, v: f32) {
        let v = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if self.s.audio.muted && v <= 0.0 {
            return;
        }
        // Se refleja ya; el servicio confirma después.
        self.s.audio.muted = false;
        self.s.audio.volume = v;
        self.out.push(Out::Act(Action::SetVolume(v)));
    }
    /// Sube o baja `by` puntos. Lo que no llega a un punto se guarda para la siguiente.
    fn step_volume(&mut self, by: f32) {
        let (kept, at) = self.wheel;
        let sum = if self.t - at > WHEEL_PAUSE || kept * by < 0.0 { by } else { kept + by };
        let n = (sum + 0.001 * sum.signum()).trunc();
        self.wheel = (sum - n, self.t);
        // En silencio, bajar no cambia nada: así se conserva el volumen al que se quiere volver.
        if n == 0.0 || (self.s.audio.muted && n < 0.0) {
            return;
        }
        self.set_volume(self.s.audio.volume + n / 100.0);
    }
    fn finish_seek(&mut self) {
        if let (Some(f), Some(m)) = (self.ui.seek.take(), &mut self.s.media) {
            let to = m.duration.mul_f32(f);
            (m.position, m.sampled_at) = (to, Some(Instant::now()));
            self.out.push(Out::Act(Action::Seek(to)));
        }
    }
    /// `notches`: 1.0 por muesca hacia arriba; los paneles táctiles mandan fracciones.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) {
        self.dirty = true;
        let slider = matches!(self.ui.at(x, y).map(|h| &h.kind), Some(Kind::Slider(Slide::Volume, _)));
        if self.just_opened(x, y) && !slider && !self.ui.areas.iter().any(|a| a.rect.contains(x, y)) {
            // Se abrió justo cuando el usuario iba a mover el volumen.
            self.close();
        }
        if self.s.config.tucked && !self.shell.open {
            return;
        }
        if !self.shell.open || slider {
            self.step_volume(2.0 * notches);
            if !self.shell.open {
                self.armed = false;
                self.say(Notice::Volume);
            }
            return;
        }
        if let Some(a) = self.ui.areas.iter().rev().find(|a| a.rect.contains(x, y)) {
            let (id, max) = (a.id, a.max);
            self.scroll_by(id, max, -58.0 * notches);
        }
    }
    fn scroll_by(&mut self, id: Id, max: f32, by: f32) {
        if let Some(s) = self.ui.scrolls.get_mut(&id) {
            s.to((s.target + by).clamp(0.0, max));
            self.dirty = true;
        }
    }

    // --- Archivos ---

    pub fn drag_enter(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if self.shell.view != View::Drop || !self.shell.open {
            self.before = self.shell.open.then_some(self.shell.view);
        }
        (self.ui.dropping, self.ui.zone) = (true, None);
        self.s.convert.drag = Some(Offer::new(files));
        self.out.push(Out::Warm);
        self.open(View::Drop, false);
    }
    pub fn drag_move(&mut self, x: f32, y: f32) {
        let z = self.ui.at(x, y).and_then(|h| if let Kind::Zone(z) = h.kind { Some(z) } else { None });
        self.dirty |= z != self.ui.zone;
        self.ui.zone = z;
    }
    pub fn drag_leave(&mut self) {
        (self.ui.dropping, self.ui.zone) = (false, None);
        self.outside_since = Some(self.t);
        self.dirty = true;
        if let Some(v) = self.before.take() {
            self.open(v, false);
        }
    }
    pub fn drop_files(&mut self, x: f32, y: f32, files: Vec<PathBuf>) {
        self.drag_move(x, y);
        let zone = self.ui.zone;
        let known = self.s.convert.drag.take().filter(|o| o.files == files);
        if files.is_empty() {
            return self.drag_leave();
        }
        (self.ui.dropping, self.ui.zone, self.before) = (false, None, None);
        self.dirty = true;
        let offer = known.unwrap_or_else(|| Offer::new(files));
        match zone {
            Some(Zone::Shelf) => self.shelve(offer.files),
            Some(Zone::To(t)) => {
                self.out.push(Out::Convert(offer.files, t));
                self.open(View::Convert, false);
            }
            None if offer.hopeless() => self.shelve(offer.files),
            _ => self.offer(offer),
        }
        // Quien acaba de soltar algo quiere verlo un momento.
        self.outside_since = Some(self.t + 1.2);
    }
    fn shelve(&mut self, files: Vec<PathBuf>) {
        self.out.push(Out::Act(Action::AddFiles(files)));
        self.open(View::Shelf, false);
    }

    // --- Teclado ---

    fn focus(&mut self, f: FieldId) {
        self.ui.focus = Some(f);
        self.ui.typed_at = self.t;
        self.out.push(Out::Focus(true));
    }
    fn unfocus(&mut self) {
        if self.ui.focus.take().is_some() {
            self.dirty = true;
            if !self.pinned {
                self.out.push(Out::Focus(false));
            }
        }
    }
    pub fn insert(&mut self, s: &str) {
        if self.hub_insert(s) {
            return;
        }
        if let Some(f) = self.ui.focus {
            self.ui.field(f).insert(s);
            self.ui.typed_at = self.t;
            self.dirty = true;
            self.typed();
        } else if self.shell.open && self.shell.view == View::Clipboard && !s.trim().is_empty() && !self.s.clips.is_empty() {
            // Escribir en Portapapeles empieza a buscar.
            self.ui.focus = Some(FieldId::Search);
            self.insert(s);
        } else if let Some(f) = self.typing_into().filter(|_| !s.trim().is_empty()) {
            self.ui.focus = Some(f);
            self.insert(s);
        } else if self.shell.open && matches!(self.shell.view, View::Home | View::More) && !s.trim().is_empty() && !self.s.config.offline {
            // Y en Inicio, a buscar en internet; nada sale hasta pulsar Entrar.
            self.open(View::More, false);
            self.ui.focus = Some(FieldId::Web);
            self.insert(s);
        }
    }
    pub fn key(&mut self, k: Key, ctrl: bool, shift: bool) {
        if !self.shell.open {
            return;
        }
        self.dirty = true;
        if self.hub_key(k, ctrl, shift) {
            return;
        }
        if let Some(f) = self.ui.focus {
            self.ui.typed_at = self.t;
            let q = self.ui.field(f);
            match k {
                Key::Left => q.step(if ctrl { Move::WordLeft } else { Move::Left }, shift),
                Key::Right => q.step(if ctrl { Move::WordRight } else { Move::Right }, shift),
                Key::Home => q.step(Move::Home, shift),
                Key::End => q.step(Move::End, shift),
                Key::Back => q.backspace(ctrl),
                Key::Delete => q.delete(ctrl),
                Key::All => q.select_all(),
                Key::Copy | Key::Cut => {
                    let s = q.selected();
                    if !s.is_empty() {
                        self.out.push(if k == Key::Cut { Out::Cut(s) } else { Out::Copy(s) });
                    }
                }
                Key::Paste => self.out.push(Out::Paste),
                Key::Enter => self.run(Cmd::Submit(f)),
                Key::Esc if !q.is_empty() => q.clear(),
                Key::Esc if f == FieldId::City && self.s.config.place.is_some() => self.run(Cmd::EditCity(false)),
                Key::Esc => self.close(),
                Key::Tab => {
                    // Con el foco del teclado puesto en este campo, el siguiente es su vecino.
                    self.ui.key_focus = Some(id("campo", f as u64));
                    self.ui.focus = None;
                    self.tab_focus(shift);
                }
                Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Space | Key::Undo => {}
            }
            if matches!(k, Key::Back | Key::Delete | Key::Esc) {
                self.typed();
            }
            return;
        }
        let at = self.ui.key_focus.and_then(|i| self.ui.stop(i)).cloned();
        let slider = at.as_ref().and_then(|h| if let Kind::Slider(s, _) = h.kind { Some(s) } else { None });
        match (k, slider) {
            (Key::Esc, _) => {
                self.greeted();
                self.close();
            }
            (Key::Tab, _) => self.tab_focus(shift),
            (Key::Left | Key::Right | Key::Up | Key::Down, _) if at.as_ref().is_some_and(|h| matches!(h.kind, Kind::Area(_))) => {
                let by = |more, less| if k == more { 0.02 } else if k == less { -0.02 } else { 0.0 };
                self.picked(|p| p.nudge(0.0, by(Key::Right, Key::Left), by(Key::Up, Key::Down)));
            }
            (Key::Left | Key::Right, Some(s)) => self.nudge(s, if k == Key::Right { 1.0 } else { -1.0 }),
            (Key::Left, _) => self.run(Cmd::Go(self.shell.view.step(-1, &self.s.config))),
            (Key::Right, _) => self.run(Cmd::Go(self.shell.view.step(1, &self.s.config))),
            (Key::Up | Key::Down | Key::PageUp | Key::PageDown, _) => {
                let by = if matches!(k, Key::PageUp | Key::PageDown) { 180.0 } else { 54.0 };
                if let Some(a) = self.ui.areas.last().copied() {
                    self.scroll_by(a.id, a.max, if matches!(k, Key::Up | Key::PageUp) { -by } else { by });
                }
            }
            (Key::Enter | Key::Space, _) => {
                match at.map(|h| h.kind) {
                    Some(Kind::Button(c) | Kind::Drag(_, c) | Kind::Pill(c) | Kind::Sort { cmd: c, .. }) => self.run(c),
                    Some(Kind::Field(f, _)) => self.focus(f),
                    _ => {}
                }
            }
            (Key::Delete, _) => self.remove_focused(),
            _ => {}
        }
    }
    /// El servicio ya tiene lo cortado: ahora sí se quita del campo.
    pub fn cut_done(&mut self, s: &str) {
        if self.hub_cut(s) {
            return;
        }
        if let Some(f) = self.ui.focus {
            let q = self.ui.field(f);
            // Si mientras tanto se escribió encima, ya no hay nada que quitar.
            if q.selected() == s {
                q.erase();
                self.dirty = true;
                self.typed();
            }
        }
    }
    /// Supr sobre un elemento de una lista. El foco pasa al siguiente, o al anterior si era el último.
    fn remove_focused(&mut self) {
        let Some(at) = self.ui.key_focus.and_then(|i| self.ui.stop(i)) else { return };
        let Some(own) = (if at.remove.is_some() { Some(at) } else { at.owner.and_then(|o| self.ui.stop(o)) }) else { return };
        let Some(cmd) = own.remove.clone() else { return };
        let list: Vec<Id> = self.ui.tab_order().iter().filter(|s| s.remove.is_some()).map(|s| s.id).collect();
        let i = list.iter().position(|id| *id == own.id).unwrap_or(0);
        let before = i.checked_sub(1).and_then(|i| list.get(i));
        self.ui.key_focus = match (&cmd, list.get(i + 1)) {
            // Los pendientes se identifican por su posición: el siguiente ocupa la de este.
            (Cmd::RemoveTodo(_), Some(_)) => Some(own.id),
            (_, next) => next.or(before).copied(),
        };
        self.run(cmd);
    }
    fn nudge(&mut self, s: Slide, by: f32) {
        match (s, &self.s.media) {
            (Slide::Volume, _) => self.step_volume(5.0 * by),
            (Slide::Hub(h), _) => self.hub_nudge(h, by),
            (Slide::Hue, _) => self.picked(|p| p.nudge(0.01 * by, 0.0, 0.0)),
            (Slide::Knob(k), _) => self.turn(k, k.get(&self.s.config) + k.step() * by),
            (Slide::Seek, Some(m)) if !m.duration.is_zero() => {
                let p = media::position(m, Instant::now()).as_secs_f32() + 5.0 * by;
                self.ui.seek = Some((p / m.duration.as_secs_f32()).clamp(0.0, 1.0));
                self.finish_seek();
            }
            _ => {}
        }
    }
    fn tab_focus(&mut self, back: bool) {
        let order = self.ui.tab_order();
        let n = order.len();
        if n == 0 {
            return;
        }
        let next = match self.ui.key_focus.and_then(|i| order.iter().position(|h| h.id == i)) {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None if back => n - 1,
            None => 0,
        };
        let h = order[next].clone();
        self.ui.key_focus = Some(h.id);
        self.reveal(&h);
        if let Kind::Field(f, _) = h.kind {
            self.focus(f);
        }
    }
    /// Desplaza su lista lo justo para que se vea entero.
    fn reveal(&mut self, h: &Stop) {
        let Some(a) = h.area.and_then(|a| self.ui.areas.get(a)).copied() else { return };
        if let Some(s) = self.ui.scrolls.get_mut(&a.id) {
            const AIR: f32 = 16.0;
            let top = h.rect.y - a.rect.y + s.value;
            let (lo, hi) = (top - AIR, top + h.rect.h + AIR - a.rect.h);
            s.to((if s.target > lo { lo } else { s.target.max(hi) }).clamp(0.0, a.max));
        }
    }

    // --- Órdenes ---

    pub fn run(&mut self, c: Cmd) {
        self.dirty = true;
        match c {
            Cmd::Go(View::Web) => self.browse(None),
            Cmd::Go(v) => {
                self.ui.focus = None;
                if self.shell.view == View::Welcome {
                    self.greeted();
                }
                self.open(v, false);
            }
            Cmd::Welcomed(v) => {
                self.greeted();
                self.open(v, false);
            }
            Cmd::PinTab(v) => {
                let Some(t) = v.tab() else { return };
                let mut bar = self.s.config.bar.clone();
                if let Some(i) = bar.iter().position(|b| *b == t) {
                    bar.remove(i);
                    self.ui.full = None;
                } else if bar.len() >= BAR_MAX {
                    self.ui.full = Some(self.t);
                    return;
                } else {
                    bar.push(t);
                }
                self.s.config.set_bar(bar);
                self.out.push(Out::Config);
            }

            Cmd::To(t) => {
                if let Some(o) = self.s.convert.choice.take() {
                    self.out.push(Out::Convert(o.files, t));
                }
            }
            Cmd::Offer(files) => self.offer(Offer::new(files)),
            Cmd::DropOffer => self.s.convert.choice = None,
            Cmd::ShelveOffer => {
                if let Some(o) = self.s.convert.choice.take() {
                    self.shelve(o.files);
                }
            }
            Cmd::PickFiles => {
                self.out.push(Out::Warm);
                self.out.push(Out::Choose(Choose::Convert));
            }
            Cmd::CancelJob(id) => self.out.push(Out::CancelJob(id)),
            Cmd::ForgetJob(id) => {
                self.s.convert.jobs.retain(|j| j.id != id);
                self.notice.take_if(|n| n.0 == Notice::Converted(id));
            }
            Cmd::ForgetJobs => self.s.convert.jobs.retain(|j| j.outcome.is_none()),
            Cmd::OpenFile(p) => {
                self.done_with_notice();
                self.out.push(Out::OpenFile(p));
            }
            Cmd::RevealFile(p) => {
                self.done_with_notice();
                self.out.push(Out::RevealFile(p));
            }

            Cmd::EditCity(on) => {
                self.s.sky.searching(on);
                self.ui.field(FieldId::City).clear();
                self.open(View::Weather, false);
                if on && !self.s.config.offline {
                    self.focus(FieldId::City);
                } else {
                    self.unfocus();
                }
            }
            Cmd::PickCity(p) => {
                self.ui.field(FieldId::City).clear();
                self.unfocus();
                self.s.sky.searching(false);
                let c = Config { place: Some(p), ..self.s.config.clone() };
                self.configure(c);
            }
            Cmd::RefreshWeather => self.out.push(Out::RefreshWeather),

            Cmd::AskAccess => self.out.push(Out::AskAccess),
            Cmd::AccessSettings => self.out.push(Out::AccessSettings),
            Cmd::OpenNote(id) => {
                self.close();
                self.out.push(Out::OpenNote(id));
            }
            Cmd::RemoveNote(id) => self.out.push(Out::RemoveNote(id)),
            Cmd::ClearNotes => self.out.push(Out::ClearNotes),
            Cmd::Fps(on) => {
                (self.s.fps.meter, self.s.fps.sample) = (if on { Meter::Asking } else { Meter::Off }, None);
                self.out.push(Out::Fps(on));
            }
            Cmd::Act(a) => self.act(a),
            Cmd::Submit(f) => self.submit(f),
            Cmd::ClearField(f) => {
                self.ui.field(f).clear();
                self.focus(f);
            }
            Cmd::Style(o) => self.style(o),
            Cmd::Desk(o) => self.desk(o),
            Cmd::ToggleTodo(i) => self.todos(|t| t.get_mut(i).into_iter().for_each(|t| t.done ^= true)),
            Cmd::RemoveTodo(i) => self.todos(|t| {
                if i < t.len() {
                    t.remove(i);
                }
            }),
            Cmd::Autostart(on) => self.out.push(Out::Autostart(on)),
            Cmd::Section(v) => {
                self.about_pc(v);
                self.forget_keys();
                self.unfocus();
                self.leave_editor(View::Settings, v);
                self.ui.section = v;
            }
            Cmd::Center => self.center(),
            Cmd::Learn(k) => {
                let same = self.ui.learning == Some(k);
                self.forget_keys();
                if !same {
                    self.unfocus();
                    self.ui.learning = Some(k);
                    self.out.extend([Out::Learning, Out::Focus(true)]);
                }
            }
            Cmd::Launch(p) => {
                self.close();
                self.out.push(Out::OpenFile(p));
            }
            Cmd::HideFront => self.out.push(Out::HideFront),
            Cmd::Choose(what) => self.out.push(Out::Choose(what)),
            Cmd::Ask(id, then) => match self.ui.asking.filter(|a| a.0 == id) {
                Some((_, at)) if self.t - at < ASK_MIN => {}
                Some(_) => {
                    self.ui.asking = None;
                    self.run(*then);
                }
                None => self.ui.asking = Some((id, self.t)),
            },
            Cmd::Extra(d) => self.act_b(d),
            Cmd::Hub(c) => self.hub_run(c),
        }
    }
    /// De vuelta a su sitio de siempre en este monitor.
    pub fn center(&mut self) {
        let mut c = self.s.config.clone();
        c.set_spot(&self.s.screen, None);
        c.tucked = false;
        self.configure(c);
    }
    /// Lo elegido en un diálogo de Windows.
    pub fn chosen(&mut self, what: Choose, files: Vec<PathBuf>) {
        if what != Choose::Convert {
            // El diálogo la dejó sin teclado y cerrada: se vuelve a donde se estaba, con lo elegido a la vista.
            self.open(match what { Choose::Images | Choose::Videos => View::Capture, Choose::Music => View::Media, Choose::Calendar => View::Calendar, _ => View::Settings }, true);
            self.out.push(Out::Focus(true));
        }
        let Some(first) = files.first().cloned() else { return };
        match what {
            Choose::Convert => self.offer(Offer::new(files)),
            Choose::Images | Choose::Videos | Choose::Music => self.chosen_b(what, first),
            Choose::Calendar => self.out.extend(files.into_iter().map(|f| HubOut::AddCalendar(f).into())),
            Choose::HideApp | Choose::HideFolder => self.hide_from(first.to_string_lossy().into_owned()),
            Choose::Favorite => {
                let mut c = self.s.config.clone();
                if !c.favorites.contains(&first) && c.favorites.len() < FAVORITES_MAX {
                    c.favorites.push(first);
                    self.configure(c);
                }
            }
        }
    }
    pub fn hide_from(&mut self, app: String) {
        let mut c = self.s.config.clone();
        if !c.hide_apps.iter().any(|a| a.eq_ignore_ascii_case(&app)) && c.hide_apps.len() < LIST_MAX {
            c.hide_apps.insert(0, app);
            self.configure(c);
        }
    }
    /// Ya se atendió el aviso de la isla compacta.
    fn done_with_notice(&mut self) {
        if !self.shell.open {
            self.notice = None;
        }
    }
    /// El navegador es otra ventana: la isla se recoge y le deja el teclado.
    fn browse(&mut self, what: Option<String>) {
        if self.s.config.offline {
            return self.open(View::More, false);
        }
        self.greeted();
        self.close();
        self.out.retain(|o| *o != Out::Focus(false));
        self.out.push(Out::Web(what));
    }
    pub fn fps_failed(&mut self, code: u32) {
        (self.s.fps.meter, self.dirty) = (Meter::Failed(code), true);
    }
    /// Cambia la configuración y lo que depende de ella.
    fn configure(&mut self, c: Config) {
        let old = std::mem::replace(&mut self.s.config, c);
        let c = &self.s.base.config;
        if c.clipboard_history != old.clipboard_history {
            self.out.push(Out::Act(Action::SetClipboardHistory(c.clipboard_history)));
        }
        if c.place != old.place {
            self.s.sky = Sky::default();
        }
        if c.offline && !old.offline {
            (self.s.sky.waiting, self.s.sky.found, self.s.page_open) = (None, None, false);
        }
        if !c.offline {
            self.s.sky.error.take_if(|e| *e == islet_weather::WeatherError::Offline);
        }
        self.hub_configured(&old);
        self.out.push(Out::Config);
        self.configured(&old);
        if old.notifications && !self.s.config.notifications {
            self.forget_notes();
        }
        self.dirty = true;
    }
    fn todos(&mut self, f: impl FnOnce(&mut Vec<Todo>)) {
        f(&mut self.s.config.todos);
        self.out.push(Out::Config);
    }
    fn submit(&mut self, f: FieldId) {
        let text = self.ui.text(f).trim().to_owned();
        if text.is_empty() {
            return;
        }
        match f {
            FieldId::Search | FieldId::Song | FieldId::Command | FieldId::Notes | FieldId::Note => return,
            FieldId::Translate => return self.act_b(Do::TranslateNow),
            FieldId::Station => return self.out.push(Out::Extra(crate::services_b::Order::Stations(text))),
            FieldId::Alarm => {
                if !self.add_alarm(&text) {
                    return;
                }
            }
            // Se aplica mientras se escribe.
            FieldId::ThemeName | FieldId::ThemeColor => return self.unfocus(),
            FieldId::HideApp => self.hide_from(text),
            FieldId::City => {
                (self.s.sky.found, self.s.sky.waiting) = (None, None);
                self.out.push(Out::SearchCity(text));
                return;
            }
            FieldId::Web => {
                self.ui.field(f).clear();
                return self.browse(Some(text));
            }
            FieldId::Todo => self.todos(|t| t.insert(0, Todo { text, done: false })),
            FieldId::Timer => match parse::parse(&text, self.unix_now()) {
                Some(parse::Entry::Timer { secs, text }) => self.out.push(Out::Act(Action::AddTimer { secs, text })),
                Some(parse::Entry::Reminder { due, text }) => self.out.push(Out::Act(Action::AddReminder { due, text })),
                None => return,
            },
        }
        self.ui.field(f).clear();
    }
    fn unix_now(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }
    fn act(&mut self, a: Action) {
        match a {
            Action::SetConfig(c) => self.configure(*c),
            Action::CopyClip(i) => {
                self.ui.copied = Some((i, self.t));
                self.out.push(Out::Act(a));
            }
            Action::ToggleMute => {
                self.s.audio.muted ^= true;
                self.out.push(Out::Act(a));
            }
            Action::Snip => self.act_b(Do::Region),
            Action::Record => self.act_b(Do::RecordRegion),
            Action::PickColor => self.act_b(Do::PickColor),
            Action::ReadText => self.act_b(Do::ReadText),
            Action::Tuck(on) => self.tuck(on),
            Action::CommandBar => self.command_bar(),
            Action::Go(t) => self.run(Cmd::Go(t.into())),
            Action::Close => self.close(),
            Action::OpenConfigFolder => self.out.push(Out::OpenFolder),
            Action::Quit => self.out.push(Out::Quit),
            a => self.out.push(Out::Act(a)),
        }
    }

    // --- Tiempo ---

    /// Avanza hasta `now`. `dt`: segundos desde el cuadro anterior.
    pub fn update(&mut self, now: &Now, dt: f32) {
        self.t = now.t;
        if self.shell.moving() || self.ui.moving() {
            self.shell.step(dt);
            self.ui.step(dt);
            self.dirty = true;
        } else if self.shell.open && self.palette().aurora && !self.ui.instant {
            self.shell.step(dt);
        }
        if let Some((n, end)) = self.notice.take_if(|n| self.t >= n.1) {
            // Vencido mucho antes de esta vuelta: la PC dormía y nadie lo vio.
            let next = if self.t - end > ASLEEP && matches!(n, Notice::Extra(Told::Saved(_))) { Some(n) } else { self.waiting.take_if(|_| !self.shell.open) };
            self.notice = next.map(|n| (n.clone(), self.t + n.seconds()));
            self.dirty = true;
        }
        if self.ui.copied.is_some_and(|c| self.t - c.1 > 1.4) {
            self.ui.copied = None;
            self.dirty = true;
        }
        if self.ui.asking.is_some_and(|a| self.t - a.1 > ASK) {
            self.ui.asking = None;
            self.dirty = true;
        }
        if self.ui.full.is_some_and(|t| self.t - t > ASK) {
            self.ui.full = None;
            self.dirty = true;
        }
        if self.ui.tip_here && !self.ui.tip_on && self.t - self.ui.hover_at >= TIP {
            self.ui.tip_on = true;
            self.dirty = true;
        }
        self.update_b();
        self.hub_update(now);
        self.live_buddy(now);
        let had_buttons = self.has_buttons();
        let live = activity::pick(&self.s, self.notice.as_ref().map(|n| &n.0));
        if live != self.live {
            self.live = live;
            self.dirty = true;
        }
        // El puntero estaba ahí por el aviso, no para abrir la isla.
        if had_buttons && !self.has_buttons() && self.pointer.is_some() && !self.shell.open {
            self.armed = false;
        }
        if self.wants_open() && self.rest.is_some_and(|r| self.t - r.0 >= self.dwell()) {
            let v = self.natural_view();
            self.open(v, false);
            self.grace = self.pointer.map(|(x, y)| (self.t, x, y));
        }
        if self.may_close() && self.outside_since.is_some_and(|t| self.t - t >= self.linger()) {
            self.close();
        }
        let fade = self.opacity();
        if self.shell.fade.target != fade {
            self.shell.fade.to(fade);
            self.dirty = true;
        }
    }
    /// Se atenúa en reposo, si así se eligió, mientras no tenga nada que decir.
    fn opacity(&self) -> f32 {
        let busy = matches!(self.live.0, Live::Due(_) | Live::Notice(_) | Live::Agent(_) | Live::Recording | Live::Voice | Live::Hub(HubLive::Alarm(_)));
        let idle = !self.shell.open && self.pointer.is_none() && !self.grabbed && !self.s.config.tucked && !busy;
        match (&self.ghost, idle) {
            (Some(_), _) => FAINT,
            (_, true) => self.s.config.rest_opacity as f32 / 100.0,
            _ => 1.0,
        }
    }
    fn dwell(&self) -> f64 {
        self.s.config.open_delay as f64 / 1000.0
    }
    fn wants_open(&self) -> bool {
        !self.shell.open && self.armed && !self.s.config.tucked && self.s.config.open_on_hover && self.pointer.is_some() && self.down.is_none() && !self.has_buttons()
    }
    fn linger(&self) -> f64 {
        if self.shell.view == View::Convert && self.s.convert.choice.is_some() { LINGER_CHOICE } else { LINGER }
    }
    fn may_close(&self) -> bool {
        self.shell.open && (self.shell.view != View::Welcome || self.s.config.welcomed) && !self.pinned && self.ui.focus.is_none() && self.down.is_none() && self.loose.is_none() && !self.ui.dropping && self.pointer.is_none()
    }
    /// ¿Hace falta mirar dónde está el puntero aunque Windows no avise? (la silueta se mueve bajo un ratón quieto)
    pub fn watches_pointer(&self) -> bool {
        self.shell.open || self.pointer.is_some()
    }

    pub fn moving(&self) -> bool {
        self.shell.moving() || self.ui.moving()
    }
    /// ¿Se está viendo un arco que gira?
    fn waits(&self, view: View) -> bool {
        let (s, unknown) = (&self.s, |o: &Option<Offer>| o.as_ref().is_some_and(|o| o.targets.is_none()));
        match view {
            View::Drop => self.ui.dropping && unknown(&s.convert.drag),
            View::Convert => unknown(&s.convert.choice),
            View::Weather if s.config.offline => false,
            View::Weather => s.sky.waiting.is_some() || (!s.sky.editing && s.config.place.is_some() && s.sky.forecast.is_none() && s.sky.error.is_none()),
            View::Notifications => s.config.notifications && s.notes.access.is_none(),
            v => self.waits_b(v),
        }
    }
    /// Segundos hasta el próximo cambio visible que nadie más va a avisar.
    pub fn next_visual(&self, now: &Now) -> f32 {
        let (open, view) = (self.shell.open, self.shell.view);
        let still = self.ui.instant;
        let mut next = 60.0 - (now.unix % 60.0) as f32 + 0.02;
        let mut at = |s: f32| next = next.min(s.max(0.001));
        let timers = self.s.reminders.iter().any(|r| r.is_timer && !r.fired);
        let shown = |l: &Live| matches!(l, Live::Timer(_));
        if timers && ((open && matches!(view, View::Home | View::Timers)) || (!open && (shown(&self.live.0) || self.live.1.as_ref().is_some_and(shown)))) {
            at(1.0 - now.unix.fract() as f32 + 0.004);
        }
        let c = &self.s.config;
        if c.clock_seconds && (open || (!c.tucked && c.shows_time() && matches!(self.live.0, Live::Clock | Live::Mic))) {
            at(1.0 - now.unix.fract() as f32 + 0.004);
        }
        let playing = self.s.media.as_ref().is_some_and(|m| m.playing);
        if playing && !open && !c.tucked && self.live.0 == Live::Music && !still && !c.style.buddy {
            at(1.0 / 14.0);
        }
        if playing && open && view == View::Media {
            at(0.5);
        }
        if open && !still && self.palette().aurora {
            at(1.0 / 20.0);
        }
        if open && !still && self.waits(view) {
            at(1.0 / 30.0);
        }
        at(self.buddy_wait());
        if self.ui.focus.is_some() {
            at(caret_phase(now.t, self.ui.typed_at).1);
        }
        self.next_line().into_iter().for_each(&mut at);
        next.min(self.hub_next_visual(now))
    }
    /// Segundos hasta la próxima decisión (cerrar, quitar un aviso…), se vea o no.
    pub fn next_logic(&self) -> f32 {
        let mut next = f32::INFINITY;
        let mut at = |t: Option<f64>| next = next.min(t.map_or(f32::INFINITY, |t| (t - self.t).max(0.001) as f32));
        at(self.notice.as_ref().map(|n| n.1));
        at(self.ui.copied.map(|c| c.1 + 1.41));
        at(self.ui.asking.map(|a| a.1 + ASK + 0.01));
        at((self.ui.tip_here && !self.ui.tip_on).then_some(self.ui.hover_at + TIP));
        at(self.rest.filter(|_| self.wants_open()).map(|r| r.0 + self.dwell()));
        at(self.outside_since.filter(|_| self.may_close()).map(|t| t + self.linger()));
        at(self.ui.full.map(|t| t + ASK + 0.01));
        at(self.hub_next_logic());
        if self.watches_pointer() {
            next = next.min(0.12);
        }
        if self.ghost.is_some() {
            next = next.min(0.03);
        }
        next.min(self.next_logic_b())
    }

    pub fn draw(&mut self, c: &Canvas, now: &Now) {
        let p = self.palette();
        let main = activity::pill(&self.live.0, &self.s, now, &p);
        let second = self.live.1.as_ref().map(|l| activity::pill(l, &self.s, now, &p));
        self.shell.draw(c, &self.s, &p, &mut self.ui, now, main, second);
    }
    /// Tras dibujar: las zonas pudieron moverse bajo el puntero.
    pub fn drawn(&mut self) {
        self.dirty = std::mem::take(&mut self.ui.again);
        // Con las zonas ya al día, lo arrastrado puede tener que pasar a otro vecino aunque el puntero no se mueva.
        if std::mem::take(&mut self.stale) {
            if let (Some(s), Some(d)) = (self.ui.sorting, &self.down) {
                self.sort(s, d.hit.rect.w);
            }
        }
        self.rehover();
    }
    #[cfg(test)]
    fn at_time(&mut self, t: f64) {
        let mut n = crate::demo::now();
        n.t = t;
        self.update(&n, 0.016);
    }
}

/// Lleva `v[from]` a quedar justo antes de lo que hoy está en `to`.
fn shift<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from < v.len() {
        let t = v.remove(from);
        v.insert((if to > from { to - 1 } else { to }).min(v.len()), t);
    }
}
/// Lo que hace un atajo. Abrir la isla no es una acción: la alterna `App::shortcut`.
pub fn shortcut_action(k: Shortcut) -> Option<Action> {
    match k {
        Shortcut::Open | Shortcut::Screen | Shortcut::Voice => None,
        Shortcut::Tuck => Some(Action::Tuck(true)),
        Shortcut::Region => Some(Action::Snip),
        Shortcut::Command => Some(Action::CommandBar),
        Shortcut::Record => Some(Action::Record),
        Shortcut::Picker => Some(Action::PickColor),
        Shortcut::ReadText => Some(Action::ReadText),
    }
}
pub fn shortcut_name(k: Shortcut) -> &'static str {
    match k {
        Shortcut::Open => "Abrir la isla",
        Shortcut::Tuck => "Esconder o mostrar",
        Shortcut::Region => "Capturar una región",
        Shortcut::Command => "Barra de comandos",
        Shortcut::Record => "Grabar una región, o detener",
        Shortcut::Picker => "Cuentagotas",
        Shortcut::ReadText => "Leer texto de la pantalla",
        Shortcut::Screen => "Capturar la pantalla",
        Shortcut::Voice => "Hablar, mientras se mantiene",
    }
}

fn id_of_jobs() -> Id {
    id("conversiones", 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, shell::CANVAS};
    use islet_gfx::Gfx;

    mod style;

    pub(super) struct Rig {
        pub(super) a: App,
        gfx: Gfx,
        pub(super) now: Now,
    }
    impl Rig {
        pub(super) fn new() -> Self {
            let (s, now) = demo::state();
            let mut a = App::new(s.config.clone(), true);
            a.s = s;
            a.s.reminders.clear();
            a.s.agents.clear();
            a.s.media = None;
            a.s.sky.forecast = None;
            let mut r = Self { a, gfx: Gfx::new_warp().unwrap(), now };
            r.go(1.0);
            r.a.out.clear();
            r
        }
        /// Avanza el reloj y dibuja.
        pub(super) fn go(&mut self, t: f64) {
            self.now.t = t;
            self.a.wake(t);
            self.a.update(&self.now, 0.016);
            let (a, n) = (&mut self.a, &self.now);
            self.gfx.render_to_pixels(CANVAS.0 as u32, CANVAS.1 as u32, 1.0, |c| a.draw(c, n)).unwrap();
            self.a.drawn();
        }
        fn center(&self, id: Id) -> (f32, f32) {
            self.a.ui.hits.iter().find(|h| h.id == id).unwrap_or_else(|| panic!("sin zona")).rect.center()
        }
        pub(super) fn click(&mut self, id: Id) {
            let (x, y) = self.center(id);
            self.a.press(x, y, false);
            self.a.release(x, y);
        }
        fn hold(&mut self, x: f32, y: f32) {
            self.a.pointer(Some((x, y)));
            self.a.press(x, y, false);
        }
        pub(super) fn said(&mut self, o: Out) -> bool {
            std::mem::take(&mut self.a.out).contains(&o)
        }
    }
    const MID: (f32, f32) = (350.0, 20.0);

    #[test]
    fn abre_al_quedarse_y_cierra_al_salir() {
        let mut r = Rig::new();
        r.a.pointer(Some(MID));
        r.a.at_time(1.15);
        assert!(!r.a.is_open(), "de paso no abre");
        r.go(1.25);
        assert!(r.a.is_open());
        r.a.pointer(None);
        r.a.at_time(1.3);
        assert!(r.a.is_open());
        r.a.at_time(1.7);
        assert!(!r.a.is_open());
    }
    #[test]
    fn fuera_de_la_silueta_no_cuenta() {
        let mut r = Rig::new();
        r.a.pointer(Some((350.0, 200.0)));
        r.go(3.0);
        assert!(!r.a.is_open());
    }
    #[test]
    fn esc_no_reabre_con_el_puntero_encima() {
        let mut r = Rig::new();
        r.a.pointer(Some(MID));
        r.go(1.25);
        assert!(r.a.is_open());
        r.a.key(Key::Esc, false, false);
        r.go(1.3);
        r.go(3.0);
        assert!(!r.a.is_open());
        r.a.pointer(None);
        r.a.at_time(3.1);
        r.a.pointer(Some(MID));
        r.a.at_time(3.35);
        assert!(r.a.is_open());
    }
    #[test]
    fn el_teclado_la_deja_fija_y_recorre() {
        let mut r = Rig::new();
        r.a.toggle();
        assert_eq!(r.a.out.last(), Some(&Out::Focus(true)));
        r.go(1.1);
        r.a.pointer(None);
        r.go(9.0);
        assert!(r.a.is_open());
        r.a.key(Key::Right, false, false);
        assert_eq!(r.a.shell.view, View::Media);
        r.a.key(Key::Left, false, false);
        r.a.key(Key::Left, false, false);
        assert_eq!(r.a.shell.view, View::Settings);
        r.go(9.1);
        r.a.key(Key::Tab, false, false);
        assert_eq!(r.a.ui.key_focus, Some(id("ir", View::Home as u64)));
        r.a.key(Key::Enter, false, false);
        assert_eq!(r.a.shell.view, View::Home);
        r.a.toggle();
        assert!(!r.a.is_open());
    }
    #[test]
    fn clic_en_pestana_y_pendiente_nuevo() {
        let mut r = Rig::new();
        r.a.open(View::Media, false);
        r.go(1.1);
        r.click(id("ir", View::Home as u64));
        r.go(1.2);
        assert_eq!(r.a.shell.view, View::Home);
        r.click(id("campo", FieldId::Todo as u64));
        assert_eq!(r.a.ui.focus, Some(FieldId::Todo));
        r.a.insert("Niño á");
        r.a.key(Key::Enter, false, false);
        assert_eq!(r.a.s.config.todos[0].text, "Niño á");
        assert!(r.a.out.contains(&Out::Config));
        // Mientras se escribe no se cierra sola.
        r.a.pointer(None);
        r.go(20.0);
        assert!(r.a.is_open());
        r.a.blur();
        r.go(21.0);
        assert!(!r.a.is_open());
    }
    #[test]
    fn deslizador_y_rueda() {
        let mut r = Rig::new();
        r.a.open(View::Sound, false);
        r.go(1.1);
        let (x, y) = r.center(id("s-vol", 0));
        r.a.press(x, y, false);
        assert!(matches!(r.a.out.last(), Some(Out::Act(Action::SetVolume(v))) if (v - 0.5).abs() < 0.02));
        r.a.pointer(Some((9999.0, y)));
        assert_eq!(r.a.s.audio.volume, 1.0);
        r.a.release(x, y);
        r.a.close();
        r.go(1.3);
        r.a.wheel(MID.0, MID.1, -1.0);
        assert_eq!(r.a.out.last(), Some(&Out::Act(Action::SetVolume(0.98))));
        r.go(1.4);
        assert_eq!(r.a.live.0, Live::Notice(Notice::Volume));
        r.a.at_time(3.0);
        assert_eq!(r.a.live.0, Live::Clock);
    }
    #[test]
    fn arrastrar_del_estante_no_abre_el_archivo() {
        let mut r = Rig::new();
        r.a.open(View::Shelf, false);
        r.go(1.1);
        let (x, y) = r.center(id("archivo", 1));
        r.a.press(x, y, false);
        r.a.pointer(Some((x + 20.0, y)));
        assert!(matches!(r.a.out.last(), Some(Out::Drag(_))));
        r.a.out.clear();
        r.a.release(x + 20.0, y);
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::Act(Action::OpenShelf(_)))));
        r.click(id("archivo", 1));
        assert!(r.a.out.contains(&Out::Act(Action::OpenShelf(1))));
    }
    fn drop_on(r: &mut Rig, key: Id, files: &[PathBuf]) {
        let (x, y) = r.center(key);
        r.a.drag_move(x, y);
        r.a.drop_files(x, y, files.to_vec());
    }
    #[test]
    fn soltar_en_el_estante() {
        let mut r = Rig::new();
        let f = [PathBuf::from("C:/a.png")];
        r.a.drag_enter(f.to_vec());
        assert!(r.a.out.contains(&Out::Warm));
        r.go(1.1);
        assert_eq!((r.a.is_open(), r.a.shell.view), (true, View::Drop));
        drop_on(&mut r, id("z-estante", 0), &f);
        assert!(r.a.out.contains(&Out::Act(Action::AddFiles(f.to_vec()))));
        assert_eq!(r.a.shell.view, View::Shelf);
        r.a.pointer(None);
        r.a.at_time(2.0);
        assert!(r.a.is_open());
        r.a.at_time(3.0);
        assert!(!r.a.is_open());
    }
    #[test]
    fn soltar_en_un_formato_convierte_ya() {
        let mut r = Rig::new();
        let f = [PathBuf::from("C:/a.png")];
        r.a.drag_enter(f.to_vec());
        assert_eq!(r.a.unknown(), Some(&f[..]));
        r.a.known_targets(&f, vec![Target::Pdf, Target::Jpg]);
        assert_eq!(r.a.unknown(), None);
        r.go(1.1);
        drop_on(&mut r, id("z-formato", Target::Jpg as u64), &f);
        assert!(r.a.out.contains(&Out::Convert(f.to_vec(), Target::Jpg)));
        r.a.job_started(Some(JobId(7)), f.to_vec(), Target::Jpg);
        assert_eq!((r.a.shell.view, r.a.s.convert.active().count()), (View::Convert, 1));
        r.a.pointer(None);
        r.go(5.0);
        r.go(6.0);
        assert!(!r.a.is_open());
        r.a.at_time(6.1);
        assert_eq!(r.a.live.0, Live::Convert(JobId(7)));
        // Al terminar avisa, con el resultado a un clic.
        let outcome = islet_convert::Outcome { outputs: vec!["C:/a.jpg".into()], ..Default::default() };
        r.a.news(News::Convert(ConvertEvent::Finished { id: JobId(7), outcome }));
        r.go(7.0);
        assert_eq!(r.a.live.0, Live::Notice(Notice::Converted(JobId(7))));
        r.click(id("aviso", 0));
        assert!(r.a.out.contains(&Out::OpenFile("C:/a.jpg".into())) && !r.a.is_open());
    }
    #[test]
    fn soltar_en_convertir_ofrece_formatos_y_espera() {
        let mut r = Rig::new();
        let f = [PathBuf::from("C:/a.png")];
        r.a.drag_enter(f.to_vec());
        r.go(1.1);
        // Todavía sin saber los formatos.
        drop_on(&mut r, id("z-convertir", 0), &f);
        assert_eq!((r.a.shell.view, r.a.unknown()), (View::Convert, Some(&f[..])));
        r.a.known_targets(&f, vec![Target::Pdf]);
        r.a.pointer(None);
        r.go(6.0);
        assert!(r.a.is_open(), "da tiempo de elegir");
        r.click(id("c-formato", Target::Pdf as u64));
        assert!(r.a.out.contains(&Out::Convert(f.to_vec(), Target::Pdf)) && r.a.s.convert.choice.is_none());
    }
    #[test]
    fn arrastrar_y_arrepentirse_vuelve_a_donde_estaba() {
        let mut r = Rig::new();
        r.a.open(View::Media, false);
        r.go(1.1);
        r.a.drag_enter(vec!["C:/a.png".into()]);
        r.go(1.2);
        r.a.drag_leave();
        assert_eq!((r.a.shell.view, r.a.ui.dropping), (View::Media, false));
        // Y si estaba cerrada, al volver a abrir no aparece la vista de soltar.
        let mut r = Rig::new();
        r.a.drag_enter(vec!["C:/a.png".into()]);
        r.go(1.2);
        r.a.drag_leave();
        r.go(2.0);
        assert!(!r.a.is_open());
        r.a.show();
        assert_eq!(r.a.shell.view, View::Home);
        // Lo que no es un archivo de verdad no abre nada.
        let mut r = Rig::new();
        r.a.drag_enter(Vec::new());
        assert!(!r.a.is_open());
    }
    #[test]
    fn lo_que_no_se_convierte_va_al_estante() {
        let mut r = Rig::new();
        let f = [PathBuf::from("C:/a.zip")];
        r.a.drag_enter(f.to_vec());
        r.a.known_targets(&f, Vec::new());
        r.go(1.1);
        r.a.drop_files(5.0, 5.0, f.to_vec());
        assert!(r.a.out.contains(&Out::Act(Action::AddFiles(f.to_vec()))));
    }
    #[test]
    fn cancelar_sin_resultados_no_deja_rastro() {
        let mut r = Rig::new();
        r.a.job_started(Some(JobId(1)), vec!["C:/a.png".into()], Target::Pdf);
        r.a.news(News::Convert(ConvertEvent::Finished { id: JobId(1), outcome: islet_convert::Outcome { cancelled: true, ..Default::default() } }));
        assert!(r.a.s.convert.jobs.is_empty() && r.a.notice.is_none());
        // Un convertidor que no arrancó se dice, no se queda esperando.
        r.a.job_started(None, vec!["C:/a.png".into()], Target::Pdf);
        assert!(r.a.s.convert.choice.as_ref().is_some_and(Offer::hopeless));
    }
    #[test]
    fn el_clima_sale_solo_de_lo_que_se_escribe() {
        let mut r = Rig::new();
        (r.a.s.config.place, r.a.s.sky) = (None, Sky::default());
        r.a.open(View::Weather, true);
        r.go(1.1);
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::SearchCity(_) | Out::RefreshWeather)));
        r.a.run(Cmd::EditCity(true));
        r.a.insert("Madrid");
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::SearchCity(_))), "nada sale hasta Entrar");
        r.a.key(Key::Enter, false, false);
        assert_eq!(r.a.out.last(), Some(&Out::SearchCity("Madrid".into())));
        r.a.s.sky.waiting = Some(4);
        // Una respuesta vieja no cuenta.
        r.a.news(News::Weather(WeatherEvent::Search { id: 3, result: Ok(Vec::new()) }));
        assert!(r.a.s.sky.found.is_none());
        r.a.news(News::Weather(WeatherEvent::Search { id: 4, result: Ok(vec![demo::place()]) }));
        r.go(1.2);
        r.click(id("ciudad", 0));
        assert_eq!(r.a.s.config.place, Some(demo::place()));
        assert!(r.a.out.contains(&Out::Config));
        let mut other = demo::forecast(0, true);
        other.place.name = "Otra".into();
        r.a.news(News::Weather(WeatherEvent::Updated(other.into())));
        assert!(r.a.s.sky.forecast.is_none());
        r.a.news(News::Weather(WeatherEvent::Updated(demo::forecast(0, true).into())));
        assert!(r.a.s.sky.forecast.is_some());
    }
    #[test]
    fn sin_internet_no_abre_el_navegador() {
        let mut r = Rig::new();
        r.a.s.config.offline = true;
        r.a.open(View::Home, true);
        r.go(1.1);
        r.a.run(Cmd::Go(View::Web));
        assert_eq!(r.a.shell.view, View::More);
        r.a.insert("hola");
        assert!(r.a.ui.focus.is_none());
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::Web(_))));
    }
    #[test]
    fn buscar_en_internet_desde_inicio() {
        let mut r = Rig::new();
        r.a.open(View::Home, true);
        r.go(1.1);
        r.a.insert("g");
        r.a.insert("atos");
        assert_eq!((r.a.shell.view, r.a.ui.focus), (View::More, Some(FieldId::Web)));
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::Web(_))));
        r.a.key(Key::Enter, false, false);
        assert_eq!(r.a.out.last(), Some(&Out::Web(Some("gatos".into()))));
        assert!(!r.a.is_open() && !r.a.out.contains(&Out::Focus(false)), "el teclado es del navegador");
    }
    #[test]
    fn la_bienvenida_espera_a_que_se_lea() {
        let mut r = Rig::new();
        r.a.s.config.welcomed = false;
        r.a.open(View::Welcome, false);
        r.go(1.1);
        r.a.pointer(Some(MID));
        r.a.pointer(None);
        r.go(9.0);
        r.go(10.0);
        assert!(r.a.is_open());
        r.click(id("hola-si", 0));
        assert!(r.a.s.config.welcomed && r.a.out.contains(&Out::Config));
        assert_eq!(r.a.shell.view, View::Home);
    }
    #[test]
    fn notificaciones() {
        let mut r = Rig::new();
        let n = r.a.s.notes.list[0].clone();
        r.a.news(News::Notes(NotificationEvent::Arrived(n.clone())));
        r.go(1.1);
        assert_eq!(r.a.live.0, Live::Notice(Notice::Toast(n.clone())));
        assert!(r.a.s.notes.fresh);
        r.click(id("aviso", 0));
        assert_eq!((r.a.shell.view, r.a.s.notes.fresh), (View::Notifications, false));
        // Apagarlas olvida todo, también lo dibujado, y lo que venga tarde no entra.
        r.a.out.clear();
        r.a.run(Cmd::Act(Action::SetConfig(Box::new(Config { notifications: false, ..r.a.s.config.clone() }))));
        assert!(r.a.s.notes.list.is_empty() && r.a.out.contains(&Out::Trim));
        r.a.news(News::Notes(NotificationEvent::List(vec![n])));
        assert!(r.a.s.notes.list.is_empty());
        assert!(!r.a.out.contains(&Out::AskAccess));
    }
    #[test]
    fn los_fps_solo_se_piden_con_un_clic() {
        let mut r = Rig::new();
        r.a.open(View::Stats, true);
        r.go(1.1);
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::Fps(_))));
        r.click(id("fps", 0));
        assert_eq!((r.a.s.fps.meter, r.a.out.last()), (Meter::Asking, Some(&Out::Fps(true))));
        r.a.news(News::Fps(FpsEvent::Declined));
        assert_eq!(r.a.s.fps.meter, Meter::Declined);
        r.go(1.2);
        r.click(id("fps", 0));
        r.a.news(News::Fps(FpsEvent::Running));
        r.a.news(News::Fps(FpsEvent::Sample(demo::playing().sample)));
        assert!(r.a.s.fps.game().is_some());
        r.go(1.3);
        r.click(id("fps", 0));
        assert_eq!(r.a.out.last(), Some(&Out::Fps(false)));
        r.a.news(News::Fps(FpsEvent::Sample(demo::playing().sample)));
        assert!(r.a.s.fps.game().is_none());
    }
    #[test]
    fn iconos_de_la_barra() {
        let mut r = Rig::new();
        r.a.open(View::More, true);
        r.go(1.1);
        r.click(id("fijar", View::Weather as u64));
        assert!(r.a.ui.full.is_some() && r.a.s.config.bar.len() == BAR_MAX, "ya están todos los que caben");
        r.click(id("fijar", View::Stats as u64));
        r.go(1.2);
        r.click(id("fijar", View::Weather as u64));
        assert!(r.a.s.config.bar.contains(&islet_core::Tab::Weather) && !r.a.s.config.bar.contains(&islet_core::Tab::Stats));
        r.go(1.3);
        assert!(r.a.ui.hits.iter().any(|h| h.id == id("ir", View::Weather as u64)));
    }
    #[test]
    fn el_primer_estado_no_es_novedad() {
        let mut r = Rig::new();
        r.a.event(Event::Audio(islet_core::AudioState { volume: 0.1, ..Default::default() }));
        r.a.event(Event::Agents(demo::state().0.base.agents));
        r.a.at_time(1.1);
        assert!(!matches!(r.a.live.0, Live::Notice(_)));
        r.a.event(Event::Audio(islet_core::AudioState { volume: 0.3, ..Default::default() }));
        r.a.at_time(1.2);
        assert_eq!(r.a.live.0, Live::Notice(Notice::Volume));
    }
    #[test]
    fn un_recordatorio_vencido_no_se_abre_solo() {
        let mut r = Rig::new();
        r.a.s.reminders = demo::state().0.base.reminders;
        r.a.s.reminders[0].fired = true;
        r.go(1.1);
        r.a.pointer(Some(MID));
        r.go(3.0);
        assert!(!r.a.is_open());
        r.click(id("aviso", 1));
        assert_eq!(r.a.out.last(), Some(&Out::Act(Action::RemoveReminder(1))));
        assert!(!r.a.is_open());
        // Responde el servicio y el puntero sigue encima: tampoco se abre, hasta que salga y vuelva.
        r.a.event(Event::Reminders(Vec::new()));
        r.go(3.05);
        r.go(5.0);
        assert!(!r.a.is_open());
        r.a.pointer(None);
        r.a.pointer(Some(MID));
        r.go(5.1);
        r.go(5.4);
        assert!(r.a.is_open());
    }
    #[test]
    fn un_aviso_que_caduca_bajo_el_puntero_no_abre() {
        let mut r = Rig::new();
        r.a.known.agents = true;
        r.a.event(Event::Agents(demo::state().0.agents.split_off(2)));
        r.go(1.1);
        assert!(r.a.has_buttons());
        r.a.pointer(Some(MID));
        r.go(5.2);
        r.go(8.0);
        assert!(!r.a.is_open() && r.a.live.0 == Live::Clock);
    }
    #[test]
    fn cruzar_la_isla_no_la_abre() {
        for speed in [150.0f32, 400.0, 1200.0] {
            let mut r = Rig::new();
            let (mut x, mut t) = (270.0, 1.0);
            while x < 430.0 {
                r.a.wake(t);
                r.a.pointer(Some((x, 26.0)));
                r.a.at_time(t);
                assert!(!r.a.is_open(), "a {speed} px/s");
                t += 0.008;
                x += speed * 0.008;
            }
        }
    }
    #[test]
    fn el_clic_que_iba_a_la_compacta_no_cambia_de_vista() {
        for x in [300.0, 350.0, 400.0] {
            let mut r = Rig::new();
            r.a.pointer(Some((x, 26.0)));
            r.go(1.25);
            r.go(1.3);
            assert!(r.a.is_open() && r.a.ui.at(x, 26.0).is_some());
            for _ in 0..2 {
                r.a.press(x, 26.0, false);
                r.a.release(x, 26.0);
            }
            r.go(1.4);
            assert_eq!((r.a.is_open(), r.a.shell.view), (true, View::Home), "{x}");
        }
    }
    #[test]
    fn al_moverse_las_pestanas_responden() {
        let mut r = Rig::new();
        r.a.pointer(Some(MID));
        r.go(1.25);
        r.go(1.3);
        let (x, y) = r.center(id("ir", View::Stats as u64));
        r.a.pointer(Some((x, y)));
        r.click(id("ir", View::Stats as u64));
        assert_eq!(r.a.shell.view, View::Stats);
    }
    #[test]
    fn doble_clic_para_abrir() {
        let mut r = Rig::new();
        r.a.s.config.open_on_hover = false;
        r.a.pointer(Some(MID));
        for _ in 0..2 {
            r.a.press(MID.0, MID.1, false);
            r.a.release(MID.0, MID.1);
            r.go(1.1);
        }
        assert_eq!((r.a.is_open(), r.a.shell.view), (true, View::Home));
    }
    #[test]
    fn la_rueda_no_abre_la_isla() {
        let mut r = Rig::new();
        r.a.s.audio.volume = 0.5;
        r.a.pointer(Some(MID));
        for i in 0..6 {
            r.a.wheel(MID.0, MID.1, 1.0);
            r.go(1.1 + 0.06 * i as f64);
        }
        r.go(9.0);
        assert!(!r.a.is_open());
        assert_eq!(r.a.s.audio.volume, 0.62);
        // Y si la rueda llega justo después de que se abrió sola, se cierra y cambia el volumen.
        let mut r = Rig::new();
        r.a.s.audio.volume = 0.5;
        r.a.pointer(Some(MID));
        r.go(1.25);
        r.go(1.4);
        assert!(r.a.is_open());
        r.a.wheel(MID.0, MID.1, 1.0);
        assert_eq!((r.a.is_open(), r.a.s.audio.volume), (false, 0.52));
    }
    #[test]
    fn subir_en_silencio_recupera_el_volumen() {
        let mut r = Rig::new();
        (r.a.s.audio.volume, r.a.s.audio.muted) = (0.62, true);
        r.a.wheel(MID.0, MID.1, -1.0);
        assert_eq!((r.a.s.audio.volume, r.a.s.audio.muted), (0.62, true));
        assert!(!r.a.out.iter().any(|o| matches!(o, Out::Act(Action::SetVolume(_)))));
        r.a.wheel(MID.0, MID.1, 1.0);
        assert_eq!((r.a.s.audio.volume, r.a.s.audio.muted), (0.64, false));
        // Elegir menos que lo guardado también quita el silencio.
        r.a.s.audio.muted = true;
        r.a.set_volume(0.3);
        assert_eq!((r.a.s.audio.volume, r.a.s.audio.muted), (0.3, false));
    }
    #[test]
    fn fracciones_de_rueda() {
        let mut r = Rig::new();
        r.a.s.audio.volume = 0.5;
        for _ in 0..40 {
            r.a.wheel(MID.0, MID.1, 0.2);
        }
        assert_eq!(r.a.s.audio.volume, 0.66);
        for _ in 0..10 {
            r.a.wheel(MID.0, MID.1, -0.2);
        }
        assert_eq!(r.a.s.audio.volume, 0.62);
    }
    #[test]
    fn clic_en_la_bandeja_cierra() {
        let mut r = Rig::new();
        r.a.tray();
        assert!(r.a.is_open());
        r.go(5.0);
        r.a.pointer(None);
        r.go(6.0);
        // Bajar el botón sobre la barra de tareas quita el foco; soltarlo es el clic.
        r.a.blur();
        r.go(6.1);
        assert!(!r.a.is_open());
        r.a.tray();
        assert!(!r.a.is_open());
        r.go(8.0);
        r.a.tray();
        assert!(r.a.is_open());
    }
    #[test]
    fn avisos_con_la_isla_abierta() {
        let mut r = Rig::new();
        r.a.known.agents = true;
        r.a.open(View::Media, true);
        r.go(1.1);
        let done = demo::state().0.agents.split_off(2);
        r.a.event(Event::Agents(done.clone()));
        r.go(1.2);
        assert!(r.a.ui.news && r.a.notice.is_none());
        r.a.close();
        r.go(1.3);
        assert_eq!(r.a.live.0, Live::Notice(Notice::Agent("c".into())));
        // Si se vio en su vista, no se repite.
        r.a.s.agents.clear();
        r.a.open(View::Media, true);
        r.a.event(Event::Agents(done));
        r.a.run(Cmd::Go(View::Agents));
        r.a.close();
        assert!(!r.a.ui.news && r.a.notice.is_none());
    }
    #[test]
    fn vaciar_pide_un_segundo_clic() {
        let mut r = Rig::new();
        r.a.open(View::Shelf, true);
        r.go(1.1);
        let key = id("e-vaciar", 0);
        let cleared = |r: &Rig| r.a.out.contains(&Out::Act(Action::ClearShelf));
        r.click(key);
        r.click(key);
        assert!(!cleared(&r), "un doble clic no cuenta");
        r.go(5.0);
        assert!(r.a.ui.asking.is_none());
        r.click(key);
        r.go(5.5);
        r.click(key);
        assert!(cleared(&r));
    }
    #[test]
    fn cortar_solo_borra_si_se_copio() {
        let mut r = Rig::new();
        r.a.open(View::Home, true);
        r.go(1.1);
        r.a.focus(FieldId::Todo);
        r.a.insert("leche");
        r.a.key(Key::All, true, false);
        r.a.key(Key::Cut, true, false);
        assert_eq!(r.a.out.last(), Some(&Out::Cut("leche".into())));
        assert_eq!(r.a.ui.text(FieldId::Todo), "leche");
        r.a.cut_done("leche");
        assert!(r.a.ui.text(FieldId::Todo).is_empty());
    }
    /// Con el teclado se llega a todo: también a lo que solo asoma con el puntero y a lo que está más abajo en la lista.
    #[test]
    fn el_teclado_llega_a_todo() {
        let mut r = Rig::new();
        r.a.s = demo::long().0;
        for (view, first, wanted) in [
            (View::Clipboard, id("clip", 9), vec![id("clip", 9) ^ 1, id("clip", 9) ^ 2, id("clip", 48), id("clip", 48) ^ 2]),
            (View::Shelf, id("archivo", 1), vec![id("archivo", 1) ^ 1, id("archivo", 1) ^ 2, id("archivo", 7) ^ 1]),
            (View::Home, id("pendiente", 0), vec![id("pendiente", 0) ^ 1, id("pendiente", 11), id("pendiente", 11) ^ 1]),
            (View::Timers, id("t-mas", 1), vec![id("t-quitar", 1), id("t-quitar", 28)]),
        ] {
            r.a.open(view, true);
            let mut t = r.now.t + 1.0;
            r.go(t);
            let mut seen = Vec::new();
            for _ in 0..120 {
                r.a.key(Key::Tab, false, false);
                if r.a.ui.focus.is_some() {
                    r.a.unfocus();
                }
                t += 0.05;
                r.go(t);
                r.go(t + 0.01);
                let f = r.a.ui.key_focus.unwrap();
                seen.push(f);
                // Lo enfocado se ve entero.
                let s = r.a.ui.stop(f).unwrap();
                if let Some(a) = s.area.map(|a| r.a.ui.areas[a]) {
                    assert!(s.rect.y >= a.rect.y - 1.0 && s.rect.bottom() <= a.rect.bottom() + 1.0, "{view:?} {s:?} {a:?}");
                }
            }
            assert!(seen.contains(&first), "{view:?}");
            for w in wanted {
                assert!(seen.contains(&w), "{view:?}: no se llega a {w}");
            }
            // Los botones de un elemento van justo detrás de él.
            if view == View::Shelf {
                let i = seen.iter().position(|i| *i == first).unwrap();
                assert_eq!(seen[i + 1..i + 4], [first ^ 2, first ^ 3, first ^ 1]);
            }
        }
    }
    #[test]
    fn suprimir_quita_lo_enfocado() {
        let mut r = Rig::new();
        r.a.open(View::Home, true);
        r.go(1.1);
        r.a.ui.key_focus = Some(id("pendiente", 2));
        r.a.key(Key::Delete, false, false);
        assert_eq!(r.a.s.config.todos.len(), 2);
        assert_eq!(r.a.ui.key_focus, Some(id("pendiente", 1)), "era el último: pasa al anterior");
        r.a.run(Cmd::Go(View::Clipboard));
        r.go(1.2);
        r.a.ui.key_focus = Some(id("clip", 9));
        r.a.key(Key::Delete, false, false);
        assert_eq!(r.a.out.last(), Some(&Out::Act(Action::RemoveClip(9))));
        assert!(r.a.ui.key_focus.is_some_and(|k| k != id("clip", 9)));
    }
    #[test]
    fn la_barra_de_la_lista_se_arrastra() {
        let mut r = Rig::new();
        r.a.s = demo::long().0;
        r.a.open(View::Agents, true);
        r.go(1.1);
        let bar = r.a.ui.hits.iter().find(|h| matches!(h.kind, Kind::Scroll(..))).unwrap().rect;
        let (x, y) = (bar.center().0, bar.y + 4.0);
        r.a.press(x, y, false);
        r.a.pointer(Some((x, y + 500.0)));
        let a = r.a.ui.areas[0];
        assert_eq!(r.a.ui.scrolls[&a.id].value, a.max);
        r.a.pointer(Some((x, y)));
        assert_eq!(r.a.ui.scrolls[&a.id].value, 0.0);
        r.a.release(x, y);
    }
    #[test]
    fn nombre_de_un_icono() {
        let mut r = Rig::new();
        r.a.open(View::Home, true);
        r.go(1.1);
        let p = r.center(id("ir", View::Clipboard as u64));
        r.a.pointer(Some(p));
        r.go(1.15);
        assert!(!r.a.ui.tip_on && r.a.next_logic() < 0.5);
        r.go(1.6);
        assert!(r.a.ui.tip_on);
        r.a.pointer(None);
        assert!(!r.a.ui.tip_on);
    }
    /// A los 40 días encendida, el reloj interno sigue distinguiendo centésimas.
    #[test]
    fn semanas_encendida() {
        let mut r = Rig::new();
        let t = 40.0 * 86_400.0;
        r.go(t);
        r.a.pointer(Some(MID));
        assert!((r.a.next_logic() - 0.12).abs() < 1e-3);
        r.go(t + 0.25);
        assert!(r.a.is_open());
        assert!((r.a.next_logic() - 0.12).abs() < 1e-3);
        r.a.focus(FieldId::Todo);
        r.go(t + 0.3);
        assert!((r.a.next_visual(&r.now) - 0.48).abs() < 0.01, "{}", r.a.next_visual(&r.now));
    }
    #[test]
    fn un_minuto_de_muestras() {
        let mut r = Rig::new();
        r.a.s.stats_history.clear();
        for i in 0..30 {
            r.a.wake(i as f64 * 5.0);
            r.a.event(Event::Stats(Default::default()));
        }
        assert_eq!((r.a.s.stats_history.len(), r.a.ui.stats_at.len()), (13, 13));
    }
    #[test]
    fn reposo_sin_cuadros() {
        let mut r = Rig::new();
        r.go(2.0);
        assert!(!r.a.dirty && !r.a.moving());
        // La próxima vez que hace falta dibujar es al cambiar el minuto.
        assert!(r.a.next_visual(&r.now) > 40.0);
        assert_eq!(r.a.next_logic(), f32::INFINITY);
        r.a.event(Event::Stats(Default::default()));
        assert!(!r.a.dirty);
    }
    #[test]
    fn historial_apagado_avisa_al_servicio() {
        let mut r = Rig::new();
        let c = Config { clipboard_history: false, ..r.a.s.config.clone() };
        r.a.run(Cmd::Act(Action::SetConfig(Box::new(c))));
        assert_eq!(r.a.out, vec![Out::Act(Action::SetClipboardHistory(false)), Out::Config]);
    }
    #[test]
    fn buscar_escribiendo() {
        let mut r = Rig::new();
        r.a.open(View::Clipboard, true);
        r.go(1.1);
        r.a.insert("f");
        r.a.insert("resnos");
        assert_eq!((r.a.ui.focus, r.a.ui.text(FieldId::Search)), (Some(FieldId::Search), "fresnos".into()));
        r.go(1.2);
        r.a.key(Key::Esc, false, false);
        assert!(r.a.is_open() && r.a.ui.text(FieldId::Search).is_empty());
        r.a.key(Key::Esc, false, false);
        assert!(!r.a.is_open());
    }

    // --- La ventana ---

    #[test]
    fn arrastrar_la_compacta_no_la_abre() {
        let mut r = Rig::new();
        r.hold(MID.0, MID.1);
        r.a.pointer(Some((MID.0 + 3.0, MID.1 + 2.0)));
        assert!(!r.said(Out::Grab), "un clic con temblor sigue siendo un clic");
        r.a.pointer(Some((MID.0 + 30.0, MID.1 + 40.0)));
        assert!(r.said(Out::Grab));
        // En la mano ya no importa por dónde vaya el puntero dentro de la ventana.
        r.a.pointer(None);
        r.go(3.0);
        assert!(!r.a.is_open());
        r.a.release(MID.0, MID.1);
        assert!(r.said(Out::LetGo { calm: false }) && !r.a.is_open());
        // Suelta bajo el puntero, espera a que salga y vuelva.
        r.a.pointer(Some(MID));
        r.go(5.0);
        assert!(!r.a.is_open());
        r.a.pointer(None);
        r.go(5.1);
        r.a.pointer(Some(MID));
        r.go(5.5);
        assert!(r.a.is_open());
    }
    #[test]
    fn perder_la_captura_suelta_la_isla_sin_lanzarla() {
        let mut r = Rig::new();
        r.hold(MID.0, MID.1);
        r.a.pointer(Some((MID.0, MID.1 + 40.0)));
        r.a.out.clear();
        r.a.cancel();
        assert!(r.said(Out::LetGo { calm: true }));
        r.a.release(MID.0, MID.1);
        assert!(r.a.out.is_empty() && !r.a.is_open());
    }
    #[test]
    fn fija_no_se_mueve_ni_se_ensancha() {
        let mut r = Rig::new();
        r.a.s.config.locked = true;
        r.go(1.1);
        assert!(!r.a.ui.hits.iter().any(|h| matches!(h.kind, Kind::Edge(..))));
        r.hold(MID.0, MID.1);
        r.a.pointer(Some((MID.0 + 12.0, MID.1)));
        assert!(!r.said(Out::Grab));
        r.a.release(MID.0 + 12.0, MID.1);
        assert!(r.a.is_open(), "sigue abriendo con un clic");
    }
    #[test]
    fn abierta_se_agarra_de_la_barra() {
        let mut r = Rig::new();
        r.a.open(View::Media, true);
        r.go(1.6);
        let at = (560.0, 34.0);
        assert!(r.a.ui.at(at.0, at.1).is_none() && r.a.shell.on_handle(at.0, at.1));
        r.hold(at.0, at.1);
        r.a.pointer(Some((at.0 + 8.0, at.1)));
        assert!(r.a.is_open());
        r.a.pointer(Some((at.0 + 8.0, at.1 + 40.0)));
        assert!(r.said(Out::Grab) && !r.a.is_open());
        // En el cuerpo no se agarra nada.
        let mut r = Rig::new();
        r.a.open(View::Media, true);
        r.go(1.6);
        r.hold(560.0, 100.0);
        r.a.pointer(Some((560.0, 200.0)));
        assert!(!r.said(Out::Grab));
    }
    #[test]
    fn escondida_en_su_tira() {
        let mut r = Rig::new();
        r.a.shortcut(Shortcut::Tuck);
        assert!(r.said(Out::Config) && r.a.s.config.tucked);
        let strip = |r: &mut Rig| {
            r.a.shell.reframe(crate::place::frame(&Default::default(), 8.0, (960.0, 8.0), r.a.s.config.tucked).1, false);
            r.go(r.now.t + 0.5);
            r.a.shell.settle();
            r.go(r.now.t + 0.1);
        };
        strip(&mut r);
        assert!(r.a.shell.silhouettes()[0].rect.h < 10.0);
        r.a.pointer(Some((350.0, 4.0)));
        r.go(9.0);
        assert!(!r.a.is_open(), "pasar por encima no la saca");
        // Un clic la saca, y no la abre.
        r.a.press(350.0, 4.0, false);
        r.a.release(350.0, 4.0);
        assert!(!r.a.s.config.tucked && !r.a.is_open() && r.said(Out::Config));
        // Jalarla también.
        r.a.tuck(true);
        strip(&mut r);
        r.hold(350.0, 4.0);
        r.a.pointer(Some((350.0, 10.0)));
        assert!(r.a.s.config.tucked);
        r.a.pointer(Some((350.0, 24.0)));
        assert!(!r.a.s.config.tucked);
        r.a.release(350.0, 24.0);
        assert!(!r.a.is_open());
        // Abrirla con el atajo la deja fuera.
        r.a.tuck(true);
        r.a.shortcut(Shortcut::Open);
        assert!(r.a.is_open() && !r.a.s.config.tucked);
    }
    #[test]
    fn el_ancho_se_jala_del_borde() {
        let mut r = Rig::new();
        let edge = |r: &Rig, side: f32| r.a.ui.hits.iter().find(|h| matches!(h.kind, Kind::Edge(s, _) if s == side)).unwrap().rect.center();
        let (x, y) = edge(&r, 1.0);
        r.hold(x, y);
        r.a.pointer(Some((x + 20.0, y)));
        r.go(1.2);
        assert_eq!((r.a.s.config.extra_width, r.said(Out::Config)), (40.0, false), "se guarda al soltar");
        r.a.release(x + 20.0, y);
        assert!(r.said(Out::Config) && !r.a.is_open());
        r.a.shell.settle();
        r.go(1.3);
        let (x, y) = edge(&r, -1.0);
        r.hold(x, y);
        r.a.pointer(Some((x + 500.0, y)));
        assert_eq!(r.a.s.config.extra_width, 0.0);
        r.a.release(x + 500.0, y);
        // Sin moverlo, el borde es un clic como cualquier otro.
        r.go(1.4);
        r.a.shell.settle();
        r.go(1.5);
        let (x, y) = edge(&r, 1.0);
        r.a.press(x, y, false);
        r.a.release(x, y);
        assert!(r.a.is_open());
    }
    #[test]
    fn cede_el_paso_y_vuelve() {
        let mut r = Rig::new();
        assert!(r.a.may_yield());
        r.a.give_way(300.0, 20.0);
        assert!(r.a.yielding() && !r.a.may_yield());
        r.go(1.05);
        assert_eq!(r.a.shell.fade.target, FAINT);
        r.a.passing(Some((420.0, 20.0)));
        r.a.passing(Some((500.0, 60.0)));
        assert!(!r.a.yielding() && !r.a.is_open());
        r.go(1.1);
        assert_eq!(r.a.shell.fade.target, 1.0);
        // Si se detiene encima, el rato que lleva quieto ya cuenta.
        r.a.give_way(340.0, 20.0);
        for i in 1..=5 {
            r.go(1.1 + i as f64 * 0.1);
            r.a.passing(Some((340.0, 20.0)));
        }
        assert!(!r.a.yielding());
        r.go(1.62);
        assert!(r.a.is_open());
        // Con botones que atender, no cede.
        let mut r = Rig::new();
        r.a.known.agents = true;
        r.a.event(Event::Agents(demo::state().0.agents.split_off(2)));
        r.go(1.1);
        assert!(!r.a.may_yield());
    }
    #[test]
    fn se_atenua_solo_en_reposo() {
        let mut r = Rig::new();
        r.a.s.config.rest_opacity = 40;
        r.go(1.1);
        assert_eq!(r.a.shell.fade.target, 0.4);
        r.a.pointer(Some(MID));
        r.go(1.12);
        assert_eq!(r.a.shell.fade.target, 1.0);
        r.a.pointer(None);
        r.a.say(Notice::Volume);
        r.go(1.14);
        assert_eq!(r.a.shell.fade.target, 1.0);
    }
    #[test]
    fn la_espera_al_abrir_se_elige() {
        for (ms, late, open) in [(0, 0.01, true), (800, 0.7, false), (800, 0.85, true)] {
            let mut r = Rig::new();
            r.a.s.config.open_delay = ms;
            r.a.pointer(Some(MID));
            r.go(1.0 + late);
            assert_eq!(r.a.is_open(), open, "{ms} ms a los {late} s");
        }
    }
    #[test]
    fn ordenar_la_barra() {
        let mut r = Rig::new();
        r.a.open(View::Home, true);
        r.go(1.6);
        let bar = r.a.s.config.bar.clone();
        let key = |t: islet_core::Tab| r.a.ui.hits.iter().find(|h| matches!(&h.kind, Kind::Sort { list: SortList::Bar, at, .. } if bar[*at] == t)).unwrap().id;
        let (first, third) = (key(bar[0]), key(bar[2]));
        let ((x, y), to) = (r.center(first), r.center(third).0);
        r.hold(x, y);
        r.a.pointer(Some((to + 3.0, y)));
        r.go(1.7);
        assert_eq!((r.a.s.config.bar[2], r.a.s.config.bar[0]), (bar[0], bar[1]));
        assert!(!r.said(Out::Config));
        r.a.release(to + 3.0, y);
        assert!(r.said(Out::Config) && r.a.shell.view == View::Home, "soltarla no abre su sección");
        // Fuera de la fila se queda en el extremo.
        r.go(1.8);
        let (x, y) = r.center(first);
        r.hold(x, y);
        for (i, to) in [-300.0f32, -300.0, -300.0].into_iter().enumerate() {
            r.a.pointer(Some((to, y)));
            r.go(1.9 + i as f64 * 0.1);
        }
        r.a.release(-300.0, y);
        assert_eq!(r.a.s.config.bar, bar);
    }
    #[test]
    fn grabar_un_atajo() {
        let mut r = Rig::new();
        let c = |s: &str| Chord::parse(s).unwrap();
        r.a.open(View::Settings, true);
        r.a.ui.section = crate::views::settings::Section::Keys;
        r.go(1.6);
        r.a.run(Cmd::Learn(Shortcut::Tuck));
        assert!(r.said(Out::Learning) && r.a.ui.learning == Some(Shortcut::Tuck));
        // Mal elegidos: se dice por qué y se sigue esperando.
        let a = b'A';
        r.a.learn(Chord::new(false, false, true, a), None);
        r.a.learn(Chord::new(true, false, false, b'C'), None);
        r.a.learn(c("Ctrl+Alt+E"), Some('€'));
        assert!(r.a.ui.refused.as_ref().unwrap().1.contains('€'));
        let taken = r.a.s.config.shortcuts.get(Shortcut::Open).unwrap();
        r.a.learn(taken, None);
        assert!(r.a.ui.refused.as_ref().unwrap().1.contains(shortcut_name(Shortcut::Open)));
        assert!(r.a.ui.learning.is_some() && r.a.s.config.shortcuts.get(Shortcut::Tuck).is_none());
        r.a.learn(c("Ctrl+Alt+H"), None);
        assert!(r.a.ui.learning.is_none() && r.a.ui.refused.is_none() && r.a.s.config.shortcuts.get(Shortcut::Tuck) == Some(c("Ctrl+Alt+H")));
        assert!(std::mem::take(&mut r.a.out).iter().filter(|o| matches!(o, Out::Learning | Out::Config)).count() == 2);
        // Esc no cambia nada; Supr lo quita.
        r.a.run(Cmd::Learn(Shortcut::Tuck));
        r.a.learn(Chord::new(false, false, false, 0x1B), None);
        assert!(r.a.is_open() && r.a.s.config.shortcuts.get(Shortcut::Tuck).is_some());
        r.a.run(Cmd::Learn(Shortcut::Tuck));
        r.a.learn(Chord::new(false, false, false, 0x2E), None);
        assert!(r.a.s.config.shortcuts.get(Shortcut::Tuck).is_none());
        // Cerrar la isla deja de esperar.
        r.a.run(Cmd::Learn(Shortcut::Record));
        r.a.close();
        assert!(r.a.ui.learning.is_none());
    }
    #[test]
    fn cada_atajo_hace_lo_suyo() {
        use crate::services_b::Order;
        let mut r = Rig::new();
        for (k, o) in [(Shortcut::Picker, Order::PickColor), (Shortcut::Region, Order::Region(islet_capture::Then::Edit)), (Shortcut::Record, Order::Region(islet_capture::Then::Record)), (Shortcut::ReadText, Order::Region(islet_capture::Then::Text)), (Shortcut::Screen, Order::Screen(islet_capture::Then::Edit))] {
            r.a.shortcut(k);
            assert!(r.said(Out::Extra(o)), "{k:?}");
        }
        r.a.shortcut(Shortcut::Command);
        assert!(r.a.is_open() && r.a.shell.view == View::Command);
        r.a.shortcut(Shortcut::Voice);
        // Apagada, enseña qué implica en vez de abrir el micrófono.
        assert!(r.a.shell.view == View::Settings && r.a.s.extra.asking == Some(crate::state_b::Module::Voice) && !r.said(Out::Extra(Order::Listen(true))));
    }
    #[test]
    fn deslizar_un_ajuste_guarda_al_soltar() {
        let mut r = Rig::new();
        r.a.open(View::Settings, true);
        r.a.ui.section = crate::views::settings::Section::Look;
        r.go(1.5);
        r.go(1.6);
        // Está debajo de la galería.
        let list = id("ajustes", crate::views::settings::Section::Look as u64);
        let row = r.a.ui.stops.iter().find(|h| matches!(h.kind, Kind::Slider(Slide::Knob(Knob::Size), _))).unwrap().clone();
        r.a.reveal(&row);
        assert!(r.a.ui.scrolls[&list].target > 0.0);
        (17..60).for_each(|t| r.go(t as f64 / 10.0));
        let h = r.a.ui.hits.iter().find(|h| matches!(h.kind, Kind::Slider(Slide::Knob(Knob::Size), _))).unwrap().clone();
        let Kind::Slider(_, track) = h.kind else { unreachable!() };
        let y = h.rect.center().1;
        r.hold(track.x, y);
        r.a.pointer(Some((track.right() + 40.0, y)));
        assert_eq!(r.a.s.config.size, 100, "cambiar el tamaño a medio arrastre movería la perilla de debajo");
        r.a.release(track.right() + 40.0, y);
        assert_eq!((r.a.s.config.size, r.said(Out::Config)), (130, true));
    }
    #[test]
    fn listas_de_programas() {
        let mut r = Rig::new();
        r.a.chosen(Choose::HideApp, vec![r"D:\Juegos\a.exe".into()]);
        r.a.chosen(Choose::HideApp, vec![r"d:\juegos\A.EXE".into()]);
        assert_eq!(r.a.s.config.hide_apps.len(), 1);
        r.a.chosen(Choose::Favorite, vec![r"D:\Juegos\a.exe".into()]);
        r.a.chosen(Choose::Favorite, Vec::new());
        assert_eq!(r.a.s.config.favorites.len(), 1);
        // Volver al centro es de este monitor nada más.
        r.a.s.screen = "uno".into();
        r.a.s.base.config.set_spot("uno", Some((0.1, 0.5)));
        r.a.s.base.config.set_spot("dos", Some((0.9, 0.5)));
        r.a.center();
        assert!(r.a.s.config.spot("uno").is_none() && r.a.s.config.spot("dos").is_some());
    }
}
