//! Clima, sistema y batería.
use super::sky::sky;
use crate::{model::{Action, Kind, Size, Weather}, store::Metric, time::clock, ui::{graph, Cmd, Cx, PAD, RADIUS}};
use islet_core::SystemStats;
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};

// --- Clima ---

pub fn weather(c: &Canvas, x: &mut Cx, r: Rect) {
    x.hit(r.inset(-PAD), Cmd::Act(Action::Open(Kind::Weather)));
    let d = x.d;
    let Some(w) = &d.weather else { return x.empty(c, r, Icon::Cloud, "Elige tu ciudad en Clima para ver el tiempo aquí") };
    c.layer(if w.stale { 0.6 } else { 1.0 }, |c| {
        let deg = |t: f32| d.units.short(t);
        let limits = |c: &Canvas, r: Rect, end: bool| {
            if let (Some(a), Some(b)) = (w.high, w.low) {
                let t = Text::new(12.0, x.p.text2).weight(Weight::Medium).tabular();
                c.text(&format!("↑{}  ↓{}", deg(a), deg(b)), r, &if end { t.end() } else { t });
            }
        };
        let big = |size: f32| Text::new(size, x.p.text).weight(Weight::Semibold).tabular();
        match x.size {
            Size::S => {
                c.text(&w.place, Rect::new(r.x, r.y, r.w - 38.0, 16.0), &x.label());
                sky(c, x.p, w.sky, w.is_day, Rect::new(r.right() - 34.0, r.y, 34.0, 34.0));
                c.text(&deg(w.temp), Rect::new(r.x - 2.0, r.y + 32.0, r.w, 52.0), &big(46.0));
                c.text(&w.text, Rect::new(r.x, r.bottom() - 34.0, r.w, 17.0), &Text::new(12.0, x.p.text).weight(Weight::Medium));
                limits(c, Rect::new(r.x, r.bottom() - 16.0, r.w, 16.0), false);
            }
            Size::M => {
                head(c, x, w, Rect::new(r.x, r.y - 2.0, r.w, 58.0));
                limits(c, Rect::new(r.x + 96.0, r.y + 38.0, 120.0, 16.0), false);
                hours(c, x, w, Rect::new(r.x - 4.0, r.bottom() - 58.0, r.w + 8.0, 58.0), 6);
            }
            Size::L => {
                head(c, x, w, Rect::new(r.x, r.y - 2.0, r.w, 58.0));
                let more: Vec<String> = [w.feels.map(|f| format!("Sensación {}", deg(f))), w.wind.map(|v| format!("Viento {}", d.units.wind(v)))].into_iter().flatten().collect();
                c.text(&more.join("  ·  "), Rect::new(r.x + 96.0, r.y + 38.0, r.w - 96.0, 16.0), &Text::new(12.0, x.p.text2));
                rule(c, x, r, r.y + 68.0);
                hours(c, x, w, Rect::new(r.x - 4.0, r.y + 78.0, r.w + 8.0, 60.0), 7);
                rule(c, x, r, r.y + 148.0);
                days(c, x, w, Rect::new(r.x, r.y + 154.0, r.w, r.h - 152.0));
            }
        }
    });
}
fn rule(c: &Canvas, x: &Cx, r: Rect, y: f32) {
    c.fill_round(Rect::new(r.x, c.snap(y), r.w, c.hairline()), 0.0, x.p.line);
}
fn head(c: &Canvas, x: &Cx, w: &Weather, r: Rect) {
    c.text(&x.d.units.short(w.temp), Rect::new(r.x - 2.0, r.y, 98.0, 58.0), &Text::new(48.0, x.p.text).weight(Weight::Semibold).tabular());
    c.text(&w.place, Rect::new(r.x + 96.0, r.y + 4.0, r.w - 150.0, 16.0), &Text::new(13.0, x.p.text).weight(Weight::Semibold));
    c.text(&w.text, Rect::new(r.x + 96.0, r.y + 22.0, r.w - 150.0, 16.0), &Text::new(12.0, x.p.text2));
    sky(c, x.p, w.sky, w.is_day, Rect::new(r.right() - 46.0, r.y + 4.0, 44.0, 44.0));
}
fn hours(c: &Canvas, x: &Cx, w: &Weather, r: Rect, n: usize) {
    for (h, b) in w.hours.iter().zip(r.columns(n, 0.0)) {
        let name = if x.d.h24 { clock(h.hour, 0, true) } else { format!("{} {}", (h.hour + 11) % 12 + 1, if h.hour < 12 { "am" } else { "pm" }) };
        c.text(&name, Rect::new(b.x, b.y, b.w, 15.0), &Text::new(11.0, x.p.text2).center().tabular());
        sky(c, x.p, h.sky, h.is_day, Rect::new(b.x, b.y + 18.0, b.w, 21.0));
        c.text(&x.d.units.short(h.temp), Rect::new(b.x, b.bottom() - 16.0, b.w, 16.0), &Text::new(12.0, x.p.text).weight(Weight::Semibold).center().tabular());
    }
}
fn days(c: &Canvas, x: &Cx, w: &Weather, r: Rect) {
    let list = &w.days[..w.days.len().min(5)];
    let (low, high) = list.iter().fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(d.low), b.max(d.high)));
    for (d, b) in list.iter().zip(r.rows(5, 0.0)) {
        c.text(&d.name, Rect::new(b.x, b.y, 40.0, b.h), &Text::new(12.0, x.p.text).weight(Weight::Semibold));
        sky(c, x.p, d.sky, true, Rect::new(b.x + 40.0, b.y, 24.0, b.h).centered(20.0, 20.0));
        if let Some(p) = d.rain.filter(|p| *p >= 10) {
            c.text(&format!("{p} %"), Rect::new(b.x + 68.0, b.y, 36.0, b.h), &Text::new(11.0, x.p.rain).weight(Weight::Medium).tabular());
        }
        let t = Text::new(12.0, x.p.text2).weight(Weight::Medium).tabular();
        c.text(&x.d.units.short(d.low), Rect::new(b.x + 104.0, b.y, 32.0, b.h), &t.end());
        c.text(&x.d.units.short(d.high), Rect::new(b.right() - 32.0, b.y, 32.0, b.h), &t.color(x.p.text).end());
        let track = Rect::new(b.x + 146.0, b.center().1 - 2.5, b.w - 146.0 - 40.0, 5.0);
        c.fill_round(track, 2.5, x.p.fill2);
        let k = |v: f32| track.x + track.w * (v - low) / (high - low).max(1.0);
        let (a, z) = (k(d.low), k(d.high).max(k(d.low) + 5.0));
        c.fill_gradient(Rect::new(a, track.y, z - a, 5.0), 2.5, x.p.rain, x.p.gold, 0.0);
    }
}

