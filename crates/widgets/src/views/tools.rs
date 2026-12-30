//! Calculadora, agua y respiración.
use crate::{calc::sign, model::Size, time::{Date, DAYS}, ui::{Cmd, Cx, Opt, PAD, RADIUS}};
use islet_gfx::{Canvas, Icon, Rect, Text, Weight};

// --- Calculadora ---

pub fn calculator(c: &Canvas, x: &mut Cx, all: Rect) {
    let (text, above) = (x.live.calc.text(), x.live.calc.above());
    let show = |c: &Canvas, r: Rect, most: f32| {
        let t = |s| Text::new(s, x.p.text).weight(Weight::Semibold).end().tabular();
        let w = c.measure(&text, 999.0, &t(most)).0;
        c.text(&text, r, &t(if w > r.w { (most * r.w / w).max(11.0) } else { most }));
    };
    let keys = |c: &Canvas, x: &mut Cx, r: Rect, rows: &[&str], gap: f32, size: f32| {
        for (row, b) in rows.iter().zip(r.rows(rows.len(), gap)) {
            for (k, b) in row.chars().zip(b.columns(row.chars().count(), gap)) {
                key(c, x, b, k, size);
            }
        }
    };
    match x.size {
        Size::S => {
            let r = all.inset(8.0);
            show(c, Rect::new(r.x + 6.0, r.y, r.w - 12.0, 20.0), 17.0);
            keys(c, x, Rect::new(r.x, r.y + 22.0, r.w, r.h - 22.0), &["789/", "456*", "123-", "0,=+"], 2.0, 13.0);
        }
        Size::M => {
            let r = all.inset(PAD);
            let l = Rect::new(r.x, r.y, 104.0, r.h);
            c.text(&above, Rect::new(l.x, l.y + 26.0, l.w, 18.0), &Text::new(12.0, x.p.text2).end().tabular());
            show(c, Rect::new(l.x, l.y + 44.0, l.w, 40.0), 30.0);
            keys(c, x, Rect::new(r.x + 118.0, r.y, r.w - 118.0, r.h), &["789/C", "456*<", "123-%", "0,~+="], 4.0, 14.0);
        }
        Size::L => {
            let r = all.inset(PAD);
            c.text(&above, Rect::new(r.x + 6.0, r.y, r.w - 12.0, 16.0), &Text::new(13.0, x.p.text2).end().tabular());
            show(c, Rect::new(r.x + 6.0, r.y + 14.0, r.w - 12.0, 44.0), 36.0);
            keys(c, x, Rect::new(r.x, r.y + 66.0, r.w, r.h - 66.0), &["C~%/", "789*", "456-", "123+", "0,<="], 6.0, 17.0);
        }
    }
}
fn key(c: &Canvas, x: &mut Cx, r: Rect, k: char, size: f32) {
    let cmd = Cmd::Calc(k);
    let (hot, down) = (x.hot(r) && x.down.is_none(), x.down == Some(&cmd));
    let op = matches!(k, '+' | '-' | '*' | '/');
    let active = op && x.live.calc.op() == Some(k);
    let radius = (r.h / 2.0).min(12.0);
    let mut bg = match k {
        '=' => x.p.accent,
        _ if active => x.p.text,
        _ if op => x.p.accent.alpha(0.18),
        '0'..='9' | ',' => x.p.fill,
        _ => x.p.fill2,
    };
    if hot || down {
        bg = if k == '=' { bg.mix(x.p.text, 0.14) } else if active { bg } else { bg.mix(x.p.text.alpha(0.20), if down { 0.8 } else { 0.4 }) };
    }
    c.fill_round(r, radius, bg);
    let ink = match k {
        '=' => x.p.on_accent,
        _ if active => x.p.bg,
        _ if op => x.p.accent,
        _ => x.p.text,
    };
    let name = match k {
        '~' => "±".to_owned(),
        '<' => "⌫".to_owned(),
        k => sign(k).to_string(),
    };
    c.text(&name, r, &Text::new(if op || k == '=' { size * 1.18 } else { size }, ink).weight(Weight::Semibold).center());
    x.hit(r, cmd);
}

// --- Agua ---

