//! Calendario: lo que viene, junto con los recordatorios, y de qué calendarios sale.
use crate::{clock::{to_local, Now}, fmt, hub::{activity::{at_time, event_title}, state::Area, HubCmd, HubOut}, os::Choose, state::State, ui::{id, Cmd, Cx, Look, RADIUS}, views::timers};
use islet_core::Reminder;
use islet_gfx::{Icon, Rect, Weight};
use islet_plan::{CalEvent, CalendarSource, SourceStatus};

const ROW: f32 = 44.0;
const GAP: f32 = 6.0;
const DAY: f32 = 24.0;

/// Qué se envía y a quién, antes de poner un enlace.
pub const PRIVACY: &str = "El enlace es como una contraseña: quien lo tenga puede leer tu calendario. Islet lo cifra con tu usuario de Windows, no lo vuelve a mostrar y lo saca de su historial del portapapeles. Mientras esté aquí, se lo pide cada 15 minutos al servidor que lo publica, y a nadie más. Un archivo .ics no usa internet.";

pub fn height(s: &State) -> f32 {
    let n = s.hub.calendar.events.len() + s.reminders.iter().filter(|r| listed(r)).count();
    match n {
        _ if s.hub.adding => 300.0,
        0 => 190.0,
        n => (38.0 + n as f32 * (ROW + GAP + DAY)).clamp(150.0, super::LIST_BODY),
    }
}
/// Las cuentas regresivas se ven en Tiempo.
fn listed(r: &Reminder) -> bool {
    !r.is_timer && !r.fired
}

pub enum Item<'a> {
    Event(&'a CalEvent),
    Reminder(&'a Reminder),
}
impl Item<'_> {
    /// Lo que empezó ayer y sigue va con lo de hoy.
    fn start(&self, now: u64) -> u64 {
        match self {
            Item::Event(e) => e.start.max(midnight(now)),
            Item::Reminder(r) => r.due,
        }
    }
    fn all_day(&self) -> bool {
        matches!(self, Item::Event(e) if e.all_day)
    }
}
fn midnight(now: u64) -> u64 {
    let l = to_local(now);
    now - (l.hour as u64 * 3600 + l.minute as u64 * 60 + l.second as u64)
}
/// Lo que falta, por días: (nombre del día, lo suyo).
pub fn agenda<'a>(s: &'a State, now: &Now) -> Vec<(String, Vec<Item<'a>>)> {
    let t = now.secs();
    let mut all: Vec<Item> = s.hub.calendar.upcoming(t).map(Item::Event).chain(s.reminders.iter().filter(|r| listed(r)).map(Item::Reminder)).collect();
    let day = |i: &Item| {
        let l = to_local(i.start(t));
        (l.year, l.month, l.day)
    };
    all.sort_by_key(|i| (day(i), !i.all_day(), i.start(t)));
    let mut days: Vec<(String, Vec<Item>)> = Vec::new();
    let mut last = None;
    for i in all {
        let d = day(&i);
        if last != Some(d) {
            last = Some(d);
            let same = |at: u64| {
                let l = to_local(at);
                (l.year, l.month, l.day) == d
            };
            let name = if same(t) { "Hoy".into() } else if same(t + 86_400) { "Mañana".into() } else { fmt::long_date(&to_local(i.start(t))) };
            days.push((name, Vec::new()));
        }
        if let Some(d) = days.last_mut() {
            d.1.push(i);
        }
    }
    days
}

pub fn draw(cx: &mut Cx, r: Rect) {
    if cx.s.hub.adding { sources(cx, r) } else { coming(cx, r) }
}

