//! Reloj, cuenta atrás, mes, luna y cronómetro.
use crate::{model::{Action, Size}, moon as phases, time::{capital, clock as hhmm, meridiem, to_local, week_start, Date, DAYS, MONTHS}, ui::{Cmd, Cx}};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};
use std::time::Duration;

fn long_date(d: Date) -> String {
    format!("{} de {}", d.day, MONTHS[d.month as usize - 1])
}
/// Segundos hasta la próxima medianoche.
fn to_midnight(x: &Cx) -> f64 {
    let l = &x.now.local;
    86_400.0 - (l.hour as f64 * 3600.0 + l.minute as f64 * 60.0 + l.second as f64) + 0.05
}
fn to_minute(x: &Cx) -> f64 {
    60.0 - x.now.unix % 60.0 + 0.02
}

// --- Reloj ---

pub fn clock(c: &Canvas, x: &mut Cx, r: Rect) {
    x.wake(if x.o.seconds { 1.0 - x.now.unix % 1.0 + 0.005 } else { to_minute(x) });
    let l = x.now.local;
    let (time, day, date) = (hhmm(l.hour, l.minute, x.d.h24), capital(DAYS[l.date.weekday()]), long_date(l.date));
    let secs = format!("{:02}", l.second);
    let side = match (x.o.seconds, x.d.h24) {
        (true, _) => secs.as_str(),
        (_, true) => "",
        _ => meridiem(l.hour),
    };
    // La hora con lo pequeño (segundos o a. m.) apoyado en su línea base.
    let big = |c: &Canvas, r: Rect, size: f32, center: bool| {
        let t = Text::new(size, x.p.text).weight(Weight::Semibold).tabular();
        let s = Text::new((size * 0.36).max(11.0), x.p.accent).weight(Weight::Semibold).tabular();
        let (w, sw) = (c.measure(&time, 999.0, &t).0, if side.is_empty() { 0.0 } else { c.measure(side, 99.0, &s).0 + size * 0.10 });
        let left = if center { r.x + (r.w - w - sw) / 2.0 } else { r.x - size * 0.04 };
        c.text(&time, Rect::new(left, r.y, w + 4.0, r.h), &t);
        if !side.is_empty() {
            let drop = size * 0.375 - s.size * 0.375;
            c.text(side, Rect::new(left + w + size * 0.10, r.y + drop, sw + 6.0, r.h), &s);
        }
    };
    match (x.size, x.o.digital) {
        (Size::S, false) => dial(c, x, r.center(), r.w / 2.0 + 2.0),
        (Size::L, false) => dial(c, x, r.center(), r.w / 2.0 - 2.0),
        (Size::S, true) => {
            c.text(&day, Rect::new(r.x, r.y, r.w, 16.0), &x.label().color(x.p.accent));
            let small = x.o.seconds || !x.d.h24;
            big(c, Rect::new(r.x, r.y + 30.0, r.w, 56.0), if small { 38.0 } else { 48.0 }, false);
            c.text(&date, Rect::new(r.x, r.bottom() - 18.0, r.w, 18.0), &Text::new(12.0, x.p.text2));
        }
        (Size::M, analog) => {
            let mut right = r;
            if !analog {
                let left = right.cut_left(r.h);
                dial(c, x, left.center(), left.w / 2.0 + 2.0);
                right.cut_left(20.0);
            }
            c.text(&day, Rect::new(right.x, r.y + 6.0, right.w, 18.0), &Text::new(13.0, x.p.accent).weight(Weight::Semibold));
            let size = if analog { 64.0 } else if x.d.h24 && !x.o.seconds { 48.0 } else { 40.0 };
            big(c, Rect::new(right.x, r.center().1 - 34.0, right.w, 68.0), size, false);
            c.text(&date, Rect::new(right.x, r.bottom() - 24.0, right.w, 18.0), &Text::new(13.0, x.p.text2));
        }
        (Size::L, true) => {
            c.text(&day, Rect::new(r.x, r.y + 4.0, r.w, 26.0), &Text::new(19.0, x.p.accent).weight(Weight::Semibold));
            c.text(&format!("{date} de {}", l.date.year), Rect::new(r.x, r.y + 32.0, r.w, 20.0), &Text::new(14.0, x.p.text2));
            big(c, Rect::new(r.x, r.y + 78.0, r.w, 120.0), if side.is_empty() { 104.0 } else { 84.0 }, true);
            // El día en 24 marcas.
            let left = 24 * 60 - (l.hour as i32 * 60 + l.minute as i32);
            c.text(&format!("Quedan {} h {:02} min del día", left / 60, left % 60), Rect::new(r.x, r.bottom() - 56.0, r.w, 18.0), &Text::new(12.0, x.p.text2));
            for (i, b) in Rect::new(r.x, r.bottom() - 26.0, r.w, 22.0).columns(24, 4.0).enumerate() {
                let color = match i as i32 - l.hour as i32 {
                    ..=-1 => x.p.accent.alpha(0.42),
                    0 => x.p.accent,
                    _ => x.p.fill2,
                };
                let b = if i as i32 == l.hour as i32 { b } else { b.inset_xy(0.0, 4.0) };
                c.fill_round(b, 3.0, color);
            }
        }
    }
}
fn dial(c: &Canvas, x: &Cx, o: (f32, f32), r: f32) {
    let l = x.now.local;
    let at = |deg: f32, k: f32| {
        let (s, q) = deg.to_radians().sin_cos();
        (o.0 + r * k * s, o.1 - r * k * q)
    };
    c.circle(o, r, x.p.fill);
    let big = r > 100.0;
    for i in 0..60 {
        let hour = i % 5 == 0;
        if !hour && !big {
            continue;
        }
        let deg = i as f32 * 6.0;
        let (w, long) = if hour { (if big { 3.0 } else { 2.0 }, 0.075) } else { (1.3, 0.035) };
        c.line(at(deg, 0.95), at(deg, 0.95 - long), w, if hour { x.p.text2 } else { x.p.text3.alpha(0.45) });
    }
    let t = Text::new(if big { 21.0 } else { 13.0 }, x.p.text).weight(Weight::Semibold).center().tabular();
    for h in 1..=12 {
        if big || h % 3 == 0 {
            let p = at(h as f32 * 30.0, if big { 0.755 } else { 0.70 });
            c.text(&h.to_string(), Rect::centered_at(p.0, p.1, 40.0, 30.0), &t);
        }
    }
    if big {
        let d = &x.now.local.date;
        c.text(&format!("{} {}", capital(DAYS[d.weekday()]).chars().take(3).collect::<String>(), d.day), Rect::centered_at(o.0, o.1 + r * 0.36, 90.0, 20.0), &Text::new(13.0, x.p.accent).weight(Weight::Semibold).center());
    }
    let min = l.minute as f32 + if x.o.seconds { l.second as f32 / 60.0 } else { 0.0 };
    let hour = (l.hour % 12) as f32 * 30.0 + min * 0.5;
    let k = r / 66.0;
    let hand = |deg: f32, long: f32, w: f32, color: Color| {
        // Un cuello fino entre el eje y la aguja la hace ligera.
        c.line(o, at(deg, 0.16), w * 0.45, color);
        c.line(at(deg, 0.17), at(deg, long), w, color);
    };
    hand(hour, 0.52, 5.0 * k.min(1.7), x.p.text);
    hand(min * 6.0, 0.86, 3.6 * k.min(1.7), x.p.text);
    if x.o.seconds {
        let d = l.second as f32 * 6.0;
        c.line(at(d + 180.0, 0.16), at(d, 0.90), 1.5 * k.min(1.5), x.p.accent);
    }
    c.circle(o, 4.2 * k.min(1.6), x.p.accent);
    c.circle(o, 1.6 * k.min(1.6), x.p.bg);
}

