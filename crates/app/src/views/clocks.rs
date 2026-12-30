//! Pomodoro, cronómetro y alarmas: los otros apartados de Tiempo.
use crate::{app::hub_logic::alarm_time, fmt, hub::{activity::{at_time, phase_color, phase_name}, state::TimeTab, HubCmd, HubOut, Press}, state::State, ui::{id, Cmd, Cx, FieldId, Look, RADIUS}};
use islet_gfx::{Icon, Rect, Weight};
use islet_plan::{Alarm, Phase, PomodoroSettings, Status};
use std::time::Duration;

const LAP: f32 = 28.0;
const LAPS: usize = 5;
const ALARM: f32 = 52.0;
const GAP: f32 = 6.0;

pub fn height(s: &State) -> f32 {
    let h = &s.hub;
    match h.time {
        TimeTab::Timers => 0.0,
        TimeTab::Pomodoro => 128.0 + 8.0 + 58.0 + GAP + 42.0,
        TimeTab::Stopwatch => 84.0 + 34.0 + if h.stopwatch.laps.is_empty() { 0.0 } else { 10.0 + h.stopwatch.laps.len().min(LAPS) as f32 * LAP },
        TimeTab::Alarms => 34.0 + 8.0 + if h.alarms.is_empty() { 130.0 } else { (h.alarms.len() as f32 * (ALARM + GAP) - GAP).min(4.4 * (ALARM + GAP)) },
    }
}

pub fn draw(cx: &mut Cx, r: Rect) {
    match cx.s.hub.time {
        TimeTab::Timers => {}
        TimeTab::Pomodoro => pomodoro(cx, r),
        TimeTab::Stopwatch => stopwatch(cx, r),
        TimeTab::Alarms => alarms(cx, r),
    }
}

/// Botones iguales y centrados.
fn buttons(cx: &mut Cx, name: &str, r: Rect, list: Vec<(&str, Look, Cmd)>) {
    let w = list.iter().map(|b| cx.button_width(b.0, None)).fold(84.0f32, f32::max);
    let mut line = r.centered(list.len() as f32 * (w + 8.0) - 8.0, 32.0);
    for (i, (label, look, cmd)) in list.into_iter().enumerate() {
        cx.button(id(name, i as u64), line.cut_left(w), label, None, look, cmd);
        line.cut_left(8.0);
    }
}

// --- Pomodoro ---