// --- Sistema ---

fn percent(v: f32) -> String {
    format!("{} %", (v * 100.0).round() as i32)
}
/// "2,4 MB/s"
fn speed(v: f64) -> String {
    let (n, u) = if v >= 1e9 { (v / 1e9, "GB/s") } else if v >= 1e6 { (v / 1e6, "MB/s") } else { (v / 1e3, "KB/s") };
    if n < 10.0 && u != "KB/s" { format!("{n:.1} {u}").replace('.', ",") } else { format!("{} {u}", n.round()) }
}
struct Reading {
    name: &'static str,
    value: String,
    note: String,
    line: Vec<f32>,
    color: Color,
}
fn reading(x: &Cx, m: Metric) -> Reading {
    let s = &x.d.stats;
    let last = s.last().cloned().unwrap_or_default();
    let line = |f: fn(&SystemStats) -> f32| s.iter().map(f).collect::<Vec<_>>();
    let hot = |v: f32| if v >= 0.9 { x.p.danger } else { x.p.accent };
    match m {
        Metric::Cpu => Reading { name: "Procesador", value: percent(last.cpu), note: String::new(), line: line(|s| s.cpu), color: hot(last.cpu) },
        Metric::Gpu => Reading { name: "Gráficos", value: last.gpu.map_or(if last.gpu_waits { "Midiendo…" } else { "Sin dato" }.into(), percent), note: String::new(), line: s.iter().skip_while(|s| s.gpu_waits).map(|s| s.gpu.unwrap_or(0.0)).collect(), color: hot(last.gpu.unwrap_or(0.0)) },
        Metric::Memory => {
            let note = format!("{:.1} de {:.0} GB", last.memory_used_gb, last.memory_total_gb).replace('.', ",");
            Reading { name: "Memoria", value: percent(last.memory), note, line: line(|s| s.memory), color: hot(last.memory) }
        }
        Metric::Net => {
            // Escala propia, con un piso: sin él, unos bytes de fondo parecerían una descarga.
            let top = s.iter().map(|s| s.net_down).fold(200_000.0, f64::max) * 1.1;
            Reading { name: "Red", value: speed(last.net_down), note: format!("↑ {}", speed(last.net_up)), line: s.iter().map(|s| (s.net_down / top) as f32).collect(), color: x.p.accent }
        }
    }
}
pub fn system(c: &Canvas, x: &mut Cx, all: Rect) {
    x.hit(all, Cmd::Act(Action::Open(Kind::System)));
    let r = all.inset(PAD);
    if x.d.stats.is_empty() {
        return x.empty(c, r, Icon::Chart, "Midiendo…");
    }
    let icon = |m| match m { Metric::Cpu => Icon::Cpu, Metric::Gpu => Icon::Gpu, Metric::Memory => Icon::Memory, Metric::Net => Icon::Globe };
    let big = |size: f32| Text::new(size, x.p.text).weight(Weight::Semibold).tabular();
    match x.size {
        Size::S => {
            let v = reading(x, x.o.metric);
            c.clip_round(all, RADIUS, |c| graph(c, Rect::new(all.x - 2.0, all.y + 82.0, all.w + 4.0, all.h - 84.0), &v.line, 40, v.color, 2.0));
            c.icon(icon(x.o.metric), Rect::new(r.x, r.y - 1.0, 18.0, 18.0), v.color);
            c.text(v.name, Rect::new(r.x + 24.0, r.y, r.w - 24.0, 16.0), &x.label());
            let size = if x.o.metric == Metric::Net { 24.0 } else { 34.0 };
            c.text(&v.value, Rect::new(r.x - 1.0, r.y + 22.0, r.w + 6.0, 40.0), &big(size));
            if !v.note.is_empty() {
                c.text(&v.note, Rect::new(r.x, r.y + 60.0, r.w, 16.0), &Text::new(11.0, x.p.text2).tabular());
            }
        }
        Size::M => {
            for (m, b) in [Metric::Cpu, Metric::Gpu, Metric::Memory].into_iter().zip(Rect::new(r.x, r.y, 210.0, r.h).columns(3, 0.0)) {
                let v = reading(x, m);
                let o = (b.center().0, r.y + 48.0);
                let k = v.line.last().copied().unwrap_or(0.0);
                x.ring(c, o, 29.0, 6.5, k, v.color);
                let gone = m == Metric::Gpu && x.d.stats.last().is_some_and(|s| s.gpu.is_none());
                c.text(&if gone { "–".into() } else { format!("{}", (k * 100.0).round() as i32) }, Rect::centered_at(o.0, o.1, 50.0, 24.0), &big(16.0).center());
                c.text(["CPU", "GPU", "RAM"][m as usize], Rect::new(b.x, r.y + 94.0, b.w, 16.0), &x.label().center());
            }
            let n = Rect::new(r.x + 222.0, r.y, r.w - 222.0, r.h);
            let s = x.d.stats.last().cloned().unwrap_or_default();
            for (i, (icon, v, line)) in [(Icon::ArrowDown, s.net_down, true), (Icon::ArrowUp, s.net_up, false)].into_iter().enumerate() {
                let y = n.y + 18.0 + i as f32 * 54.0;
                c.icon(icon, Rect::new(n.x - 2.0, y, 15.0, 15.0), if line { x.p.accent } else { x.p.rain });
                c.text(&speed(v), Rect::new(n.x - 1.0, y + 17.0, n.w + 8.0, 18.0), &big(13.0));
                c.text(if line { "Bajada" } else { "Subida" }, Rect::new(n.x + 16.0, y, n.w - 12.0, 15.0), &Text::new(11.0, x.p.text2));
            }
        }
        Size::L => {
            for (i, (m, b)) in [Metric::Cpu, Metric::Gpu, Metric::Memory, Metric::Net].into_iter().zip(Rect::new(r.x, r.y - 4.0, r.w, r.h + 8.0).rows(4, 0.0)).enumerate() {
                let v = reading(x, m);
                if i > 0 {
                    rule(c, x, r, b.y);
                }
                let b = b.inset_xy(0.0, 8.0);
                c.icon(icon(m), Rect::new(b.x, b.y + 1.0, 16.0, 16.0), v.color);
                c.text(v.name, Rect::new(b.x + 22.0, b.y, 100.0, 18.0), &x.label());
                c.text(&v.value, Rect::new(b.x, b.y + 18.0, 118.0, 30.0), &big(22.0));
                if !v.note.is_empty() {
                    c.text(&v.note, Rect::new(b.x, b.bottom() - 12.0, 118.0, 14.0), &Text::new(11.0, x.p.text2).tabular());
                }
                let g = Rect::new(b.x + 126.0, b.y + 2.0, b.w - 126.0, b.h - 4.0);
                c.fill_round(Rect::new(g.x, g.bottom(), g.w, c.hairline()), 0.0, x.p.line);
                graph(c, g, &v.line, 60, v.color, 1.8);
            }
        }
    }
}