pub fn water(c: &Canvas, x: &mut Cx, all: Rect) {
    let r = all.inset(PAD);
    let today = x.now.local.date;
    let l = x.now.local;
    x.wake(86_400.0 - (l.hour as f64 * 3600.0 + l.minute as f64 * 60.0 + l.second as f64) + 0.05);
    let (n, goal) = (x.water.on(today), x.water.goal.max(1));
    let k = (n as f32 / goal as f32).min(1.0);
    let blue = x.p.rain;
    // El vaso es la propia tarjeta (o su mitad izquierda): el nivel sube con cada uno.
    let glass = if x.size == Size::M { all.inset(8.0) } else { all };
    let glass = Rect { w: if x.size == Size::M { 140.0 } else { glass.w }, ..glass };
    let (base, round) = (glass.bottom(), if x.size == Size::M { RADIUS - 8.0 } else { RADIUS });
    if x.size == Size::M {
        c.fill_round(glass, round, x.p.fill);
    }
    let top = base - (glass.h - 8.0) * k * if x.size == Size::L { 0.55 } else { 0.94 };
    if n > 0 {
        c.clip_round(glass, round, |c| {
            for (phase, high, a) in [(0.0f32, 5.0, 0.16), (2.4, 4.0, 0.26)] {
                let wave: Vec<_> = (0..=32).map(|i| { let u = i as f32 / 32.0; (glass.x + glass.w * u, top + high * (u * std::f32::consts::TAU * glass.w / 156.0 * 0.9 + phase).sin()) }).collect();
                c.area(&wave, base, blue.alpha(a + 0.10), blue.alpha(a));
            }
        });
    }
    let done = n >= goal;
    let caption = if done { "Meta cumplida".into() } else { format!("de {goal} vasos") };
    let number = |s: f32| Text::new(s, x.p.text).weight(Weight::Semibold).tabular();
    let buttons = |c: &Canvas, x: &mut Cx, r: Rect| {
        let y = r.bottom() - 17.0;
        x.button(c, (r.right() - 17.0, y), 34.0, Icon::Plus, Cmd::Water(1), Some(x.p.accent));
        if n > 0 {
            x.button(c, (r.right() - 53.0, y), 30.0, Icon::Minus, Cmd::Water(-1), None);
        }
    };
    let left = |c: &Canvas, x: &mut Cx, r: Rect| {
        c.icon(Icon::Drop, Rect::new(r.x - 1.0, r.y - 1.0, 17.0, 17.0), blue);
        c.text("Agua", Rect::new(r.x + 21.0, r.y, 80.0, 16.0), &x.label());
        c.text(&n.to_string(), Rect::new(r.x - 1.0, r.y + 22.0, r.w, 48.0), &number(42.0));
        c.text(&caption, Rect::new(r.x, r.y + 68.0, r.w, 16.0), &Text::new(12.0, x.p.text));
        buttons(c, x, r);
    };
    match x.size {
        Size::S => left(c, x, r),
        Size::M => {
            left(c, x, Rect::new(r.x, r.y, 128.0, r.h));
            week(c, x, Rect::new(r.x + 158.0, r.y, r.w - 158.0, r.h), today, goal);
        }
        Size::L => {
            c.icon(Icon::Drop, Rect::new(r.x, r.y + 1.0, 19.0, 19.0), blue);
            c.text("Agua", Rect::new(r.x + 25.0, r.y, 100.0, 22.0), &Text::new(15.0, x.p.text).weight(Weight::Semibold));
            c.text(&n.to_string(), Rect::new(r.x - 2.0, r.y + 28.0, 120.0, 72.0), &number(64.0));
            c.text(&caption, Rect::new(r.x, r.y + 100.0, 140.0, 18.0), &Text::new(13.0, x.p.text2));
            week(c, x, Rect::new(r.right() - 148.0, r.y + 2.0, 148.0, 118.0), today, goal);
            // Un punto por vaso de la meta.
            let cols = goal.min(10) as usize;
            let w = ((r.w - (cols - 1) as f32 * 6.0) / cols as f32).min(40.0);
            for i in 0..goal as usize {
                let b = Rect::new(r.x + (i % cols) as f32 * (w + 6.0), r.y + 142.0 + (i / cols) as f32 * 44.0, w, 38.0);
                let full = i < n as usize;
                c.fill_round(b, 9.0, if full { blue.alpha(0.30) } else { x.p.fill });
                c.icon(Icon::Drop, b.centered(18.0, 18.0), if full { blue } else { x.p.text3 });
            }
            c.text("Meta", Rect::new(r.x + 2.0, r.bottom() - 32.0, 34.0, 30.0), &Text::new(12.0, x.p.text2));
            x.button(c, (r.x + 52.0, r.bottom() - 17.0), 26.0, Icon::Minus, Cmd::Goal(-1), None);
            c.text(&goal.to_string(), Rect::centered_at(r.x + 80.0, r.bottom() - 17.0, 28.0, 20.0), &Text::new(13.0, x.p.text).weight(Weight::Semibold).center().tabular());
            x.button(c, (r.x + 108.0, r.bottom() - 17.0), 26.0, Icon::Plus, Cmd::Goal(1), None);
            buttons(c, x, r);
        }
    }
}
fn week(c: &Canvas, x: &Cx, r: Rect, today: Date, goal: u8) {
    let days: Vec<(Date, u8)> = (0..7).rev().map(|i| Date::from_days(today.days() - i)).map(|d| (d, x.water.on(d))).collect();
    let top = days.iter().map(|d| d.1).max().unwrap_or(0).max(goal) as f32;
    let plot = Rect::new(r.x, r.y + 2.0, r.w, r.h - 22.0);
    let y = c.snap(plot.bottom() - plot.h * goal as f32 / top);
    for ((d, n), b) in days.iter().zip(plot.columns(7, 6.0)) {
        c.fill_round(b, b.w / 2.0, x.p.fill);
        let h = b.h * *n as f32 / top;
        if *n > 0 {
            let h = h.max(b.w);
            c.fill_round(Rect::new(b.x, b.bottom() - h, b.w, h), b.w / 2.0, if *d == today { x.p.rain } else { x.p.rain.alpha(0.55) });
        }
        let name = DAYS[d.weekday()];
        let l = if name == "miércoles" { "X".into() } else { name[..1].to_uppercase() };
        c.text(&l, Rect::new(b.x - 4.0, plot.bottom() + 5.0, b.w + 8.0, 16.0), &Text::new(11.0, if *d == today { x.p.text } else { x.p.text2 }).weight(Weight::Semibold).center());
    }
    if y > plot.y + 2.0 {
        c.fill_round(Rect::new(plot.x, y, plot.w, 1.0), 0.0, x.p.text3.alpha(0.6));
    }
}