fn pomodoro(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let Some(q) = cx.s.hub.pomodoro else {
        return cx.empty(r, Icon::Tomato, "Un momento…", "Leyendo cómo quedó la última vez.");
    };
    let mut top = r.cut_top(128.0);
    r.cut_top(8.0);
    let ring = top.cut_left(128.0).centered(118.0, 118.0);
    top.cut_left(22.0);
    let color = phase_color(q.phase, p);
    let left = q.left(cx.now.inst).as_secs_f64().ceil() as u64;
    cx.c.arc(ring.center(), 55.0, 0.0, 360.0, 6.0, p.fill2.alpha(1.2));
    cx.c.arc(ring.center(), 55.0, -90.0, (360.0 * (1.0 - q.progress(cx.now.inst))).max(0.5), 6.0, color);
    cx.c.text(&fmt::countdown(left), ring.offset(0.0, -4.0), &cx.t(29.0, p.text).weight(Weight::Semibold).tabular().center());
    let paused = matches!(q.status, Status::Paused { .. });
    let ends = match q.status {
        Status::Running { .. } => format!("hasta {}", at_time(cx.now.secs() + left, cx.s)),
        Status::Paused { .. } => "En pausa".into(),
        Status::Ready => "Listo".into(),
    };
    cx.c.text(&ends, Rect::new(ring.x, ring.y + 71.0, ring.w, 16.0), &cx.t(11.0, p.text2).tabular().center());

    let mut k = top.centered(top.w, 98.0);
    cx.c.text(phase_name(q.phase), k.cut_top(26.0), &cx.t(19.0, p.text).weight(Weight::Semibold));
    let today = match q.sessions_today {
        0 => "ninguna terminada hoy".into(),
        n => format!("{} hoy", fmt::count(n as usize, "terminada", "terminadas")),
    };
    cx.c.text(&format!("Sesión {} de {} · {today}", q.round, q.settings.every), k.cut_top(18.0), &cx.t(12.0, p.text2));
    k.cut_top(18.0);
    let mut line = k.cut_top(34.0);
    let running = matches!(q.status, Status::Running { .. });
    let (label, icon, press) = if running { ("Pausar", Icon::Pause, Press::Pause) } else { (if paused { "Seguir" } else { "Empezar" }, Icon::Play, Press::Start) };
    let w = cx.button_width("Empezar", Some(icon)) + 8.0;
    cx.button(id("pomo-va", 0), line.cut_left(w), label, Some(icon), if running { Look::Soft } else { Look::Primary }, HubOut::Pomodoro(press).into());
    line.cut_left(8.0);
    let skip = if q.phase == Phase::Work { "Ir al descanso" } else { "Saltar descanso" };
    let w = cx.button_width("Saltar descanso", None);
    cx.button(id("pomo-salta", 0), line.cut_left(w), skip, None, Look::Soft, HubOut::Pomodoro(Press::Next).into());
    line.cut_left(8.0);
    if paused || running || q.phase != Phase::Work || q.round > 1 {
        let w = cx.button_width("Reiniciar", None);
        cx.button(id("pomo-cero", 0), line.cut_left(w), "Reiniciar", None, Look::Ghost, HubOut::Pomodoro(Press::Reset).into());
    }

    type Part = fn(&mut PomodoroSettings) -> &mut u32;
    let parts: [(&str, &str, u32, Part); 4] = [("Concentración", " min", 5, |s| &mut s.work), ("Descanso", " min", 1, |s| &mut s.short_break), ("Descanso largo", " min", 5, |s| &mut s.long_break), ("Sesiones", "", 1, |s| &mut s.every)];
    for (i, ((name, unit, by, part), b)) in parts.into_iter().zip(r.cut_top(58.0).columns(4, 8.0)).enumerate() {
        cx.card(b);
        let mut k = b.inset_xy(6.0, 7.0);
        cx.c.text(name, k.cut_top(15.0), &cx.t(11.0, p.text2).center());
        let mut s = q.settings;
        let now = *part(&mut s);
        let (min, max) = if i == 3 { (2, 12) } else { (by, 180) };
        let step = |cx: &mut Cx, r: Rect, up: bool| {
            let mut s = q.settings;
            // De cinco en cinco cae en múltiplos, venga de donde venga.
            let to = if up { now / by * by + by } else { now.div_ceil(by) * by - by };
            *part(&mut s) = to.clamp(min, max);
            let c = if (up && now >= max) || (!up && now <= min) { p.text3.alpha(0.4) } else { p.text2 };
            let key = id(if up { "pomo-mas" } else { "pomo-menos" }, i as u64);
            cx.icon_button(key, r, if up { Icon::Plus } else { Icon::Minus }, 13.0, c, HubOut::PomodoroSettings(s).into());
        };
        step(cx, k.cut_left(28.0).centered(28.0, 28.0), false);
        step(cx, k.cut_right(28.0).centered(28.0, 28.0), true);
        cx.c.text(&format!("{now}{unit}"), k, &cx.t(13.0, p.text).weight(Weight::Semibold).tabular().center());
    }
    r.cut_top(GAP);
    let mut s = q.settings;
    s.focus ^= true;
    let sub = if q.settings.focus { "Windows calla sus avisos mientras te concentras, y vuelven en el descanso" } else { "Calla los avisos de Windows mientras te concentras" };
    cx.switch(&mut r, id("pomo-quieto", 0), "Con No molestar", sub, q.settings.focus, HubOut::PomodoroSettings(s).into());
}

// --- Cronómetro ---

