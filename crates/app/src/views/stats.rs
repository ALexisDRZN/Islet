//! Sistema: procesador, gráficos, memoria y red del último minuto.
use crate::{state::{Meter, State}, fmt, views::running, ui::{id, Cmd, Cx, RADIUS}};
use islet_core::SystemStats;
use islet_gfx::{Color, Icon, Rect, Weight};

const FPS: f32 = 44.0;

pub fn height(s: &State) -> f32 {
    running::height(s) + 2.0 * 96.0 + 8.0 + 8.0 + FPS
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    running::draw(cx, &mut r);
    let foot = r.cut_bottom(FPS);
    r.cut_bottom(8.0);
    fps(cx, foot);
    let (p, s, h) = (cx.p, &cx.s.stats, &cx.s.stats_history);
    let mut rows = r.rows(2, 8.0);
    let (Some(a), Some(b)) = (rows.next(), rows.next()) else { return };
    let cells: Vec<Rect> = a.columns(2, 8.0).chain(b.columns(2, 8.0)).collect();
    let line = |f: fn(&SystemStats) -> f32| h.iter().map(f).collect::<Vec<f32>>();
    let (cpu, mem) = (fmt::percent(s.cpu).to_string(), fmt::percent(s.memory).to_string());
    tile(cx, cells[0], Icon::Cpu, "Procesador", num(!h.is_empty(), &cpu), "", &line(|s| s.cpu));
    let gpu = s.gpu.filter(|_| !h.is_empty()).map(|g| fmt::percent(g).to_string());
    let heat = cx.s.gpu.as_ref().map(|g| [g.celsius.map(|c| format!("{c} °C")), g.watts.map(|w| format!("{} W", w.round() as u32))].into_iter().flatten().collect::<Vec<_>>().join(" · ")).unwrap_or_default();
    let sub = if gpu.is_some() || h.is_empty() { heat.as_str() } else if s.gpu_waits { "Midiendo…" } else { "Windows no lo informa" };
    tile(cx, cells[1], Icon::Gpu, "Gráficos", (gpu.as_deref().unwrap_or("–"), if gpu.is_some() { "%" } else { "" }), sub, &h.iter().skip_while(|s| s.gpu_waits).map(|s| s.gpu.unwrap_or(0.0)).collect::<Vec<_>>());
    let used = if s.memory_total_gb > 0.0 { format!("{:.1} de {:.1} GB", s.memory_used_gb, s.memory_total_gb) } else { String::new() };
    tile(cx, cells[2], Icon::Memory, "Memoria", num(!h.is_empty(), &mem), &used, &line(|s| s.memory));
    // Red: la escala es la del propio minuto, con un mínimo para que el ruido no parezca tráfico.
    let top = h.iter().fold(200_000.0f64, |m, s| m.max(s.net_down));
    let net: Vec<f32> = h.iter().map(|s| (s.net_down / top * 0.92) as f32).collect();
    let ((d, du), (u, uu)) = (fmt::speed(s.net_down), fmt::speed(s.net_up));
    let (now, up) = if h.is_empty() { (("–", ""), String::new()) } else { ((d.as_str(), du), format!("Subida {u} {uu}")) };
    tile(cx, cells[3], Icon::ArrowDown, "Red", now, &up, &net);
    if h.is_empty() {
        let t = cx.t(11.5, p.text3).end();
        cx.c.text("Midiendo…", cells[0].inset_xy(14.0, 0.0).offset(0.0, 26.0), &t);
    }
}

/// Interruptor de los FPS, con lo que implica encenderlo.
fn fps(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    let key = id("fps", 0);
    let f = &cx.s.fps;
    let h = cx.heat(key);
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.7));
    cx.button_hit(key, r, Cmd::Fps(!f.meter.on()));
    let mut k = r.inset_xy(13.0, 0.0);
    cx.toggle(key, k.cut_right(36.0), f.meter.on());
    k.cut_right(12.0);
    cx.c.icon(Icon::Gamepad, k.cut_left(18.0), if f.meter == Meter::Running { p.accent } else { p.text2 });
    k.cut_left(10.0);
    let running = f.sample.as_ref().filter(|_| f.meter == Meter::Running);
    if let Some(q) = running {
        let t = cx.t(20.0, p.text).weight(Weight::Semibold).tabular().end();
        let n = format!("{}", q.rate.fps.round() as u32);
        let w = cx.c.measure(&n, 80.0, &t).0;
        cx.c.text(&n, k.cut_right(w), &t);
        k.cut_right(12.0);
    }
    let (sub, c) = match (f.meter, running) {
        (Meter::Off, _) => ("Al encenderlo, Windows pide permiso de administrador. Solo cuenta cuadros.".to_owned(), p.text2),
        (Meter::Asking, _) => ("Acepta el permiso que muestra Windows".to_owned(), p.warn),
        (Meter::Declined, _) => ("No se dio el permiso, así que no se mide nada. Puedes volver a intentarlo.".to_owned(), p.warn),
        (Meter::Failed(n), _) => (format!("No se pudo medir (error {n}). Vuelve a intentarlo."), p.danger),
        (_, Some(q)) => {
            let low = q.rate.low_1.map_or(String::new(), |l| format!(" · 1 % bajo: {}", l.round() as u32));
            (format!("{} · {:.1} ms{low}", if q.app.is_empty() { "Al frente" } else { &q.app }, q.rate.frame_ms), p.text2)
        }
        _ => ("Midiendo. Abre un juego: el número aparece encima.".to_owned(), p.text2),
    };
    let mut two = k.centered(k.w, 33.0);
    cx.c.text("FPS en juegos", two.cut_top(17.0), &cx.t(12.5, p.text).weight(Weight::Medium));
    cx.c.text(&sub, two, &cx.t(11.5, c).tabular());
}