// --- Cuenta atrás ---

pub fn countdown(c: &Canvas, x: &mut Cx, r: Rect) {
    let today = x.now.local.date;
    let Some(to) = x.o.target() else {
        x.empty(c, r, Icon::Calendar, "Elige la fecha que esperas");
        return x.hit(r, Cmd::Configure);
    };
    let days = to.days() - today.days();
    // Lo que falta en horas y minutos solo cuenta el último día.
    x.wake(if days == 1 { to_minute(x) } else { to_midnight(x) });
    let title = if x.o.title.trim().is_empty() { "Cuenta atrás" } else { x.o.title.trim() };
    let left = 24 * 60 - (x.now.local.hour as i64 * 60 + x.now.local.minute as i64);
    let (big, unit) = match days {
        0 => ("Hoy".to_owned(), String::new()),
        1 if left < 60 => (left.to_string(), if left == 1 { "minuto" } else { "minutos" }.into()),
        1 => ("1".into(), "día".into()),
        d if d > 0 => (d.to_string(), "días".into()),
        -1 => ("1".into(), "día desde entonces".into()),
        d => ((-d).to_string(), "días desde entonces".into()),
    };
    let start = crate::store::date(&x.o.since).map_or(today.days(), |s| s.days().min(today.days()));
    let done = if days <= 0 { 1.0 } else { (today.days() - start) as f32 / (to.days() - start).max(1) as f32 };
    let day = capital(DAYS[to.weekday()]);
    let number = |size: f32| Text::new(size, x.p.text).weight(Weight::Semibold).tabular();
    let fit = |most: f32, w: f32| {
        let k = c.measure(&big, 999.0, &number(most)).0;
        if k > w { most * w / k } else { most }
    };
    match x.size {
        Size::S => {
            c.text(title, Rect::new(r.x, r.y, r.w, 32.0), &x.label().color(x.p.accent).lines(2).top());
            let size = fit(48.0, r.w);
            c.text(&big, Rect::new(r.x - 2.0, r.y + 36.0, r.w + 6.0, 54.0), &number(size));
            c.text(if unit.is_empty() { &day } else { &unit }, Rect::new(r.x, r.bottom() - 34.0, r.w, 16.0), &Text::new(12.0, x.p.text2));
            x.bar(c, Rect::new(r.x, r.bottom() - 7.0, r.w, 5.0), done, x.p.accent);
        }
        Size::M => {
            let mut l = r;
            let ring = l.cut_right(r.h).inset(6.0);
            l.cut_right(16.0);
            c.text(title, Rect::new(l.x, l.y + 4.0, l.w, 42.0), &Text::new(16.0, x.p.text).weight(Weight::Semibold).lines(2).top());
            c.text(&day, Rect::new(l.x, l.bottom() - 42.0, l.w, 18.0), &Text::new(13.0, x.p.accent).weight(Weight::Semibold));
            c.text(&format!("{} de {}", long_date(to), to.year), Rect::new(l.x, l.bottom() - 22.0, l.w, 18.0), &Text::new(12.0, x.p.text2));
            let o = ring.center();
            x.ring(c, o, ring.w / 2.0 - 4.0, 8.0, done, x.p.accent);
            let up = if unit.is_empty() { 0.0 } else { 8.0 };
            c.text(&big, Rect::centered_at(o.0, o.1 - up, 110.0, 44.0), &number(fit(36.0, 78.0)).center());
            c.text(unit.split(' ').next().unwrap_or(""), Rect::centered_at(o.0, o.1 + 18.0, 80.0, 16.0), &Text::new(12.0, x.p.text2).center());
        }
        Size::L => {
            c.text(title, Rect::new(r.x, r.y + 2.0, r.w, 26.0), &Text::new(19.0, x.p.text).weight(Weight::Semibold));
            c.text(&format!("{day} {} de {}", long_date(to), to.year), Rect::new(r.x, r.y + 30.0, r.w, 18.0), &Text::new(13.0, x.p.text2));
            let o = (r.center().0, r.bottom() - 112.0);
            x.ring(c, o, 102.0, 12.0, done, x.p.accent);
            c.text(&big, Rect::centered_at(o.0, o.1 - if unit.is_empty() { 0.0 } else { 12.0 }, 190.0, 80.0), &number(fit(68.0, 156.0)).center());
            c.text(unit.split(' ').next().unwrap_or(""), Rect::centered_at(o.0, o.1 + 34.0, 150.0, 20.0), &Text::new(14.0, x.p.text2).center());
        }
    }
    x.hit(r, Cmd::Configure);
}