fn failing(s: &State) -> Option<&CalendarSource> {
    s.hub.calendar.sources.iter().find(|c| matches!(c.status, SourceStatus::Failed(_)))
}
fn coming(cx: &mut Cx, mut r: Rect) {
    let (p, s) = (cx.p, cx.s);
    let days = agenda(s, cx.now);
    let none = s.hub.calendar.sources.is_empty();
    if days.is_empty() {
        let (title, hint, button) = match (none, failing(s)) {
            (true, _) => ("Tus eventos, a la vista", "Pega el enlace secreto de tu calendario o elige un archivo .ics. Aquí verás lo que viene y te aviso 10 minutos antes.", "Añadir calendario"),
            (_, Some(_)) => ("Un calendario no se pudo leer", "Mira qué pasó y vuelve a intentarlo.", "Ver calendarios"),
            _ => ("Nada en los próximos 60 días", "Cuando haya un evento o un recordatorio, aparecerá aquí.", "Calendarios"),
        };
        return cx.empty_with(r, Icon::Calendar, title, hint, vec![(button, none.then_some(Icon::Plus), if none { Look::Primary } else { Look::Soft }, HubCmd::AddCalendar(true).into())]);
    }
    let mut bar = r.cut_top(30.0);
    r.cut_top(8.0);
    let label = if none { "Añadir calendario" } else { "Calendarios" };
    let w = cx.button_width(label, None);
    cx.button(id("calendarios", 0), bar.cut_right(w), label, None, Look::Soft, HubCmd::AddCalendar(true).into());
    if !none {
        bar.cut_right(4.0);
        let b = bar.cut_right(30.0);
        let loading = s.hub.calendar.sources.iter().any(|c| c.status == SourceStatus::Loading);
        if loading {
            cx.spinner(b.center(), 6.0);
        } else {
            cx.icon_button(id("calendario-ya", 0), b, Icon::Refresh, 15.0, p.text2, HubOut::RefreshCalendar.into());
            cx.tip(id("calendario-ya", 0), b, "Actualizar");
        }
    }
    bar.cut_left(2.0);
    let (text, c) = match failing(s) {
        Some(_) => ("Un calendario no se pudo leer: puede faltar algo".into(), p.warn),
        None => (fmt::long_date(&cx.now.local), p.text2),
    };
    cx.c.text(&text, bar, &cx.t(12.5, c).weight(Weight::Medium));
    let content: f32 = days.iter().map(|d| DAY + d.1.len() as f32 * (ROW + GAP)).sum::<f32>() - GAP;
    cx.scroll(id("agenda", 0), r, content, false, |cx, mut body| {
        for (name, items) in &days {
            let head = body.cut_top(DAY);
            cx.c.text(name, head.offset(2.0, -1.0), &cx.t(12.0, p.text2).weight(Weight::Semibold));
            for i in items {
                let k = body.cut_top(ROW);
                body.cut_top(GAP);
                match i {
                    Item::Event(e) => event(cx, e, k),
                    Item::Reminder(q) => reminder(cx, q, k),
                }
            }
        }
    });
}