/// Sin muestras todavía, una raya en vez de un cero falso.
fn num(known: bool, v: &str) -> (&str, &'static str) {
    if known { (v, "%") } else { ("–", "") }
}

fn tile(cx: &mut Cx, r: Rect, icon: Icon, name: &str, (value, unit): (&str, &str), sub: &str, data: &[f32]) {
    let p = cx.p;
    let c = cx.c;
    cx.card(r);
    let plot = Rect::new(r.x, r.y + 42.0, r.w, r.h - 42.0);
    chart(cx, plot, r, data, p.accent);
    let mut k = Rect::new(r.x + 13.0, r.y + 10.0, r.w - 26.0, 20.0);
    let big = cx.t(20.0, if unit.is_empty() { p.text3 } else { p.text }).weight(Weight::Semibold).tabular();
    let small = cx.t(12.0, p.text2);
    if !unit.is_empty() {
        let w = c.measure(unit, 60.0, &small).0;
        c.text(unit, k.cut_right(w).offset(0.0, 2.8), &small);
        k.cut_right(3.0);
    }
    let w = c.measure(value, 120.0, &big).0;
    c.text(value, k.cut_right(w), &big);
    k.cut_right(8.0);
    c.icon(icon, k.cut_left(16.0), p.text2);
    k.cut_left(8.0);
    c.text(name, k, &cx.t(12.5, p.text).weight(Weight::Medium));
    if !sub.is_empty() {
        c.text(sub, Rect::new(r.x + 37.0, r.y + 28.0, r.w - 50.0, 16.0), &cx.t(11.0, p.text2).tabular());
    }
}

/// Segundos que abarca la gráfica.
const SPAN: f32 = 60.0;

/// Antigüedad de las últimas `n` muestras respecto a la última. Sin horas (imágenes de ejemplo), una por segundo.
fn ages(n: usize, times: &[f64]) -> Vec<f32> {
    match times.last() {
        Some(last) if times.len() >= n => times[times.len() - n..].iter().map(|t| (last - t) as f32).collect(),
        _ => (0..n).rev().map(|i| i as f32).collect(),
    }
}

fn chart(cx: &Cx, r: Rect, card: Rect, data: &[f32], color: Color) {
    if data.len() < 2 {
        return;
    }
    // Con la vista cerrada se mide cada 5 s y abierta cada segundo: cada punto va donde le toca por su hora.
    let age = ages(data.len(), &cx.ui.stats_at);
    let at = |i: usize| (r.right() - age[i] / SPAN * r.w, r.bottom() - 5.0 - data[i].clamp(0.0, 1.0) * (r.h - 8.0));
    let pts: Vec<(f32, f32)> = (0..data.len()).map(at).collect();
    let line = smooth(&pts, 4);
    cx.c.clip_round(card, RADIUS, |c| {
        c.area(&line, r.bottom(), color.alpha(0.26), color.alpha(0.02));
        c.polyline(&line, 1.6, color.alpha(0.95));
    });
}

/// Curva que pasa por los puntos sin rebasarlos: Hermite con pendientes limitadas.
fn smooth(p: &[(f32, f32)], n: usize) -> Vec<(f32, f32)> {
    let slope = |i: usize| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0).max(1e-3);
    let tangent = |i: usize| {
        if i == 0 || i + 1 == p.len() {
            return 0.0;
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let mut out = Vec::with_capacity(p.len() * n);
    out.push(p[0]);
    for i in 0..p.len() - 1 {
        let (h, a, b) = (p[i + 1].0 - p[i].0, tangent(i), tangent(i + 1));
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p[i].1 + (t3 - 2.0 * t2 + t) * h * a + (3.0 * t2 - 2.0 * t3) * p[i + 1].1 + (t3 - t2) * h * b;
            out.push((p[i].0 + h * t, y));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cada_muestra_en_su_hora() {
        assert_eq!(ages(3, &[10.0, 15.0, 16.0]), [6.0, 1.0, 0.0]);
        assert_eq!(ages(2, &[10.0, 15.0, 16.0]), [1.0, 0.0]);
        assert_eq!(ages(3, &[]), [2.0, 1.0, 0.0]);
    }
    #[test]
    fn curva_sin_rebases() {
        let p: Vec<(f32, f32)> = [5.0, 5.0, 40.0, 38.0, 2.0, 2.0].iter().enumerate().map(|(i, y)| (i as f32 * 4.0, *y)).collect();
        let s = smooth(&p, 6);
        assert!(s.iter().all(|q| q.1 >= 2.0 - 1e-3 && q.1 <= 40.0 + 1e-3));
        assert_eq!(s.len(), 31);
        assert!((s[30].1 - 2.0).abs() < 1e-3);
    }
}