// --- Batería ---

fn level(x: &Cx, percent: u8, charging: bool) -> Color {
    match percent {
        _ if charging => x.p.accent,
        0..=10 => x.p.danger,
        11..=20 => x.p.warn,
        _ => x.p.accent,
    }
}
pub fn battery(c: &Canvas, x: &mut Cx, r: Rect) {
    let d = x.d;
    if d.battery.is_none() && d.devices.is_empty() {
        return x.empty(c, r, Icon::Battery, "Aquí verás la batería de tu equipo y la de tus audífonos");
    }
    let left = |b: &islet_core::Battery| {
        let time = b.minutes_left.map(|m| if m >= 60 { format!("{} h {:02} min", m / 60, m % 60) } else { format!("{m} min") });
        match (b.charging, time) {
            (true, _) if b.percent >= 100 => "Carga completa".into(),
            (true, Some(t)) => format!("Lista en {t}"),
            (true, None) => "Cargando".into(),
            (false, Some(t)) => format!("Quedan {t}"),
            (false, None) => "Con batería".into(),
        }
    };
    let ring = |c: &Canvas, o: (f32, f32), k: f32, w: f32, percent: u8, charging: bool, size: f32| {
        let color = level(x, percent, charging);
        x.ring(c, o, k, w, percent as f32 / 100.0, color);
        let up = if charging { size * 0.28 } else { 0.0 };
        c.text(&percent.to_string(), Rect::centered_at(o.0, o.1 - up, k * 2.0, size * 1.4), &Text::new(size, x.p.text).weight(Weight::Semibold).center().tabular());
        if charging {
            c.icon(Icon::Bolt, Rect::centered_at(o.0, o.1 + size * 0.56, size * 0.62, size * 0.62), color);
        }
    };
    let row = |c: &Canvas, b: Rect, name: &str, percent: u8, charging: bool| {
        let y = b.center().1;
        c.text(name, Rect::new(b.x, y - 17.0, b.w - 52.0, 18.0), &Text::new(12.0, x.p.text).weight(Weight::Medium));
        c.text(&format!("{percent} %"), Rect::new(b.right() - 48.0, y - 17.0, 48.0, 18.0), &Text::new(12.0, x.p.text2).weight(Weight::Semibold).end().tabular());
        x.bar(c, Rect::new(b.x, y + 6.0, b.w, 5.0), percent as f32 / 100.0, level(x, percent, charging));
    };
    // Un equipo de escritorio enseña el primer aparato en grande.
    let main = d.battery.as_ref().map(|b| (b.percent, b.charging, "Este equipo".to_owned(), left(b)));
    let skip = usize::from(main.is_none());
    let (percent, charging, name, text) = main.unwrap_or_else(|| { let v = &d.devices[0]; (v.percent, v.charging, v.name.clone(), String::new()) });
    let rest = &d.devices[skip..];
    match x.size {
        Size::S => {
            ring(c, (r.center().0, r.y + 48.0), 42.0, 8.0, percent, charging, 26.0);
            c.text(if text.is_empty() { &name } else { &text }, Rect::new(r.x - 8.0, r.bottom() - 18.0, r.w + 16.0, 18.0), &Text::new(12.0, x.p.text2).center());
        }
        Size::M => {
            ring(c, (r.x + 58.0, r.center().1), 50.0, 9.0, percent, charging, 30.0);
            let l = Rect::new(r.x + 132.0, r.y, r.w - 132.0, r.h);
            if rest.is_empty() {
                c.text(&name, Rect::new(l.x, r.center().1 - 22.0, l.w, 22.0), &Text::new(16.0, x.p.text).weight(Weight::Semibold));
                c.text(&text, Rect::new(l.x, r.center().1 + 2.0, l.w, 18.0), &Text::new(12.0, x.p.text2));
                return;
            }
            c.text(if text.is_empty() { &name } else { &text }, Rect::new(l.x, l.y, l.w, 16.0), &x.label());
            for (v, b) in rest.iter().zip(Rect::new(l.x, l.y + 24.0, l.w, l.h - 22.0).rows(3, 0.0)) {
                row(c, b, &v.name, v.percent, v.charging);
            }
        }
        Size::L => {
            ring(c, (r.x + 62.0, r.y + 62.0), 54.0, 10.0, percent, charging, 34.0);
            c.text(&name, Rect::new(r.x + 140.0, r.y + 38.0, r.w - 140.0, 24.0), &Text::new(17.0, x.p.text).weight(Weight::Semibold));
            c.text(&text, Rect::new(r.x + 140.0, r.y + 64.0, r.w - 140.0, 18.0), &Text::new(13.0, x.p.text2));
            rule(c, x, r, r.y + 138.0);
            let l = Rect::new(r.x, r.y + 146.0, r.w, r.h - 146.0);
            if rest.is_empty() {
                return x.empty(c, l, Icon::Headphones, "Tus audífonos y otros aparatos inalámbricos aparecerán aquí");
            }
            for (v, b) in rest.iter().zip(l.rows(4, 0.0)) {
                row(c, b, &v.name, v.percent, v.charging);
            }
        }
    }
}