// --- Mes ---

pub fn month(c: &Canvas, x: &mut Cx, r: Rect) {
    x.wake(to_midnight(x));
    let today = x.now.local.date;
    let shown = today.first().add_months(x.live.month);
    let name = capital(MONTHS[shown.month as usize - 1]);
    let nav = |c: &Canvas, x: &mut Cx, right: f32, y: f32| {
        x.button(c, (right - 12.0, y), 26.0, Icon::Right, Cmd::Month(1), None);
        x.button(c, (right - 40.0, y), 26.0, Icon::Left, Cmd::Month(-1), None);
    };
    match x.size {
        Size::S => {
            c.text(&name, Rect::new(r.x + 2.0, r.y - 3.0, r.w - 56.0, 18.0), &x.label().color(x.p.accent));
            let full = Rect::new(r.x - 3.0, r.y + 18.0, r.w + 6.0, r.h - 15.0);
            grid(c, x, full, shown, today, 11.0);
            x.hit(r, Cmd::Act(Action::Open(crate::model::Kind::Month)));
        }
        Size::M => {
            let mut l = r;
            let g = l.cut_right(158.0);
            l.cut_right(14.0);
            c.text(&capital(DAYS[today.weekday()]), Rect::new(l.x, l.y - 2.0, l.w, 18.0), &x.label().color(x.p.accent));
            c.text(&today.day.to_string(), Rect::new(l.x - 2.0, l.y + 14.0, l.w, 42.0), &Text::new(38.0, x.p.text).weight(Weight::Semibold).tabular());
            events(c, x, Rect::new(l.x, l.y + 62.0, l.w, l.h - 60.0), 2, false);
            let title = if shown.year == today.year { name } else { format!("{name} {}", shown.year) };
            c.text(&title, Rect::new(g.x + 6.0, g.y - 4.0, g.w - 62.0, 20.0), &x.label());
            nav(c, x, g.right(), g.y + 5.0);
            grid(c, x, Rect::new(g.x, g.y + 20.0, g.w, g.h - 17.0), shown, today, 11.0);
        }
        Size::L => {
            c.text(&name, Rect::new(r.x + 4.0, r.y - 2.0, r.w - 100.0, 26.0), &Text::new(19.0, x.p.text).weight(Weight::Semibold));
            let w = c.measure(&name, 300.0, &Text::new(19.0, x.p.text).weight(Weight::Semibold)).0;
            c.text(&shown.year.to_string(), Rect::new(r.x + 12.0 + w, r.y - 2.0, 80.0, 26.0), &Text::new(19.0, x.p.text3));
            nav(c, x, r.right(), r.y + 11.0);
            if x.live.month != 0 {
                x.pill(c, Rect::new(r.right() - 112.0, r.y - 3.0, 50.0, 28.0), "Hoy", Cmd::ThisMonth, false);
            }
            let rows = if x.d.events.is_empty() { 0 } else { 2 };
            let below = if rows == 0 { 0.0 } else { 78.0 };
            grid(c, x, Rect::new(r.x, r.y + 34.0, r.w, r.h - 34.0 - below), shown, today, 13.0);
            if rows > 0 {
                c.fill_round(Rect::new(r.x + 4.0, r.bottom() - 70.0, r.w - 8.0, c.hairline()), 0.0, x.p.line);
                events(c, x, Rect::new(r.x + 4.0, r.bottom() - 62.0, r.w - 8.0, 66.0), rows, true);
            }
        }
    }
}
fn grid(c: &Canvas, x: &Cx, r: Rect, month: Date, today: Date, size: f32) {
    let start = week_start();
    let lead = (month.weekday() + 7 - start) % 7;
    let rows = (lead + month.month_len() as usize).div_ceil(7);
    let (w, head) = (r.w / 7.0, size + 6.0);
    // Con seis semanas se aprieta; con menos, no se estira de más.
    let h = ((r.h - head) / rows as f32).min(size * 2.7);
    let dot = (size * 1.72).min(h).min(w);
    for i in 0..7 {
        let d = DAYS[(start + i) % 7];
        let l = if d == "miércoles" { "X".into() } else { capital(&d[..1]) };
        c.text(&l, Rect::new(r.x + w * i as f32, r.y, w, head), &Text::new(11.0, x.p.text3).weight(Weight::Semibold).center());
    }
    let busy: Vec<Date> = x.d.events.iter().map(|e| to_local(e.start).date).collect();
    for n in 1..=month.month_len() {
        let i = lead + n as usize - 1;
        let d = Date { day: n, ..month };
        let o = (r.x + w * (i % 7) as f32 + w / 2.0, r.y + head + h * (i / 7) as f32 + h / 2.0);
        let is = d == today;
        if is {
            c.circle(o, dot / 2.0, x.p.accent);
        }
        let weekend = d.weekday() > 4;
        let color = if is { x.p.on_accent } else if weekend { x.p.text2 } else { x.p.text };
        c.text(&n.to_string(), Rect::centered_at(o.0, o.1, w + 4.0, h), &Text::new(size, color).weight(if is { Weight::Bold } else { Weight::Medium }).center().tabular());
        if x.size == Size::L && !is && busy.contains(&d) {
            c.circle((o.0, o.1 + size * 0.86), 1.8, x.p.accent);
        }
    }
}
fn events(c: &Canvas, x: &mut Cx, r: Rect, n: usize, wide: bool) {
    let today = x.now.local.date;
    let next: Vec<_> = x.d.events.iter().filter(|e| e.start as f64 + 3600.0 > x.now.unix || e.all_day && to_local(e.start).date >= today).take(n).cloned().collect();
    if next.is_empty() {
        if !wide {
            c.text(&format!("{} de {}", capital(MONTHS[today.month as usize - 1]), today.year), Rect::new(r.x, r.y - 4.0, r.w, 18.0), &Text::new(12.0, x.p.text2));
        }
        return;
    }
    let high = if wide { 32.0 } else { 34.0 };
    for (i, e) in next.iter().enumerate() {
        let b = Rect::new(r.x, r.y + i as f32 * high, r.w, high - 4.0);
        let l = to_local(e.start);
        let when = if e.all_day { "Todo el día".into() } else if x.d.h24 { hhmm(l.hour, l.minute, true) } else { format!("{} {}", hhmm(l.hour, l.minute, false), meridiem(l.hour)) };
        let when = match l.date.days() - today.days() {
            0 => when,
            1 => format!("Mañana, {when}"),
            _ => format!("{} {}, {when}", l.date.day, &MONTHS[l.date.month as usize - 1][..3]),
        };
        c.fill_round(Rect::new(b.x, b.y + 2.0, 3.0, b.h - 4.0), 1.5, x.p.accent);
        let t = Text::new(12.0, x.p.text).weight(Weight::Medium);
        if wide {
            let w = c.measure(&when, 160.0, &Text::new(12.0, x.p.text2)).0 + 4.0;
            c.text(&e.title, Rect::new(b.x + 11.0, b.y, b.w - w - 19.0, b.h), &t);
            c.text(&when, Rect::new(b.right() - w, b.y, w, b.h), &Text::new(12.0, x.p.text2).end().tabular());
        } else {
            c.text(&e.title, Rect::new(b.x + 9.0, b.y - 1.0, b.w - 9.0, 16.0), &t);
            c.text(&when, Rect::new(b.x + 9.0, b.y + 14.0, b.w - 9.0, 16.0), &Text::new(11.0, x.p.text2).tabular());
        }
    }
    x.hit(r, Cmd::Act(Action::Open(crate::model::Kind::Month)));
}