fn event(cx: &mut Cx, e: &CalEvent, r: Rect) {
    let p = cx.p;
    let join = e.join.as_ref().map(|j| (id("unirse", e.id ^ e.start), Cmd::from(HubOut::Join(j.url.clone())), j.service));
    if cx.unseen(r) {
        if let Some((key, cmd, _)) = join {
            cx.button_hit(key, r, cmd);
        }
        return;
    }
    let live = !e.all_day && e.start <= cx.now.secs();
    cx.card(r);
    let mut k = r.inset_xy(13.0, 0.0);
    // Cada calendario, su color; siempre el mismo.
    let tint = [p.accent, p.good, p.warn, p.danger][cx.s.hub.calendar.sources.iter().position(|c| c.id == e.source).unwrap_or(0) % 4];
    cx.c.fill_round(k.cut_left(3.0).centered(3.0, 26.0), 1.5, tint);
    k.cut_left(11.0);
    if let Some((key, cmd, _)) = &join {
        let w = cx.button_width("Unirse", None);
        cx.button(*key, k.cut_right(w).offset(5.0, 0.0).centered(w, 30.0), "Unirse", None, if live || e.start < cx.now.secs() + 900 { Look::Primary } else { Look::Soft }, cmd.clone());
        k.cut_right(6.0);
    }
    let hours = if e.all_day { "Todo el día".into() } else { format!("{} – {}", at_time(e.start, cx.s), at_time(e.end, cx.s)) };
    let place = if e.place.trim().is_empty() || e.place.contains("://") { join.as_ref().map_or(String::new(), |j| j.2.to_owned()) } else { e.place.trim().to_owned() };
    let sub = [if live { "Ahora".to_owned() } else { String::new() }, hours, place].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    cx.labels(k, &event_title(e), &sub, if live { p.accent } else { p.text2 });
}
fn reminder(cx: &mut Cx, q: &Reminder, r: Rect) {
    let p = cx.p;
    let key = id("agenda-recordatorio", q.id);
    let del = Cmd::Act(islet_core::Action::RemoveReminder(q.id));
    let b = Rect::new(r.right() - 36.0, r.y, 28.0, r.h).centered(28.0, 28.0);
    if cx.unseen(r) {
        cx.button_hit(key, r, del);
        return;
    }
    cx.card(r);
    cx.icon_button(key, b, Icon::Close, 12.0, p.text3, del.clone());
    cx.removable(key, del);
    cx.tip(key, b, "Quitar");
    let mut k = r.inset_xy(8.0, 0.0);
    cx.c.icon(Icon::Bell, k.cut_left(14.0).centered(14.0, 14.0), p.text2);
    k.cut_left(5.0);
    k.cut_right(34.0);
    cx.labels(k, &timers::label(q), &format!("{} · Recordatorio", at_time(q.due, cx.s)), p.text2);
}

// --- Calendarios ---

