//! Avisos y actividades de esta parte en la isla compacta.
use super::{state::TimeTab, HubCmd, HubOut, Press};
use crate::{activity::{Lead, Live, Pill, Trail}, clock::{to_local, Now}, fmt, state::State, theme::Palette, ui::{Cmd, Look}, views::View};
use islet_control::Device;
use islet_gfx::{Color, Icon};
use islet_plan::{AlarmSpec, CalEvent, Cause, Phase, Status};
use islet_watch::{Finished, Layout};

#[derive(Clone, Debug, PartialEq)]
pub enum HubNotice {
    /// Brillo de una pantalla.
    Level(String),
    Caps(bool),
    Layout(Layout),
    Downloaded(Finished),
    JobDone(String),
    LowDevice(Device),
    InUse { camera: bool, who: String },
    Trouble(String),
    /// Debió sonar con la PC apagada o suspendida.
    Missed { label: String, at: u64 },
    Phase(Phase, Cause),
    Soon(CalEvent),
    NoteGone(u64),
    AlarmGone(AlarmSpec),
    /// Para cuándo quedó un recordatorio recién puesto.
    Set(String),
}
impl HubNotice {
    pub fn seconds(&self) -> f64 {
        match self {
            HubNotice::Level(_) => 1.4,
            HubNotice::Caps(_) | HubNotice::Layout(_) => 1.6,
            HubNotice::InUse { .. } | HubNotice::Set(_) => 3.0,
            HubNotice::JobDone(_) => 4.0,
            HubNotice::LowDevice(_) => 5.0,
            HubNotice::Trouble(_) | HubNotice::NoteGone(_) | HubNotice::AlarmGone(_) => 6.0,
            HubNotice::Downloaded(_) | HubNotice::Phase(..) => 8.0,
            HubNotice::Missed { .. } => 12.0,
            HubNotice::Soon(_) => 20.0,
        }
    }
    /// Responde a algo que el usuario acaba de hacer: se ve aunque haya otra cosa esperando.
    pub fn quick(&self) -> bool {
        matches!(self, HubNotice::Level(_) | HubNotice::Caps(_) | HubNotice::Layout(_) | HubNotice::Set(_))
    }
    pub fn has_buttons(&self) -> bool {
        matches!(self, HubNotice::Downloaded(_) | HubNotice::Missed { .. } | HubNotice::Phase(..) | HubNotice::Soon(_) | HubNotice::NoteGone(_) | HubNotice::AlarmGone(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HubLive {
    Alarm(u64),
    Pomodoro,
    Job(isize),
    Download(u64),
    Stopwatch,
    Soon,
    Quiet,
    /// Siempre en la burbuja.
    Call,
}
impl HubLive {
    /// Lo que falta para que cambie el segundo que enseña. None: no cuenta segundos, o está parado.
    pub fn next_second(&self, s: &State, now: &Now) -> Option<f32> {
        let h = &s.hub;
        // Lo que cuenta hacia atrás se redondea hacia arriba: cambia al llegar al segundo entero.
        let left = match self {
            HubLive::Pomodoro => h.pomodoro.filter(|p| matches!(p.status, Status::Running { .. }))?.left(now.inst).as_secs_f64().fract(),
            HubLive::Stopwatch => 1.0 - h.stopwatch.since.map(|_| h.stopwatch.elapsed(now.inst))?.as_secs_f64().fract(),
            HubLive::Call => 1.0 - (now.unix - h.call?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64()).rem_euclid(1.0),
            _ => return None,
        };
        Some(left as f32 + 0.004)
    }
}

/// Lo que no espera a nadie.
pub fn urgent(s: &State) -> Option<Live> {
    s.hub.ringing.first().map(|a| Live::Hub(HubLive::Alarm(a.id)))
}
/// Lo que está en marcha, de más a menos interesante.
pub fn working(s: &State) -> impl Iterator<Item = Live> {
    let h = &s.hub;
    [
        h.pomodoro.filter(|p| matches!(p.status, Status::Running { .. })).map(|_| HubLive::Pomodoro),
        h.jobs.iter().max_by_key(|j| j.since).map(|j| HubLive::Job(j.window)),
        h.downloads.iter().find(|d| !d.stalled).map(|d| HubLive::Download(d.id)),
        h.stopwatch.since.map(|_| HubLive::Stopwatch),
    ]
    .into_iter()
    .flatten()
    .map(Live::Hub)
}
pub fn soon(s: &State) -> Option<Live> {
    s.hub.soon.as_ref().map(|_| Live::Hub(HubLive::Soon))
}
pub fn quiet(s: &State) -> Option<Live> {
    s.hub.our_quiet().map(|_| Live::Hub(HubLive::Quiet))
}
pub fn call(s: &State) -> Option<Live> {
    s.hub.call.map(|_| Live::Hub(HubLive::Call))
}

pub fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Work => "Concentración",
        Phase::ShortBreak => "Descanso",
        Phase::LongBreak => "Descanso largo",
    }
}
pub fn phase_color(f: Phase, p: &Palette) -> Color {
    if f == Phase::Work { p.accent } else { p.good }
}
pub fn at_time(unix: u64, s: &State) -> String {
    fmt::time_full(&to_local(unix), s.config.clock_24h)
}
/// "Ya empezó", "En 8 min".
pub fn starts_in(e: &CalEvent, now: &Now) -> String {
    match now.left(e.start) {
        0 => "Ya empezó".into(),
        n => format!("En {} min", n.div_ceil(60)),
    }
}
pub fn call_time(s: &State, now: &Now) -> String {
    let since = s.hub.call.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
    match (now.unix - since).max(0.0) as u64 {
        n if n >= 3600 => format!("{}:{:02} h", n / 3600, n / 60 % 60),
        n => fmt::track(n),
    }
}
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..=999_999 => format!("{:.0} KB", (b / 1e3).ceil()),
        1_000_000..=999_999_999 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}
pub fn rate(speed: f64) -> String {
    let (n, unit) = fmt::speed(speed);
    format!("{n} {unit}")
}

type Base<'a> = &'a dyn Fn(String, View) -> Pill;
fn go(o: HubOut) -> Cmd {
    o.into()
}

/// En lo que hay que celebrar o atender, el personaje pone la cara; sin él, el icono.
fn face(s: &State, icon: Icon, c: Color) -> Lead {
    if s.config.style.buddy { Lead::Buddy { sky: None, tint: Some(c) } } else { Lead::Badge(icon, c) }
}

pub fn notice(n: &HubNotice, s: &State, now: &Now, p: &Palette, base: Base) -> Pill {
    match n {
        HubNotice::Level(id) => {
            let v = s.hub.screens.iter().flatten().find(|d| d.id == *id).map_or(0, |d| d.level);
            Pill { lead: Lead::Icon(Icon::Sun, p.text), title: String::new(), trail: Trail::Level(v as f32 / 100.0, v.to_string(), p.accent), ..base("brillo".into(), View::Control) }
        }
        HubNotice::Caps(on) => {
            let c = if *on { p.accent } else { p.text2 };
            Pill { lead: Lead::Icon(Icon::CapsOn, c), title: "Mayúsculas".into(), trail: Trail::Text(if *on { "Puestas" } else { "Quitadas" }.into(), c, false), ..base("mayusculas".into(), View::Home) }
        }
        HubNotice::Layout(l) => Pill { lead: Lead::Icon(Icon::Keyboard, p.text2), title: l.name.clone(), trail: Trail::Text(l.code.clone(), p.accent, true), ..base("idioma".into(), View::Home) },
        HubNotice::Downloaded(f) => Pill {
            lead: face(s, Icon::Download, p.good),
            title: "Descarga lista".into(),
            sub: format!("{} · {}", f.name, size(f.bytes)),
            trail: Trail::Buttons(vec![("Abrir carpeta", Look::Primary, Cmd::RevealFile(f.path.clone()))]),
            ..base(format!("descargado{}", f.name), View::Stats)
        },
        HubNotice::Set(when) => Pill { lead: Lead::Icon(Icon::Bell, p.accent), title: "Te aviso".into(), trail: Trail::Text(when.clone(), p.accent, true), ..base("puesto".into(), View::Timers) },
        HubNotice::JobDone(who) => Pill { lead: Lead::Icon(Icon::Check, p.good), title: who.clone(), trail: Trail::Text("Terminó".into(), p.good, false), ..base(format!("trabajo{who}"), View::Stats) },
        HubNotice::LowDevice(d) => {
            Pill { lead: Lead::Icon(Icon::Bluetooth, p.text2), title: d.name.clone(), trail: Trail::Battery(d.percent as f32 / 100.0, format!("{} %", d.percent), p.danger), ..base("bateria-aparato".into(), View::Control) }
        }
        HubNotice::InUse { camera, who } => {
            let (icon, c, what) = if *camera { (Icon::Video, p.good, "Usa la cámara") } else { (Icon::Mic, p.warn, "Usa el micrófono") };
            Pill { lead: Lead::Icon(icon, c), title: who.clone(), trail: Trail::Text(what.into(), c, false), ..base(format!("usa{camera}{who}"), View::Stats) }
        }
        HubNotice::Trouble(m) => Pill { lead: Lead::Badge(Icon::Control, p.warn), title: "No se pudo".into(), sub: m.clone(), ..base("no-se-pudo".into(), View::Control) },
        HubNotice::Missed { label, at } => Pill {
            lead: Lead::Badge(Icon::Alarm, p.warn),
            title: if label.is_empty() { "Se pasó una alarma".into() } else { label.clone() },
            sub: format!("Debió sonar: {}", fmt::when(*at, now.secs(), s.config.clock_24h)),
            trail: Trail::Buttons(vec![("Ver", Look::Soft, HubCmd::Time(TimeTab::Alarms).into())]),
            ..base(format!("perdida{at}"), View::Timers)
        },
        HubNotice::Phase(to, cause) => {
            let length = s.hub.pomodoro.map_or(0, |p| p.total.as_secs());
            let title = if *to == Phase::Work { "De vuelta a lo tuyo" } else { "Toca descansar" };
            // Con la PC dormida la fase nueva no arranca sola.
            let button = if *cause == Cause::FinishedAway { ("Empezar", Look::Primary, go(HubOut::Pomodoro(Press::Start))) } else { ("Saltar", Look::Soft, go(HubOut::Pomodoro(Press::Next))) };
            Pill { lead: face(s, Icon::Tomato, phase_color(*to, p)), title: title.into(), sub: format!("{} de {}", phase_name(*to), fmt::duration(length)), trail: Trail::Buttons(vec![button]), ..base(format!("fase{to:?}"), View::Timers) }
        }
        HubNotice::Soon(e) => {
            let sub = [starts_in(e, now), e.place.to_string()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
            let button = match &e.join {
                Some(j) => ("Unirse", Look::Primary, go(HubOut::Join(j.url.clone()))),
                None => ("Ver", Look::Soft, Cmd::Go(View::Calendar)),
            };
            Pill { lead: Lead::Badge(Icon::Calendar, p.accent), title: event_title(e), sub, trail: Trail::Buttons(vec![button]), ..base(format!("evento{}", e.id), View::Calendar) }
        }
        HubNotice::NoteGone(id) => Pill {
            lead: Lead::Badge(Icon::Trash, p.text2),
            title: "Nota borrada".into(),
            sub: "Todavía puedes recuperarla".into(),
            trail: Trail::Buttons(vec![("Deshacer", Look::Soft, HubCmd::Undo.into())]),
            ..base(format!("nota{id}"), View::Notes)
        },
        HubNotice::AlarmGone(a) => {
            let time = crate::views::clocks::clock(a.hour, a.minute, s);
            Pill {
                lead: Lead::Badge(Icon::Trash, p.text2),
                title: "Alarma quitada".into(),
                sub: if a.label.is_empty() { time.clone() } else { format!("{time} · {}", a.label) },
                trail: Trail::Buttons(vec![("Deshacer", Look::Soft, HubCmd::Undo.into())]),
                ..base(format!("alarma-quitada{time}{}", a.label), View::Timers)
            }
        }
    }
}
pub fn event_title(e: &CalEvent) -> String {
    if e.title.trim().is_empty() { "Evento sin título".into() } else { e.title.to_string() }
}

/// None: ya no está; se ve el reloj.
pub fn live(l: &HubLive, s: &State, now: &Now, p: &Palette, base: Base, clock: &Pill) -> Option<Pill> {
    let h = &s.hub;
    Some(match l {
        HubLive::Alarm(id) => {
            let a = h.ringing.iter().find(|a| a.id == *id)?;
            let time = at_time(now.secs(), s);
            Pill {
                lead: face(s, Icon::Alarm, p.accent),
                title: if a.spec.label.is_empty() { "Alarma".into() } else { a.spec.label.clone() },
                sub: time,
                trail: Trail::Buttons(vec![("+5 min", Look::Soft, HubCmd::AlarmLater(*id).into()), ("Parar", Look::Primary, HubCmd::AlarmDone(*id).into())]),
                ..base(format!("alarma{id}"), View::Timers)
            }
        }
        HubLive::Pomodoro => {
            let q = h.pomodoro?;
            let c = phase_color(q.phase, p);
            let left = q.left(now.inst).as_secs_f64().ceil() as u64;
            Pill { lead: Lead::Dial(1.0 - q.progress(now.inst), Icon::Tomato, c), title: phase_name(q.phase).into(), title_color: p.text2, trail: Trail::Text(fmt::countdown(left), c, true), ..base(format!("pomodoro{:?}", q.phase), View::Timers) }
        }
        HubLive::Job(w) => {
            let j = h.jobs.iter().find(|j| j.window == *w)?;
            Pill { lead: Lead::Dial(j.percent as f32 / 100.0, Icon::Chart, p.accent), title: j.program.clone(), trail: Trail::Text(format!("{} %", j.percent), p.accent, true), ..base(format!("trabajo{w}"), View::Stats) }
        }
        HubLive::Download(id) => {
            let d = h.downloads.iter().find(|d| d.id == *id)?;
            let n = h.downloads.len();
            let title = if n > 1 { format!("{n} descargas") } else { d.name.clone().unwrap_or_else(|| "Descargando".into()) };
            let speed: f64 = h.downloads.iter().map(|d| d.speed).sum();
            Pill { lead: Lead::Icon(Icon::Download, p.accent), title, trail: Trail::Text(rate(speed), p.accent, true), ..base(format!("descarga{id}"), View::Stats) }
        }
        HubLive::Stopwatch => {
            Pill { lead: Lead::Icon(Icon::Stopwatch, p.accent), title: "Cronómetro".into(), title_color: p.text2, trail: Trail::Text(fmt::countdown(h.stopwatch.elapsed(now.inst).as_secs()), p.accent, true), ..base("cronometro".into(), View::Timers) }
        }
        HubLive::Soon => {
            let e = h.soon.as_ref()?;
            Pill { lead: Lead::Icon(Icon::Calendar, p.accent), title: event_title(e), trail: Trail::Text(starts_in(e, now), p.accent, false), ..base(format!("pronto{}", e.id), View::Calendar) }
        }
        HubLive::Quiet => {
            let left = h.our_quiet()?.until.map(|t| t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| now.left(d.as_secs())));
            let title = left.map_or(String::new(), |n| fmt::duration(n.div_ceil(60) * 60));
            Pill { key: "no-molestar".into(), lead: Lead::Icon(Icon::Moon, p.accent), title, view: View::Control, ..clock.clone() }
        }
        HubLive::Call => Pill { lead: Lead::Call(call_time(s, now), p.good), title: "Llamada".into(), go: Some(go(HubOut::Discord)), ..base("llamada".into(), View::Sound) },
    })
}