// --- Luna ---

pub fn moon(c: &Canvas, x: &mut Cx, r: Rect) {
    x.wake(3600.0);
    let t = x.now.unix;
    let (e, south) = (phases::elongation(t), x.o.south);
    let disc = |c: &Canvas, x: &mut Cx, o: (f32, f32), d: f32| {
        let n = (d * c.scale()).round() as u32;
        let img = x.live.moon(n, e, south);
        if x.p.dark {
            c.glow(o, d * 0.86, Color::hex(0xDCE4FF).alpha(0.13 * phases::lit(e) as f32));
        } else {
            // En claro la parte oscura necesita su propio cielo.
            c.circle(o, d / 2.0 + 1.0, Color::hex(0x20242E));
        }
        c.image(&img, c.snap_rect(Rect::centered_at(o.0, o.1, d, d)), 0.0);
    };
    let day = |t: f64| { let d = to_local(t as u64).date; format!("{} {}", d.day, &MONTHS[d.month as usize - 1][..3]) };
    let (name, lit) = (phases::name(e), format!("{} % iluminada", (phases::lit(e) * 100.0).round()));
    match x.size {
        Size::S => {
            disc(c, x, (r.center().0, r.y + 46.0), 92.0);
            c.text(name, Rect::new(r.x - 6.0, r.bottom() - 32.0, r.w + 12.0, 17.0), &Text::new(12.0, x.p.text).weight(Weight::Semibold).center());
            c.text(&lit, Rect::new(r.x - 6.0, r.bottom() - 15.0, r.w + 12.0, 16.0), &Text::new(11.0, x.p.text2).center());
        }
        Size::M => {
            disc(c, x, (r.x + 62.0, r.center().1), 120.0);
            let l = Rect::new(r.x + 146.0, r.y, r.w - 146.0, r.h);
            c.text(name, Rect::new(l.x, l.y + 6.0, l.w, 24.0), &Text::new(17.0, x.p.text).weight(Weight::Semibold));
            c.text(&lit, Rect::new(l.x, l.y + 30.0, l.w, 18.0), &Text::new(12.0, x.p.text2));
            for (i, (what, at)) in [("Luna llena", 180.0), ("Luna nueva", 0.0)].into_iter().enumerate() {
                let y = l.bottom() - 48.0 + i as f32 * 22.0;
                c.text(what, Rect::new(l.x, y, 90.0, 18.0), &Text::new(12.0, x.p.text2));
                c.text(&day(phases::next(t, at)), Rect::new(l.right() - 70.0, y, 70.0, 18.0), &Text::new(12.0, x.p.text).weight(Weight::Semibold).end());
            }
        }
        Size::L => {
            c.text(name, Rect::new(r.x + 2.0, r.y, r.w, 26.0), &Text::new(19.0, x.p.text).weight(Weight::Semibold));
            c.text(&lit, Rect::new(r.x + 2.0, r.y + 26.0, r.w, 18.0), &Text::new(13.0, x.p.text2));
            for (i, (what, at)) in [("Llena", 180.0), ("Nueva", 0.0)].into_iter().enumerate() {
                let y = r.y + 4.0 + i as f32 * 20.0;
                c.text(&day(phases::next(t, at)), Rect::new(r.right() - 48.0, y, 46.0, 18.0), &Text::new(12.0, x.p.text).weight(Weight::Semibold).end());
                c.text(what, Rect::new(r.right() - 110.0, y, 58.0, 18.0), &Text::new(12.0, x.p.text2).end());
            }
            disc(c, x, (r.center().0, r.y + 138.0), 164.0);
            let e: Vec<f64> = (1..=7).map(|i| phases::elongation(t + i as f64 * 86_400.0)).collect();
            let all = x.live.moons((26.0 * c.scale()).round() as u32, &e, south);
            let strip = Rect::new(r.x, r.bottom() - 54.0, r.w, 54.0);
            for (i, (b, img)) in strip.columns(7, 0.0).zip(&all).enumerate() {
                let o = b.center().0;
                if !x.p.dark {
                    c.circle((o, b.y + 16.0), 13.5, Color::hex(0x20242E));
                }
                c.image(img, c.snap_rect(Rect::centered_at(o, b.y + 16.0, 26.0, 26.0)), 0.0);
                let w = DAYS[(x.now.local.date.weekday() + 1 + i) % 7];
                c.text(&capital(&w.chars().take(3).collect::<String>()), Rect::new(b.x, b.y + 36.0, b.w, 16.0), &Text::new(11.0, x.p.text2).center());
            }
        }
    }
}

