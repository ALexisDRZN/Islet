//! Tiempo: cuentas regresivas y recordatorios.
use crate::{state::State, activity::remaining, fmt, hub::{state::TimeTab, HubCmd}, parse, views::clocks, ui::{id, Cmd, Cx, FieldId, Look, RADIUS}};
use islet_core::{Action, Reminder};
use islet_gfx::{Icon, Rect, Weight};

const GAP: f32 = 6.0;

/// (atajos, fila). Con más de tres se aprietan un poco para que la cuarta asome.
fn sizes(n: usize) -> (f32, f32) {
    if n > 3 { (44.0, 42.0) } else { (48.0, 46.0) }
}
/// Los apartados de Tiempo, arriba.
const TABS: f32 = 30.0 + 8.0;
pub fn height(s: &State) -> f32 {
    TABS + if s.hub.time == TimeTab::Timers { counts(s) } else { clocks::height(s) }
}
fn counts(s: &State) -> f32 {
    let n = s.reminders.len();
    let (quick, row) = sizes(n);
    if n > 3 { super::LIST_BODY } else { quick + 8.0 + 34.0 + 8.0 + n.max(1) as f32 * (row + GAP) - GAP }
}
pub fn label(r: &Reminder) -> String {
    match (r.text.is_empty(), r.is_timer) {
        (false, _) => r.text.clone(),
        (_, true) => format!("Cuenta de {}", fmt::duration(r.total_secs)),
        _ => "Recordatorio".into(),
    }
}

pub fn overdue(r: &Reminder, now: &crate::clock::Now) -> String {
    format!("Venció {}", fmt::ago(now.secs().saturating_sub(r.due)).replace("ahora", "hace un momento"))
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let now = cx.s.hub.time;
    let tabs = [("Temporizador", TimeTab::Timers), ("Pomodoro", TimeTab::Pomodoro), ("Cronómetro", TimeTab::Stopwatch), ("Alarmas", TimeTab::Alarms)];
    cx.segments("tiempo-apartado", r.cut_top(30.0), tabs.map(|(l, t)| (l, t == now, HubCmd::Time(t).into())).into());
    r.cut_top(8.0);
    if now != TimeTab::Timers {
        return clocks::draw(cx, r);
    }
    let (quick, row_h) = sizes(cx.s.reminders.len());
    for (m, b) in [5u64, 10, 25, 60].into_iter().zip(r.cut_top(quick).columns(4, 8.0)) {
        let key = id("minutos", m);
        let h = cx.heat(key);
        cx.c.fill_round(b, RADIUS, p.fill.mix(p.fill2, h));
        let (big, small) = (cx.t(22.0, p.text.mix(p.accent, h)).weight(Weight::Semibold).tabular(), cx.t(12.0, p.text2));
        let (n, unit) = if m == 60 { ("1".to_owned(), "hora") } else { (m.to_string(), "min") };
        let (wn, wu) = (cx.c.measure(&n, 80.0, &big).0, cx.c.measure(unit, 80.0, &small).0);
        let mut k = b.centered(wn + 5.0 + wu, b.h);
        cx.c.text(&n, k.cut_left(wn), &big);
        k.cut_left(5.0);
        // Misma línea base que el número grande.
        cx.c.text(unit, k.offset(0.0, 3.5), &small);
        cx.focus_ring(key, b.inset(2.5), RADIUS - 2.5);
        cx.button_hit(key, b, Cmd::Act(Action::AddTimer { secs: m * 60, text: String::new() }));
    }
    r.cut_top(8.0);
    let mut line = r.cut_top(34.0);
    let typed = cx.ui.text(FieldId::Timer);
    if !typed.trim().is_empty() {
        let e = parse::parse(&typed, cx.now.secs());
        let (text, look) = match &e {
            Some(parse::Entry::Timer { secs, .. }) => (fmt::duration(*secs), Look::Primary),
            Some(parse::Entry::Reminder { due, .. }) => (fmt::when(*due, cx.now.secs(), cx.s.config.clock_24h), Look::Primary),
            None => ("¿Cuándo?".into(), Look::Soft),
        };
        let icon = e.is_some().then_some(Icon::Plus);
        let w = cx.button_width(&text, icon);
        cx.button(id("t-crear", 0), line.cut_right(w), &text, icon, look, Cmd::Submit(FieldId::Timer));
        line.cut_right(8.0);
    }
    cx.field(FieldId::Timer, line, Icon::Bell, "10 min té, 17:30 llamar a Ana, mañana 9:00 junta");
    r.cut_top(8.0);

    let list = &cx.s.reminders;
    if list.is_empty() {
        cx.c.stroke_round(r, RADIUS, 1.0, p.line);
        cx.c.text("Elige un tiempo o escribe uno: aquí verás lo que falta.", r, &cx.t(12.5, p.text2).center());
        return;
    }
    cx.scroll(id("tiempos", 0), r, list.len() as f32 * (row_h + GAP) - GAP, false, |cx, body| {
        for (item, k) in list.iter().zip(body.rows(list.len(), GAP)) {
            row(cx, item, k);
        }
    });
}