fn status(c: &CalendarSource, now: u64) -> (String, bool) {
    let read = c.updated.map(|t| format!("Leído {}", fmt::ago(now.saturating_sub(t)).replace("ahora", "hace un momento")));
    match (&c.status, read) {
        (SourceStatus::Failed(e), _) => (e.to_string(), true),
        (SourceStatus::Loading, _) => ("Leyendo…".into(), false),
        (_, Some(t)) => match c.warnings.first() {
            Some(w) => (w.to_string(), true),
            None => (t, false),
        },
        _ => (if c.is_file { "Archivo" } else { "Enlace" }.into(), false),
    }
}
fn sources(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let mut bar = r.cut_top(30.0);
    r.cut_top(8.0);
    let w = cx.button_width("Calendario", Some(Icon::Left));
    cx.button(id("calendario-atras", 0), bar.cut_left(w).offset(-6.0, 0.0), "Calendario", Some(Icon::Left), Look::Ghost, HubCmd::AddCalendar(false).into());
    cx.stack(id("fuentes", 0), r, |cx, k| {
        let list = &cx.s.hub.calendar.sources;
        for c in list {
            let row = cx.row(k, 42.0);
            cx.card(row);
            let mut q = row.inset_xy(13.0, 0.0);
            let key = id("calendario-quitar", c.id);
            let mut end = q.centered(q.w, 28.0).offset(6.0, 0.0);
            cx.confirm(key, &mut end, ("Quitar", "¿Quitar?"), None, HubOut::RemoveCalendar(c.id).into());
            q.w = end.right() - q.x - 10.0;
            cx.c.icon(if c.is_file { Icon::File } else { Icon::Link }, q.cut_left(16.0), p.text2);
            q.cut_left(11.0);
            let (sub, bad) = status(c, cx.now.secs());
            cx.labels(q, if c.name.is_empty() { "Calendario" } else { &c.name }, &sub, if bad { p.warn } else { p.text2 });
        }
        if list.iter().any(|c| matches!(c.status, SourceStatus::Failed(_))) && !cx.s.config.offline {
            cx.buttons(k, "calendario-otra", vec![("Volver a intentar", Some(Icon::Refresh), Look::Soft, HubOut::RefreshCalendar.into())]);
        }
        if !list.is_empty() {
            cx.title(k, "Añadir otro");
        }
        let offline = cx.s.config.offline;
        let mut two = cx.row(k, 82.0).columns(2, 8.0);
        let (Some(a), Some(b)) = (two.next(), two.next()) else { return };
        let link: (&str, Cmd) = if offline { ("Permitir internet", cx.set(|c| c.offline = false)) } else { ("Pegar enlace", HubOut::PasteLink.into()) };
        let link_hint = if offline { "«Sin internet» está encendido" } else { "Copia la dirección secreta en formato iCal" };
        choice(cx, a, Icon::Link, "Enlace secreto", link_hint, link);
        choice(cx, b, Icon::File, "Archivo .ics", "Se vuelve a leer cuando cambia", ("Elegir archivo…", Cmd::Choose(Choose::Calendar)));
        if let Some(m) = cx.s.hub.trouble.get(&Area::Calendar) {
            let t = cx.t(12.0, p.warn).lines(3).top();
            let h = cx.c.measure(m, k.w - 4.0, &t).1.ceil();
            let r = cx.row(k, h + 2.0);
            cx.c.text(m, r.inset_xy(2.0, 0.0), &t);
        }
        cx.note(k, PRIVACY);
        cx.note(k, "En Google Calendar: Configuración, tu calendario, «Dirección secreta en formato iCal». En Outlook: Calendario, Compartir, Publicar, enlace ICS.");
    });
}
fn choice(cx: &mut Cx, r: Rect, icon: Icon, title: &str, hint: &str, (label, cmd): (&str, Cmd)) {
    let p = cx.p;
    cx.c.fill_round(r, RADIUS, p.fill);
    let mut k = r.inset_xy(13.0, 9.0);
    let foot = k.cut_bottom(28.0);
    let mut head = k.cut_top(18.0);
    cx.c.icon(icon, head.cut_left(15.0), p.text2);
    head.cut_left(8.0);
    cx.c.text(title, head, &cx.t(12.5, p.text).weight(Weight::Semibold));
    let mut foot = foot;
    let w = cx.button_width(label, None);
    cx.button(id("calendario-nuevo", icon as u64), foot.cut_right(w).offset(4.0, 1.0), label, None, Look::Soft, cmd);
    foot.cut_right(4.0);
    cx.c.text(hint, Rect { y: k.y + 1.0, h: 15.0, ..k }, &cx.t(11.0, p.text2));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agenda_por_dias() {
        let (mut s, now) = crate::demo::state();
        let t = now.secs();
        let e = |id, start: u64, end, all_day| CalEvent { id, source: 1, title: "x".into(), place: "".into(), start, end, all_day, join: None };
        let zero = midnight(t);
        // Uno que ya terminó, uno en curso desde ayer, uno de todo el día mañana y uno mañana temprano.
        s.hub.calendar.events = std::sync::Arc::new(vec![e(1, t - 9000, t - 100, false), e(2, zero - 7200, t + 600, false), e(3, zero + 86_400 + 3600, zero + 86_400 + 7200, false), e(4, zero + 86_400, zero + 2 * 86_400, true)]);
        let v = agenda(&s, &now);
        let ids = |i: usize| v[i].1.iter().map(|i| match i { Item::Event(e) => e.id, Item::Reminder(r) => 100 + r.id }).collect::<Vec<_>>();
        assert_eq!((v[0].0.as_str(), v[1].0.as_str(), v.len()), ("Hoy", "Mañana", 2));
        // Los recordatorios (sin las cuentas regresivas) van en su sitio.
        assert_eq!((ids(0), ids(1)), (vec![2, 102], vec![4, 3, 103]));
    }
    #[test]
    fn lo_que_se_dice_de_un_calendario() {
        let mut c = CalendarSource { id: 1, name: "Trabajo".into(), is_file: false, status: SourceStatus::Ready, updated: Some(1000), warnings: Vec::new() };
        assert_eq!(status(&c, 1000 + 300), ("Leído hace 5 min".into(), false));
        c.status = SourceStatus::Failed(islet_plan::CalendarError::Offline);
        assert!(status(&c, 2000).1);
    }
}