// --- Cronómetro ---

fn lap(d: Duration) -> String {
    let t = d.as_millis() / 10;
    let (h, m, s, k) = (t / 360_000, t / 6000 % 60, t / 100 % 60, t % 100);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02},{k:02}") }
}
pub fn stopwatch(c: &Canvas, x: &mut Cx, r: Rect) {
    let w = &x.d.stopwatch;
    let (total, running) = (w.total(x.now.inst), w.since.is_some());
    let text = {
        let t = total.as_millis() / 100;
        let (h, m, s, k) = (t / 36_000, t / 600 % 60, t / 10 % 60, t % 10);
        if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02},{k}") }
    };
    if running {
        // Décimas; con horas a la vista, segundos.
        let step = if total.as_secs() >= 3600 { 1.0 } else { 0.1 };
        x.wake(step - total.as_secs_f64() % step + 0.002);
    }
    let laps = w.laps.clone();
    let current = total.saturating_sub(laps.iter().sum());
    let big = |size: f32| Text::new(size, x.p.text).weight(Weight::Semibold).tabular();
    let main = if running { Icon::Pause } else { Icon::Play };
    let accent = x.p.accent;
    let other = if running { (Icon::Refresh, Cmd::Act(Action::ResetStopwatch), "Vuelta", Cmd::Act(Action::Lap)) } else { (Icon::Refresh, Cmd::Act(Action::ResetStopwatch), "Reiniciar", Cmd::Act(Action::ResetStopwatch)) };
    let started = !total.is_zero();
    match x.size {
        Size::S => {
            c.text("Cronómetro", Rect::new(r.x, r.y, r.w, 16.0), &x.label());
            c.text(&text, Rect::new(r.x - 1.0, r.y + 24.0, r.w + 8.0, 44.0), &big(32.0));
            let y = r.bottom() - 20.0;
            x.button(c, (r.x + 20.0, y), 40.0, main, Cmd::Act(Action::StartStop), Some(accent));
            if started {
                if running {
                    x.pill(c, Rect::new(r.x + 50.0, y - 16.0, r.w - 50.0, 32.0), "Vuelta", Cmd::Act(Action::Lap), false);
                } else {
                    x.button(c, (r.x + 68.0, y), 36.0, other.0, other.1, None);
                }
            }
        }
        Size::M => {
            c.text("Cronómetro", Rect::new(r.x, r.y, 160.0, 16.0), &x.label());
            c.text(&text, Rect::new(r.x - 2.0, r.y + 20.0, 190.0, 54.0), &big(44.0));
            let y = r.bottom() - 20.0;
            x.button(c, (r.x + 20.0, y), 40.0, main, Cmd::Act(Action::StartStop), Some(accent));
            if started {
                x.pill(c, Rect::new(r.x + 52.0, y - 16.0, 86.0, 32.0), other.2, other.3, false);
            }
            let list = Rect::new(r.right() - 104.0, r.y, 104.0, r.h);
            if laps.is_empty() {
                c.text("Las vueltas salen aquí", list, &Text::new(12.0, x.p.text3).lines(2).center());
            } else {
                rows(c, x, list, &laps, current, running, 24.0);
            }
        }
        Size::L => {
            c.text("Cronómetro", Rect::new(r.x, r.y, r.w, 16.0), &x.label());
            c.text(&text, Rect::new(r.x, r.y + 22.0, r.w, 72.0), &big(60.0).center());
            let y = r.y + 122.0;
            x.button(c, (r.center().0, y), 48.0, main, Cmd::Act(Action::StartStop), Some(accent));
            if started {
                x.pill(c, Rect::new(r.x, y - 16.0, 92.0, 32.0), "Reiniciar", Cmd::Act(Action::ResetStopwatch), false);
                if running {
                    x.pill(c, Rect::new(r.right() - 92.0, y - 16.0, 92.0, 32.0), "Vuelta", Cmd::Act(Action::Lap), false);
                }
            }
            let list = Rect::new(r.x + 2.0, r.y + 162.0, r.w - 4.0, r.h - 162.0);
            c.fill_round(Rect::new(list.x, list.y - 6.0, list.w, c.hairline()), 0.0, x.p.line);
            if laps.is_empty() {
                c.text("Pulsa Vuelta para comparar tiempos", list, &Text::new(12.0, x.p.text3).center());
            } else {
                rows(c, x, list, &laps, current, running, 26.0);
            }
        }
    }
}
fn rows(c: &Canvas, x: &Cx, r: Rect, laps: &[Duration], current: Duration, running: bool, high: f32) {
    let (best, worst) = (laps.iter().min(), laps.iter().max());
    let mark = laps.len() > 1 && best != worst;
    let live = (running || !current.is_zero()).then_some((laps.len() + 1, current));
    let all = live.into_iter().chain(laps.iter().copied().enumerate().rev().map(|(i, d)| (i + 1, d)));
    for (i, (n, d)) in all.take((r.h / high) as usize).enumerate() {
        let b = Rect::new(r.x, r.y + i as f32 * high, r.w, high);
        let color = match () {
            () if n > laps.len() => x.p.text2,
            () if mark && Some(&d) == best => x.p.accent,
            () if mark && Some(&d) == worst => x.p.danger,
            () => x.p.text,
        };
        c.text(&if x.size == Size::L { format!("Vuelta {n}") } else { n.to_string() }, b, &Text::new(12.0, x.p.text2).tabular());
        c.text(&lap(d), b, &Text::new(12.0, color).weight(Weight::Semibold).end().tabular());
    }
}