// --- Respiración ---

pub struct Rhythm {
    pub name: &'static str,
    /// Inhalar, sostener, exhalar, sostener.
    pub times: [f32; 4],
}
pub const RHYTHMS: [Rhythm; 3] = [
    Rhythm { name: "Equilibrio", times: [5.0, 0.0, 5.0, 0.0] },
    Rhythm { name: "Calma", times: [4.0, 7.0, 8.0, 0.0] },
    Rhythm { name: "Caja", times: [4.0, 4.0, 4.0, 4.0] },
];
/// Tres minutos y vuelve al reposo.
const SESSION: f32 = 180.0;
/// En el segundo `t`: cuánto está abierto (0..1), qué hacer y cuántos segundos quedan. `None`: terminó.
fn phase(r: &Rhythm, t: f32) -> Option<(f32, &'static str, u32)> {
    let round: f32 = r.times.iter().sum();
    // Termina con la ronda completa, no a media exhalación.
    if t >= (SESSION / round).ceil() * round {
        return None;
    }
    let mut u = t % round;
    for (i, d) in r.times.iter().enumerate() {
        if u < *d {
            let k = u / d;
            let ease = k * k * (3.0 - 2.0 * k);
            let (open, text) = [(ease, "Inhala"), (1.0, "Sostén"), (1.0 - ease, "Exhala"), (0.0, "Sostén")][i];
            return Some((open, text, (d - u).ceil() as u32));
        }
        u -= d;
    }
    Some((0.0, "Inhala", 1))
}
pub fn breathe(c: &Canvas, x: &mut Cx, r: Rect) {
    let which = (x.o.rhythm as usize).min(RHYTHMS.len() - 1);
    let rhythm = &RHYTHMS[which];
    let now = x.live.breathe.map(|b| x.now.inst.saturating_duration_since(b).as_secs_f32()).and_then(|t| phase(rhythm, t));
    if now.is_some() {
        // Sin animaciones, basta con cambiar de segundo.
        x.wake(if x.still { 0.25 } else { 0.0 });
    } else {
        x.live.breathe = None;
    }
    let steps = rhythm.times.iter().filter(|t| **t > 0.0).map(|t| format!("{t:.0}")).collect::<Vec<_>>().join(" – ");
    let flower = |c: &Canvas, x: &mut Cx, o: (f32, f32), max: f32| {
        let open = now.map_or(0.62, |n| n.0);
        let k = max * (0.52 + 0.48 * open);
        // Seis pétalos que se abren al inhalar.
        for i in 0..6 {
            let (s, q) = (i as f32 * 60.0 + open * 40.0).to_radians().sin_cos();
            c.circle((o.0 + s * k * 0.40, o.1 + q * k * 0.40), k * 0.58, x.p.accent.alpha(0.15));
        }
        c.circle(o, k * 0.50, x.p.accent.alpha(if x.p.dark { 0.55 } else { 0.85 }));
        let ink = if x.p.dark { x.p.text } else { x.p.on_accent };
        match now {
            Some((_, _, left)) => c.text(&left.to_string(), Rect::centered_at(o.0, o.1, 60.0, 40.0), &Text::new((max * 0.34).max(15.0), ink).weight(Weight::Semibold).center().tabular()),
            None => { let s = max * 0.34; c.icon(Icon::Play, Rect::centered_at(o.0 + s * 0.04, o.1, s, s), ink) }
        }
        x.hit(Rect::centered_at(o.0, o.1, max * 2.0, max * 2.0), Cmd::Breathe);
    };
    let word = now.map_or("Respira", |n| n.1);
    let pick = |i: usize| (RHYTHMS[i].name, Cmd::Set(Opt::Rhythm(i as u8)), i == which);
    match x.size {
        Size::S => {
            flower(c, x, (r.center().0, r.y + 52.0), 52.0);
            c.text(word, Rect::new(r.x, r.bottom() - 18.0, r.w, 18.0), &Text::new(13.0, x.p.text).weight(Weight::Semibold).center());
        }
        Size::M => {
            flower(c, x, (r.x + 62.0, r.center().1), 62.0);
            let l = Rect::new(r.x + 144.0, r.y, r.w - 144.0, r.h);
            c.text(word, Rect::new(l.x, l.y - 1.0, l.w, 24.0), &Text::new(17.0, x.p.text).weight(Weight::Semibold));
            for (i, k) in RHYTHMS.iter().enumerate() {
                let b = Rect::new(l.x - 8.0, l.y + 36.0 + i as f32 * 31.0, l.w + 8.0, 29.0);
                let on = i == which;
                if on {
                    c.fill_round(b, 9.0, x.p.fill2);
                } else {
                    x.soft(c, b, 9.0, Cmd::Set(Opt::Rhythm(i as u8)));
                }
                c.text(k.name, b.inset_xy(9.0, 0.0), &Text::new(12.0, if on { x.p.text } else { x.p.text2 }).weight(Weight::Semibold));
                let t = k.times.iter().filter(|t| **t > 0.0).map(|t| format!("{t:.0}")).collect::<Vec<_>>().join("-");
                c.text(&t, b.inset_xy(9.0, 0.0), &Text::new(11.0, x.p.text2).end().tabular());
            }
        }
        Size::L => {
            flower(c, x, (r.center().0, r.y + 104.0), 104.0);
            c.text(word, Rect::new(r.x, r.y + 212.0, r.w, 26.0), &Text::new(19.0, x.p.text).weight(Weight::Semibold).center());
            c.text(&format!("{steps} segundos"), Rect::new(r.x, r.y + 236.0, r.w, 18.0), &Text::new(12.0, x.p.text2).center());
            x.segments(c, Rect::new(r.x, r.bottom() - 32.0, r.w, 32.0), &[pick(0), pick(1), pick(2)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respirar() {
        let caja = &RHYTHMS[2];
        assert_eq!(phase(caja, 0.0).map(|p| (p.0, p.1, p.2)), Some((0.0, "Inhala", 4)));
        assert_eq!(phase(caja, 5.0).map(|p| (p.0, p.1, p.2)), Some((1.0, "Sostén", 3)));
        assert_eq!(phase(caja, 13.0).map(|p| (p.0, p.1)), Some((0.0, "Sostén")));
        assert!(phase(caja, 179.0).is_some() && phase(caja, 193.0).is_none());
        // Nunca salta: entre dos cuadros seguidos cambia poco.
        for r in &RHYTHMS {
            let v: Vec<f32> = (0..3000).map_while(|i| phase(r, i as f32 / 60.0)).map(|p| p.0).collect();
            assert!(v.windows(2).all(|w| (w[0] - w[1]).abs() < 0.02), "{}", r.name);
        }
    }
}