/// "0:05.3", "1:02:05.3"
pub fn tenths(d: Duration) -> String {
    let ms = d.as_millis() as u64;
    format!("{}.{}", fmt::track(ms / 1000), ms / 100 % 10)
}
fn stopwatch(cx: &mut Cx, mut r: Rect) {
    let (p, w) = (cx.p, cx.s.hub.stopwatch.clone());
    let all = w.elapsed(cx.now.inst);
    // En marcha, segundos: las décimas obligarían a redibujar diez veces por segundo. Al parar y en las vueltas sí van.
    let text = if w.since.is_some() { fmt::track(all.as_secs()) } else { tenths(all) };
    cx.c.text(&text, r.cut_top(76.0), &cx.t(46.0, p.text).weight(Weight::Semibold).tabular().center());
    r.cut_top(8.0);
    let go = |b| Cmd::from(HubOut::Stopwatch(b));
    let list = match (w.since.is_some(), all.is_zero()) {
        (true, _) => vec![("Vuelta", Look::Soft, go(Press::Next)), ("Pausar", Look::Primary, go(Press::Pause))],
        (_, true) => vec![("Iniciar", Look::Primary, go(Press::Start))],
        _ => vec![("Poner en cero", Look::Soft, go(Press::Reset)), ("Seguir", Look::Primary, go(Press::Start))],
    };
    buttons(cx, "crono", r.cut_top(34.0), list);
    let laps = w.lap_times();
    if laps.is_empty() {
        return;
    }
    r.cut_top(10.0);
    // Con dos vueltas o más, la mejor y la peor se notan.
    let (best, worst) = if laps.len() > 1 { (laps.iter().min().copied(), laps.iter().max().copied()) } else { (None, None) };
    cx.scroll(id("vueltas", 0), r, laps.len() as f32 * LAP, false, |cx, body| {
        for ((n, (lap, total)), k) in laps.iter().zip(w.laps.iter()).enumerate().rev().zip(body.rows(laps.len(), 0.0)) {
            if cx.unseen(k) {
                continue;
            }
            let c = if Some(*lap) == best { p.good } else if Some(*lap) == worst { p.warn } else { p.text };
            cx.c.text(&format!("Vuelta {}", n + 1), k.inset_xy(20.0, 0.0), &cx.t(12.5, p.text2));
            cx.c.text(&tenths(*lap), k, &cx.t(12.5, c).weight(Weight::Medium).tabular().center());
            cx.c.text(&tenths(*total), k.inset_xy(20.0, 0.0), &cx.t(12.5, p.text2).tabular().end());
            cx.c.fill_round(Rect::new(k.x + 8.0, k.bottom() - 0.5, k.w - 16.0, 1.0), 0.0, p.line);
        }
    });
}

// --- Alarmas ---

