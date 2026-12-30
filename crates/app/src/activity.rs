//! Qué muestra la isla compacta: elegir la actividad en vivo y describirla (`Pill`). Lógica pura.
use crate::{clock::Now, fmt, hub::activity::{self as hub, HubLive, HubNotice}, state::{End, State}, theme::Palette, ui::{Cmd, Look}, views::View};
use islet_convert::JobId;
use islet_core::{Action, Agent, AgentStatus, ClipContent, ClipItem, Pixels, Reminder};
use islet_live::notifications::Notification;
use islet_weather::Condition;
use islet_gfx::{Color, Icon};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Agent(String),
    Charging(bool),
    LowBattery,
    Copied(String),
    Volume,
    /// Terminó una conversión.
    Converted(JobId),
    /// Llegó una notificación de Windows. Guarda la propia: puede irse de la lista antes que el aviso.
    Toast(Arc<Notification>),
    NoBrowser,
    /// La configuración no se pudo escribir; se sigue intentando.
    Unsaved,
    Extra(crate::activity_b::Told),
    Hub(HubNotice),
    /// Algo de los widgets no se pudo hacer.
    Widgets(String),
}
impl Notice {
    pub fn seconds(&self) -> f64 {
        match self {
            Notice::Volume => 1.4,
            Notice::Hub(n) => n.seconds(),
            Notice::Copied(_) => 1.6,
            Notice::Converted(_) | Notice::Toast(_) => 6.0,
            Notice::Extra(t) => t.seconds(),
            _ => 4.0,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    Due(u64),
    Notice(Notice),
    Agent(String),
    Convert(JobId),
    Timer(u64),
    /// Hay un juego delante y se están midiendo sus FPS.
    Fps,
    Music,
    Mic,
    /// Con el micrófono abierto para una orden.
    Voice,
    Recording,
    Hub(HubLive),
    Clock,
}

/// La actividad principal y la de la burbuja. `notice`: aviso temporal vigente.
pub fn pick(s: &State, notice: Option<&Notice>) -> (Live, Option<Live>) {
    let mut v = Vec::with_capacity(6);
    if s.extra.voice.ear != crate::state_b::Ear::Idle {
        v.push(Live::Voice);
    }
    // Lo que el usuario acaba de hacer (volumen, copiar) se ve aunque haya un recordatorio esperando.
    if let Some(n) = notice.filter(|n| matches!(n, Notice::Volume | Notice::Copied(_)) || matches!(n, Notice::Hub(h) if h.quick())) {
        v.push(Live::Notice(n.clone()));
    }
    v.extend(hub::urgent(s));
    v.extend(s.reminders.iter().filter(|r| r.fired).map(|r| Live::Due(r.id)).next());
    if let (Some(n), true) = (notice, v.is_empty()) {
        v.push(Live::Notice(n.clone()));
    }
    if s.extra.recording.is_some() {
        v.push(Live::Recording);
    }
    let told = match notice {
        Some(Notice::Agent(id)) => Some(id),
        _ => None,
    };
    v.extend(s.agents.iter().find(|a| a.status == AgentStatus::Needs && Some(&a.id) != told).map(|a| Live::Agent(a.id.clone())));
    // La más vieja: es la que está avanzando.
    v.extend(s.convert.active().last().map(|j| Live::Convert(j.id)));
    v.extend(s.reminders.iter().filter(|r| r.is_timer && !r.fired).min_by_key(|r| r.due).map(|r| Live::Timer(r.id)));
    v.extend(hub::working(s));
    if s.fps.game().is_some() {
        v.push(Live::Fps);
    }
    v.extend(hub::soon(s));
    if s.media.as_ref().is_some_and(|m| m.playing) {
        v.push(Live::Music);
    }
    if s.audio.mic_in_use && !s.audio.mic_muted {
        v.push(Live::Mic);
    }
    v.extend(hub::quiet(s));
    let mut it = v.into_iter();
    // Una llamada siempre va en la burbuja: es la que se quiere tener a la mano.
    let call = hub::call(s);
    match it.next() {
        // Y antes que ella, el punto rojo: grabando se ve siempre, aunque suene una alarma a media llamada.
        Some(main) if s.extra.recording.is_some() && main != Live::Recording => (main, Some(Live::Recording)),
        Some(main) => (main, call.or(it.next())),
        None => (Live::Clock, call),
    }
}

/// Avisos que nacen de comparar el estado anterior con el nuevo.
pub fn battery_notice(old: Option<islet_core::Battery>, new: Option<islet_core::Battery>) -> Option<Notice> {
    let (o, n) = (old?, new?);
    if o.charging != n.charging {
        return Some(Notice::Charging(n.charging));
    }
    let crossed = |p: u8| o.percent > p && n.percent <= p;
    (!n.charging && (crossed(20) || crossed(10))).then_some(Notice::LowBattery)
}
pub fn agent_notice(old: &[Agent], new: &[Agent]) -> Option<Notice> {
    new.iter()
        .find(|a| a.status != AgentStatus::Working && old.iter().find(|o| o.id == a.id).is_none_or(|o| o.status != a.status))
        .map(|a| Notice::Agent(a.id.clone()))
}
pub fn copied_notice(old: &[ClipItem], new: &[ClipItem]) -> Option<Notice> {
    let newest = new.iter().max_by_key(|c| c.at)?;
    let last = old.iter().map(|c| c.at).max();
    last.is_none_or(|t| newest.at > t).then(|| Notice::Copied(kind_name(&newest.content)))
}
/// Nunca el contenido: la isla compacta está siempre a la vista.
pub fn kind_name(c: &ClipContent) -> String {
    match c {
        ClipContent::Text(_) => "Texto".into(),
        ClipContent::Link(_) => "Enlace".into(),
        ClipContent::Image(_) => "Imagen".into(),
        ClipContent::Files(f) => fmt::count(f.len(), "archivo", "archivos"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    None,
    Icon(Icon, Color),
    /// Icono dentro de un círculo teñido, para los avisos altos.
    Badge(Icon, Color),
    Art(Option<Arc<Pixels>>, Color),
    /// Fracción que falta.
    Ring(f32, Color),
    /// Lo que lleva hecho una conversión.
    Progress(f32, Color),
    Sky(Condition, bool),
    /// Icono de un programa.
    App(Option<Arc<Pixels>>, Color),
    Swatch(Color),
    /// Lo que lleva hecho algo, con su icono en la burbuja.
    Dial(f32, Icon, Color),
    /// Lo que dura una llamada.
    Call(String, Color),
    /// El personaje: en reposo con el cielo al lado, y en los avisos altos sobre un círculo teñido.
    Buddy { sky: Option<(Condition, bool)>, tint: Option<Color> },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Trail {
    None,
    /// `true`: números que cambian, en negrita y de ancho fijo.
    Text(String, Color, bool),
    Bars(Color),
    /// El personaje, bailando en lugar de las barras.
    Buddy,
    Level(f32, String, Color),
    Battery(f32, String, Color),
    Buttons(Vec<(&'static str, Look, Cmd)>),
}
/// Descripción de la isla compacta, ya sin referencias al estado: así la saliente se puede desvanecer.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    /// Al cambiar, el contenido hace una transición.
    pub key: String,
    pub lead: Lead,
    pub title: String,
    /// El título puede ocupar más de lo normal.
    pub long: bool,
    pub title_color: Color,
    pub sub: String,
    pub trail: Trail,
    pub view: View,
    /// Lo que hace el clic en la burbuja. None: abrir `view`.
    pub go: Option<Cmd>,
}
impl Pill {
    pub fn tall(&self) -> bool {
        !self.sub.is_empty()
    }
}

pub fn status_color(p: &Palette, s: AgentStatus) -> Color {
    match s {
        AgentStatus::Needs => p.warn,
        AgentStatus::Working => p.accent,
        AgentStatus::Done => p.good,
    }
}
pub fn remaining(r: &Reminder, now: &Now) -> f32 {
    if r.total_secs == 0 { 0.0 } else { ((r.due as f64 - now.unix) / r.total_secs as f64).clamp(0.0, 1.0) as f32 }
}
fn due_text(r: &Reminder) -> (String, String) {
    let sub = if r.is_timer { format!("Terminó la cuenta de {}", fmt::duration(r.total_secs)) } else { "Recordatorio".into() };
    match (r.text.is_empty(), r.is_timer) {
        (false, _) => (r.text.clone(), sub),
        (true, true) => ("Se acabó el tiempo".into(), sub),
        _ => ("Recordatorio".into(), "Es la hora que marcaste".into()),
    }
}

pub fn pill(live: &Live, s: &State, now: &Now, p: &Palette) -> Pill {
    // En reposo, lo que el usuario eligió. A la derecha, la hora; sin ella, la batería o lo último que quede.
    let c = &s.config;
    let sky = s.sky.forecast.as_ref().filter(|f| c.weather_in_clock && !f.is_stale(now.secs() as i64));
    let battery = s.battery.filter(|_| c.rest_battery).map(|b| (b.percent as f32 / 100.0, format!("{} %", b.percent), if b.charging { p.good } else if b.percent <= 20 { p.danger } else { p.text2 }));
    let mut words: Vec<String> = sky.iter().map(|f| c.units.short(f.current.temp)).collect();
    words.extend(c.rest_date.then(|| fmt::short_date(&now.local)));
    let time = c.shows_time() || (words.is_empty() && battery.is_none());
    let trail = match battery {
        Some((_, text, _)) if time => {
            words.push(text);
            None
        }
        Some((v, text, col)) => Some(Trail::Battery(v, text, col)),
        None => None,
    };
    let trail = if time { Trail::Text(fmt::clock(&now.local, c), p.text, true) } else { trail.unwrap_or_else(|| Trail::Text(words.pop().unwrap_or_default(), p.text, true)) };
    let sky = sky.map(|f| (f.current.condition, f.current.is_day));
    let buddy = c.style.buddy;
    let lead = if buddy { Lead::Buddy { sky, tint: None } } else { sky.map_or(Lead::None, |(w, day)| Lead::Sky(w, day)) };
    let badge = |icon, c| if buddy { Lead::Buddy { sky: None, tint: Some(c) } } else { Lead::Badge(icon, c) };
    let clock = Pill { key: "reloj".into(), lead, title: words.join("  ·  "), long: false, title_color: p.text2, sub: String::new(), trail, view: View::Home, go: None };
    let base = |key: String, view| Pill { key, title_color: p.text, trail: Trail::None, view, ..clock.clone() };
    match live {
        Live::Due(id) => {
            let Some(r) = s.reminders.iter().find(|r| r.id == *id) else { return clock };
            let (title, sub) = due_text(r);
            let snooze = Cmd::Act(Action::Snooze { id: *id, secs: 300 });
            Pill {
                lead: Lead::Badge(if r.is_timer { Icon::Timer } else { Icon::Bell }, p.accent),
                title,
                sub,
                trail: Trail::Buttons(vec![("+5 min", Look::Soft, snooze), ("Listo", Look::Primary, Cmd::Act(Action::RemoveReminder(*id)))]),
                ..base(format!("vence{id}"), View::Timers)
            }
        }
        Live::Agent(id) => {
            let Some(a) = s.agents.iter().find(|a| a.id == *id) else { return clock };
            Pill { lead: Lead::Icon(Icon::Agents, p.warn), title: a.title.clone(), trail: Trail::Text("Te espera".into(), p.warn, false), ..base(format!("agente{id}"), View::Agents) }
        }
        Live::Convert(id) => {
            let Some(j) = s.convert.job(*id) else { return clock };
            Pill { lead: Lead::Progress(j.fraction, p.accent), title: j.doing(), trail: Trail::Text(j.percent(), p.accent, true), ..base(format!("convierte{}", id.0), View::Convert) }
        }
        Live::Fps => {
            let Some(g) = s.fps.game() else { return clock };
            let low = g.rate.low_1.map_or(String::new(), |l| format!("1 % bajo: {}", l.round() as u32));
            Pill { lead: Lead::Icon(Icon::Gamepad, p.accent), title: if low.is_empty() { "En juego".into() } else { low }, title_color: p.text2, trail: Trail::Text(format!("{} FPS", g.rate.fps.round() as u32), p.text, true), ..base("fps".into(), View::Stats) }
        }
        Live::Timer(id) => {
            let Some(r) = s.reminders.iter().find(|r| r.id == *id) else { return clock };
            let title = if r.text.is_empty() { fmt::duration(r.total_secs) } else { r.text.clone() };
            Pill {
                lead: Lead::Ring(remaining(r, now), p.accent),
                title,
                title_color: if r.text.is_empty() { p.text2 } else { p.text },
                trail: Trail::Text(fmt::countdown(now.left(r.due)), p.accent, true),
                ..base(format!("cuenta{id}"), View::Timers)
            }
        }
        Live::Music => {
            let Some(m) = &s.media else { return clock };
            let c = p.cover(m.accent);
            let sung = crate::activity_b::sung(s, m, now);
            let trail = if buddy { Trail::Buddy } else { Trail::Bars(c) };
            Pill { lead: Lead::Art(m.art.clone(), c), long: sung.is_some(), title: sung.unwrap_or_else(|| m.title.clone()), trail, ..base("musica".into(), View::Media) }
        }
        Live::Mic => Pill { key: "micro".into(), lead: Lead::Icon(Icon::Mic, p.warn), title: s.hub.listener().unwrap_or_default().to_owned(), view: View::Sound, ..clock },
        Live::Voice => crate::activity_b::voice(s, p, buddy, base(String::new(), View::Home)),
        Live::Recording => crate::activity_b::recording(s, p, base(String::new(), View::Capture)),
        Live::Hub(l) => hub::live(l, s, now, p, &base, &clock).unwrap_or(clock),
        Live::Clock => clock,
        Live::Notice(n) => match n {
            Notice::Hub(n) => hub::notice(n, s, now, p, &base),
            Notice::Agent(id) => {
                let Some(a) = s.agents.iter().find(|a| a.id == *id) else { return clock };
                let c = status_color(p, a.status);
                let (icon, what) = if a.status == AgentStatus::Done { (Icon::Check, "Terminó") } else { (Icon::Agents, "Necesita tu permiso") };
                let sub = if a.detail.is_empty() { what.to_owned() } else { a.detail.clone() };
                Pill { lead: Lead::Badge(icon, c), title: a.title.clone(), sub, trail: Trail::Buttons(vec![("Ver", Look::Soft, Cmd::Go(View::Agents))]), ..base(format!("aviso-agente{id}{what}"), View::Agents) }
            }
            Notice::Charging(on) => {
                let Some(b) = s.battery else { return clock };
                let c = if *on { p.good } else { p.text2 };
                Pill {
                    lead: Lead::Icon(if *on { Icon::Bolt } else { Icon::Power }, c),
                    title: if *on { "Cargando" } else { "Con batería" }.into(),
                    trail: Trail::Battery(b.percent as f32 / 100.0, format!("{} %", b.percent), c),
                    ..base(format!("carga{on}"), View::Home)
                }
            }
            Notice::LowBattery => {
                let Some(b) = s.battery else { return clock };
                Pill {
                    lead: if buddy { Lead::Buddy { sky: None, tint: None } } else { Lead::None },
                    title: "Batería baja".into(),
                    trail: Trail::Battery(b.percent as f32 / 100.0, format!("{} %", b.percent), p.danger),
                    ..base("bateria".into(), View::Home)
                }
            }
            Notice::Copied(kind) => {
                Pill { lead: Lead::Icon(Icon::Check, p.accent), title: "Copiado".into(), trail: Trail::Text(kind.clone(), p.text2, false), ..base("copiado".into(), View::Clipboard) }
            }
            Notice::Converted(id) => {
                let Some(j) = s.convert.job(*id) else { return clock };
                let outs = j.outcome.as_ref().map(|o| o.outputs.as_slice()).unwrap_or_default();
                let (icon, c, title) = match j.end() {
                    Some(End::Good) => (Icon::Check, p.good, "Listo"),
                    Some(End::Partial) => (Icon::Convert, p.warn, "Terminó, con errores"),
                    _ => (Icon::Close, p.danger, "No se pudo convertir"),
                };
                // Un resultado se abre; varios se miran juntos.
                let button = match (outs, j.end()) {
                    ([one], Some(End::Good)) => ("Abrir", Look::Primary, Cmd::OpenFile(one.clone())),
                    ([first, ..], Some(End::Good)) => ("Mostrar", Look::Primary, Cmd::RevealFile(first.clone())),
                    _ => ("Ver", Look::Soft, Cmd::Go(View::Convert)),
                };
                let sub = if j.end() == Some(End::Bad) { j.detail() } else { j.title() };
                Pill { lead: badge(icon, c), title: title.into(), sub, trail: Trail::Buttons(vec![button]), ..base(format!("convertido{}", id.0), View::Convert) }
            }
            Notice::Toast(n) => {
                let app = if n.app.is_empty() { "Notificación".to_owned() } else { n.app.clone() };
                let text = [n.title.as_str(), n.body.as_str()].into_iter().map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(": ");
                let sub = if s.config.notifications_content && !text.is_empty() { text.replace(['\n', '\r'], " ") } else { "Notificación nueva".into() };
                Pill { lead: Lead::App(n.icon.clone(), p.accent), title: app, sub, trail: Trail::Buttons(vec![("Ver", Look::Soft, Cmd::Go(View::Notifications))]), ..base(format!("notificacion{}", n.id), View::Notifications) }
            }
            Notice::NoBrowser => {
                Pill { lead: Lead::Icon(Icon::Globe, p.warn), title: "El navegador no abrió".into(), ..base("sin-navegador".into(), View::More) }
            }
            Notice::Unsaved => {
                Pill { lead: Lead::Icon(Icon::Settings, p.warn), title: "No se pudo guardar".into(), trail: Trail::Text("Reintentando".into(), p.text2, false), ..base("sin-guardar".into(), View::Settings) }
            }
            Notice::Extra(t) => crate::activity_b::told(t, p, &badge, buddy, base(String::new(), View::Home)),
            Notice::Widgets(text) => {
                Pill { lead: Lead::Badge(Icon::Grid, p.warn), title: "Widgets".into(), sub: text.clone(), trail: Trail::Buttons(vec![("Ver", Look::Soft, Cmd::Go(View::Widgets))]), ..base("widgets".into(), View::Widgets) }
            }
            Notice::Volume => {
                let off = s.audio.muted || s.audio.volume <= 0.0;
                let v = if s.audio.muted { 0.0 } else { s.audio.volume };
                Pill {
                    lead: Lead::Icon(if off { Icon::SpeakerOff } else { Icon::Speaker }, p.text),
                    title: String::new(),
                    trail: Trail::Level(v, fmt::percent(v).to_string(), p.accent),
                    ..base("volumen".into(), View::Sound)
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, theme::palette};
    use islet_core::{Battery, Config, MediaState, Theme};

    fn rem(id: u64, due: u64, timer: bool, fired: bool) -> Reminder {
        Reminder { id, text: String::new(), due, is_timer: timer, total_secs: 600, fired }
    }
    #[test]
    fn prioridades() {
        let mut s = State::default();
        assert_eq!(pick(&s, None), (Live::Clock, None));
        s.audio.mic_in_use = true;
        s.media = Some(MediaState { playing: true, ..Default::default() });
        assert_eq!(pick(&s, None), (Live::Music, Some(Live::Mic)));
        s.reminders = vec![rem(2, 900, true, false), rem(1, 500, true, false), rem(3, 100, false, false)];
        assert_eq!(pick(&s, None), (Live::Timer(1), Some(Live::Music)));
        s.agents = vec![Agent { id: "a".into(), title: "T".into(), detail: String::new(), project: String::new(), status: AgentStatus::Needs, updated: 1 }];
        assert_eq!(pick(&s, None).0, Live::Agent("a".into()));
        // El aviso de un agente no se repite en la burbuja.
        assert_eq!(pick(&s, Some(&Notice::Agent("a".into()))).1, Some(Live::Timer(1)));
        s.reminders[2].fired = true;
        assert_eq!(pick(&s, Some(&Notice::Charging(true))).0, Live::Due(3));
        assert_eq!(pick(&s, Some(&Notice::Volume)), (Live::Notice(Notice::Volume), Some(Live::Due(3))));
        s.media.as_mut().unwrap().playing = false;
        s.audio.mic_muted = true;
        s.reminders.clear();
        s.agents.clear();
        assert_eq!(pick(&s, None).0, Live::Clock);
    }
    #[test]
    fn avisos_por_cambios() {
        let b = |percent, charging| Some(Battery { percent, charging, minutes_left: None });
        assert_eq!(battery_notice(None, b(50, true)), None);
        assert_eq!(battery_notice(b(50, false), b(50, true)), Some(Notice::Charging(true)));
        assert_eq!(battery_notice(b(21, false), b(20, false)), Some(Notice::LowBattery));
        assert_eq!(battery_notice(b(20, false), b(19, false)), None);
        assert_eq!(battery_notice(b(21, true), b(20, true)), None);
        let a = |st| vec![Agent { id: "a".into(), title: String::new(), detail: String::new(), project: String::new(), status: st, updated: 1 }];
        assert_eq!(agent_notice(&a(AgentStatus::Working), &a(AgentStatus::Needs)), Some(Notice::Agent("a".into())));
        assert_eq!(agent_notice(&a(AgentStatus::Needs), &a(AgentStatus::Needs)), None);
        assert_eq!(agent_notice(&[], &a(AgentStatus::Working)), None);
    }
    #[test]
    fn una_notificacion_no_se_revela_sin_permiso() {
        let (mut s, now) = demo::state();
        let n = s.notes.list[0].clone();
        let text = |s: &State| {
            let q = pill(&Live::Notice(Notice::Toast(n.clone())), s, &now, &palette(Theme::Ink));
            q.title + &q.sub
        };
        assert!(!s.config.notifications_content && !Config::default().notifications_content);
        assert!(text(&s).contains(&n.app) && !text(&s).contains(&n.title) && !text(&s).contains(&n.body));
        s.config.notifications_content = true;
        assert!(text(&s).contains(&n.title));
    }
    #[test]
    fn conversiones_y_juego() {
        let (mut s, _) = demo::state();
        s.convert.jobs = demo::jobs();
        s.agents.clear();
        assert!(matches!(pick(&s, None).0, Live::Convert(_)));
        s.convert.jobs.retain(|j| j.outcome.is_some());
        s.reminders.clear();
        s.fps = demo::playing();
        assert_eq!(pick(&s, None), (Live::Fps, Some(Live::Music)));
        s.fps.meter = crate::state::Meter::Off;
        assert_eq!(pick(&s, None).0, Live::Music);
    }
    #[test]
    fn el_reposo_ensena_lo_elegido() {
        let (mut s, now) = demo::state();
        let show = |s: &State| {
            let q = pill(&Live::Clock, s, &now, &palette(Theme::Ink));
            let t = match &q.trail {
                Trail::Text(t, ..) | Trail::Battery(_, t, _) => t.clone(),
                _ => String::new(),
            };
            (q.title, t)
        };
        assert_eq!(show(&s), ("14°  ·  mar 29 dic".into(), "14:32".into()));
        s.config.rest_battery = true;
        assert_eq!(show(&s), ("14°  ·  mar 29 dic  ·  82 %".into(), "14:32".into()));
        s.config.rest_time = false;
        assert_eq!(show(&s), ("14°  ·  mar 29 dic".into(), "82 %".into()));
        (s.config.rest_date, s.config.rest_battery, s.config.weather_in_clock) = (false, false, false);
        assert_eq!(show(&s), (String::new(), "14:32".into()), "nunca vacía");
        (s.config.rest_date, s.config.rest_time) = (true, false);
        assert_eq!(show(&s), (String::new(), "mar 29 dic".into()));
        s.config.rest_date = false;
        // Lo elegido no está disponible: una PC sin batería.
        (s.config.rest_battery, s.battery) = (true, None);
        assert_eq!(show(&s).1, "14:32");
        s.config.clock_seconds = true;
        assert_eq!(show(&s).1, "14:32:08");
    }
    #[test]
    fn lo_copiado_no_se_revela() {
        let (s, now) = demo::state();
        for c in &s.clips {
            let n = Notice::Copied(kind_name(&c.content));
            let q = pill(&Live::Notice(n), &s, &now, &palette(Theme::Ink));
            if let ClipContent::Text(t) | ClipContent::Link(t) = &c.content {
                assert!(!format!("{q:?}").contains(t.as_str()));
            }
        }
        assert_eq!(copied_notice(&s.clips, &s.clips), None);
        assert!(copied_notice(&[], &s.clips).is_some());
    }
}