fn row(cx: &mut Cx, r: &Reminder, k: Rect) {
    let p = cx.p;
    let (quit, more) = (id("t-quitar", r.id), id("t-mas", r.id));
    let (quit_cmd, more_cmd) = (Cmd::Act(Action::RemoveReminder(r.id)), Cmd::Act(Action::Snooze { id: r.id, secs: 300 }));
    if cx.unseen(k) {
        cx.button_hit(more, k, more_cmd);
        cx.button_hit(quit, k.offset(1.0, 0.0), quit_cmd);
        return;
    }
    cx.card(k);
    let mut k = k.inset_xy(10.0, 0.0);
    let lead = k.cut_left(30.0).centered(30.0, 30.0);
    k.cut_left(11.0);
    let left = cx.now.left(r.due);
    let (cx0, cy0) = lead.center();
    if r.is_timer && !r.fired {
        cx.c.arc((cx0, cy0), 13.5, 0.0, 360.0, 2.6, p.fill2.alpha(1.3));
        cx.c.arc((cx0, cy0), 13.5, -90.0, 360.0 * remaining(r, cx.now), 2.6, p.accent);
        cx.c.icon(Icon::Timer, lead.centered(15.0, 15.0), p.accent);
    } else {
        let c = if r.fired { p.warn } else { p.accent };
        cx.c.circle((cx0, cy0), 15.0, c.alpha(0.14));
        cx.c.icon(if r.is_timer { Icon::Timer } else { Icon::Bell }, lead.centered(17.0, 17.0), c);
    }
    let del = k.cut_right(30.0).centered(30.0, 30.0);
    cx.icon_button(quit, del, if r.fired { Icon::Check } else { Icon::Close }, 14.0, p.text2, quit_cmd.clone());
    cx.removable(quit, quit_cmd);
    cx.tip(quit, del, if r.fired { "Listo" } else { "Quitar" });
    let w = cx.button_width("+5 min", None);
    let b = k.cut_right(w).centered(w, 28.0);
    cx.button(more, b, "+5 min", None, Look::Ghost, more_cmd);
    k.cut_right(8.0);
    if r.is_timer && !r.fired {
        let t = cx.t(19.0, p.text).weight(Weight::Semibold).tabular().end();
        let w = cx.c.measure(&fmt::countdown(left), 120.0, &t).0;
        cx.c.text(&fmt::countdown(left), k.cut_right(w), &t);
        k.cut_right(12.0);
    }
    let when = fmt::when(r.due, cx.now.secs(), cx.s.config.clock_24h);
    let sub = match (r.fired, r.is_timer) {
        (true, _) => overdue(r, cx.now),
        (_, true) => format!("de {} · termina {}", fmt::duration(r.total_secs), lower_first(&when)),
        _ => format!("{when} · en {}", fmt::duration(if left > 3600 { left / 60 * 60 } else { left.div_ceil(60) * 60 })),
    };
    let mut two = k.centered(k.w, 35.0);
    cx.c.text(&label(r), two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Medium));
    cx.c.text(&sub, two, &cx.t(11.5, if r.fired { p.warn } else { p.text2 }).tabular());
}
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}