fn alarms(cx: &mut Cx, mut r: Rect) {
    let mut line = r.cut_top(34.0);
    r.cut_top(8.0);
    let typed = cx.ui.text(FieldId::Alarm);
    if !typed.trim().is_empty() {
        let at = alarm_time(&typed, cx.now.secs());
        let text = at.as_ref().map_or("¿A qué hora?".into(), |a| clock(a.0, a.1, cx.s));
        let icon = at.is_some().then_some(Icon::Plus);
        let w = cx.button_width(&text, icon);
        cx.button(id("alarma-crear", 0), line.cut_right(w), &text, icon, if at.is_some() { Look::Primary } else { Look::Soft }, Cmd::Submit(FieldId::Alarm));
        line.cut_right(8.0);
    }
    cx.field(FieldId::Alarm, line, Icon::Alarm, "7:00 gimnasio");
    let list = cx.s.hub.alarms.clone();
    if list.is_empty() {
        cx.c.stroke_round(r, RADIUS, 1.0, cx.p.line);
        cx.c.text("Escribe una hora arriba. Después eliges los días en que se repite.\nSuena con Islet abierto y la PC despierta.", r, &cx.t(12.5, cx.p.text2).lines(2).center());
        return;
    }
    cx.scroll(id("alarmas", 0), r, list.len() as f32 * (ALARM + GAP) - GAP, false, |cx, body| {
        for (a, k) in list.iter().zip(body.rows(list.len(), GAP)) {
            alarm(cx, a, k);
        }
    });
}
pub fn clock(hour: u8, minute: u8, s: &State) -> String {
    let l = crate::clock::Local { year: 2026, month: 1, day: 1, weekday: 4, hour: hour as _, minute: minute as _, second: 0 };
    fmt::time_full(&l, s.config.clock_24h)
}
/// Cuándo volverá a sonar.
pub fn next_ring(a: &Alarm, now: u64, h24: bool) -> String {
    match (a.snoozed, a.next) {
        (Some(t), _) => format!("Otra vez: {}", fmt::when(t, now, h24)),
        (_, Some(t)) if a.spec.enabled => fmt::when(t, now, h24),
        _ => "Apagada".into(),
    }
}
fn alarm(cx: &mut Cx, a: &Alarm, r: Rect) {
    let p = cx.p;
    let (sw, del) = (id("alarma", a.id), id("alarma-quitar", a.id));
    let delete = Cmd::from(HubCmd::DeleteAlarm(a.id));
    let on = a.spec.enabled;
    cx.card(r);
    let mut k = r.inset_xy(13.0, 0.0);
    let x = k.cut_right(28.0).offset(6.0, 0.0).centered(28.0, 28.0);
    cx.icon_button(del, x, Icon::Close, 12.0, p.text3, delete.clone());
    cx.removable(del, delete);
    cx.tip(del, x, "Quitar");
    k.cut_right(4.0);
    if cx.s.hub.ringing.iter().any(|q| q.id == a.id) {
        cx.c.stroke_round(r.inset(0.6), RADIUS - 0.6, 1.2, p.accent.alpha(0.8));
        for (i, (label, look, cmd)) in [("Parar", Look::Primary, HubCmd::AlarmDone(a.id)), ("+5 min", Look::Soft, HubCmd::AlarmLater(a.id))].into_iter().enumerate() {
            let w = cx.button_width(label, None);
            cx.button(id("alarma-suena", a.id * 2 + i as u64), k.cut_right(w).centered(w, 30.0), label, None, look, cmd.into());
            k.cut_right(6.0);
        }
    } else {
        let t = k.cut_right(36.0);
        cx.toggle(sw, t, on);
        cx.button_hit(sw, t.centered(40.0, 30.0), HubOut::EnableAlarm(a.id, !on).into());
        k.cut_right(10.0);
        let mut days = k.cut_right(7.0 * 27.0);
        for (d, (letter, name)) in [("L", "Lunes"), ("M", "Martes"), ("X", "Miércoles"), ("J", "Jueves"), ("V", "Viernes"), ("S", "Sábado"), ("D", "Domingo")].into_iter().enumerate() {
            let b = days.cut_left(27.0).centered(27.0, 27.0);
            let key = id("alarma-dia", a.id.wrapping_mul(8) + d as u64);
            let set = a.spec.days & (1 << d) != 0;
            let (h, v) = (cx.heat(key), cx.ui.anim(key ^ 0x71, set as u32 as f32, 0.18));
            let fade = if on { 1.0 } else { 0.55 };
            cx.c.circle(b.center(), 11.5, p.fill2.alpha(h * 0.8).mix(p.accent.alpha(0.24 * fade), v));
            cx.c.text(letter, b, &cx.t(11.5, p.text3.mix(p.accent, v).mix(p.text, h * 0.4)).weight(Weight::Semibold).center());
            cx.focus_ring(key, b.inset(3.0), 10.5);
            cx.button_hit(key, b, HubCmd::AlarmDay(a.id, d as u8).into());
            cx.tip(key, b, name);
        }
        k.cut_right(10.0);
    }
    let time = clock(a.spec.hour, a.spec.minute, cx.s);
    let t = cx.t(if cx.s.config.clock_24h { 21.0 } else { 16.0 }, if on { p.text } else { p.text3 }).weight(Weight::Semibold).tabular();
    let w = cx.c.measure(&time, 120.0, &t).0 + 2.0;
    cx.c.text(&time, k.cut_left(w), &t);
    k.cut_left(12.0);
    let next = next_ring(a, cx.now.secs(), cx.s.config.clock_24h);
    if a.spec.label.is_empty() {
        cx.c.text(&next, k, &cx.t(11.5, p.text2).lines(2));
    } else {
        cx.labels(k, &a.spec.label, &next, p.text2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decimas() {
        let d = |ms| tenths(Duration::from_millis(ms));
        assert_eq!((d(0), d(5_349), d(65_990)), ("0:00.0".into(), "0:05.3".into(), "1:05.9".into()));
        assert!(d(3_725_000).starts_with("1:02:05"));
    }
}
