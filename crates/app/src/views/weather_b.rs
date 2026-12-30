//! Clima ampliado, debajo del de siempre: consejo, UV, aire, presión, lluvia próxima, sol y luna.
use crate::{fmt::percent, theme::Palette, ui::Cx};
use islet_gfx::{Canvas, Color, Icon, Rect, Weight};
use islet_online::sky::{moon, uv_text, Sky};
use std::sync::Arc;

const ADVICE: f32 = 40.0;
const TILE: f32 = 66.0;
const SUN: f32 = 104.0;
const GAP: f32 = 8.0;
const NOTE: f32 = 16.0;
/// Lo que ocupa de más, con su aire arriba.
pub const HEIGHT: f32 = GAP + ADVICE + GAP + TILE + GAP + SUN + GAP + NOTE;

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let (p, now) = (cx.p, cx.now.secs() as i64);
    r.cut_top(GAP);
    let Some(k) = cx.s.extra.sky.clone() else {
        cx.card(r);
        let text = match cx.s.extra.sky_error {
            _ if cx.s.config.offline => "«Sin internet» está encendido",
            Some(e) => e.message(),
            None => "Consultando UV, aire, presión y sol…",
        };
        return cx.c.text(text, r, &cx.t(12.5, p.text2).center());
    };
    let h24 = cx.s.config.clock_24h;
    let mut line = r.cut_top(ADVICE);
    r.cut_top(GAP);
    cx.c.fill_round(line, crate::ui::RADIUS, p.accent.alpha(0.10));
    line.cut_left(14.0);
    cx.c.icon(Icon::Sun, line.cut_left(16.0), p.accent);
    line.cut_left(10.0);
    let old = k.is_stale(now);
    let text = if old { format!("Datos de las {}: esperando nuevos", k.clock(k.observed_at, h24)) } else { k.advice(now, h24) };
    cx.c.text(&text, line, &cx.t(13.0, if old { p.warn } else { p.text }).weight(Weight::Medium));

    let list = tiles(&k, now);
    for ((title, value, sub), b) in list.iter().zip(r.cut_top(TILE).columns(4, GAP)) {
        cx.card(b);
        let mut q = b.inset_xy(12.0, 8.0);
        cx.c.text(title, q.cut_top(14.0), &cx.t(11.0, p.text2).weight(Weight::Medium));
        q.cut_top(1.0);
        cx.c.text(value, q.cut_top(21.0), &cx.t(16.0, p.text).weight(Weight::Semibold).tabular());
        cx.c.text(sub, q, &cx.t(11.0, p.text2));
    }
    r.cut_top(GAP);
    let mut row = r.cut_top(SUN);
    r.cut_top(GAP);
    let right = row.cut_right(176.0);
    row.cut_right(GAP);
    sun(cx, row, &k, now, h24);
    night(cx, right, now, k.place.lat < 0.0);
    let who = if k.air.is_some() { "Open-Meteo.com (CC BY 4.0) · Aire: índice europeo, de CAMS (Copernicus)" } else { "Open-Meteo.com (CC BY 4.0)" };
    cx.c.text(who, r, &cx.t(11.0, p.text3));
}

/// (nombre, valor, detalle)
fn tiles(k: &Arc<Sky>, now: i64) -> [(&'static str, String, String); 4] {
    let none = || "Sin dato".to_owned();
    let uv = k.uv.map_or((none(), String::new()), |u| (format!("{}", u.round() as i32), format!("{}{}", uv_text(u), k.uv_max.map_or(String::new(), |m| format!(" · máx. {}", m.round() as i32)))));
    let air = k.air.map_or((none(), String::new()), |a| (a.aqi.to_string(), a.text().to_owned()));
    let trend = match k.pressure_change {
        Some(c) if c >= 1.0 => "hPa · subiendo",
        Some(c) if c <= -1.0 => "hPa · bajando",
        Some(_) => "hPa · estable",
        None => "hPa",
    };
    let pressure = k.pressure.map_or((none(), String::new()), |v| (format!("{}", v.round() as i32), trend.to_owned()));
    let rain = rain(k, now);
    [("Índice UV", uv.0, uv.1), ("Calidad del aire", air.0, air.1), ("Presión", pressure.0, pressure.1), ("Lluvia próxima", rain.0, rain.1)]
}
/// Cuándo empieza y cuánto, con el detalle de 15 minutos y después por horas.
fn rain(k: &Sky, now: i64) -> (String, String) {
    let soon: Vec<_> = k.quarters.iter().filter(|q| q.time + 900 > now).collect();
    let later: Vec<_> = k.hours.iter().filter(|h| h.time + 3600 > now && h.time < now + 12 * 3600).collect();
    let chance = later.iter().filter_map(|h| h.chance).max();
    let most = chance.map_or(String::new(), |c| format!("hasta {c} % en 12 h"));
    if let Some(q) = soon.iter().find(|q| q.rain >= 0.1) {
        let mm: f32 = soon.iter().take_while(|s| s.time < q.time + 3600).map(|s| s.rain).sum();
        let away = (q.time - now) / 60;
        return (if away <= 0 { "Ahora".into() } else if away < 60 { format!("En {away} min") } else { format!("En {} h", (away + 30) / 60) }, format!("{mm:.1} mm en una hora"));
    }
    match later.iter().find(|h| h.rain >= 0.3) {
        Some(h) => (format!("En {} h", ((h.time - now) as f32 / 3600.0).round().max(1.0) as i32), most),
        None => ("No se ve".into(), most),
    }
}

fn gold(p: &Palette) -> Color {
    if p.dark { p.warn } else { Color::hex(0xE8960C) }
}
/// Por dónde va el sol (o la noche) entre su salida y su puesta.
fn sun(cx: &mut Cx, r: Rect, k: &Sky, now: i64, h24: bool) {
    let p = cx.p;
    cx.card(r);
    let Some(a) = k.sun_arc(now) else {
        return cx.c.text("Hoy el sol no sale o no se pone", r, &cx.t(12.5, p.text2).center());
    };
    let q = r.inset_xy(14.0, 10.0);
    let color = if a.is_day { gold(p) } else { night_color(p) };
    let base = q.bottom() - 21.0;
    let (cx0, half, tall) = (q.center().0, (q.w / 2.0 - 26.0).min(130.0), base - q.y - 9.0);
    let at = |f: f32| {
        let t = std::f32::consts::PI * (1.0 - f);
        (cx0 + half * t.cos(), base - tall * t.sin())
    };
    let arc = |from: f32, to: f32| (0..=40).map(|i| at(from + (to - from) * i as f32 / 40.0)).collect::<Vec<_>>();
    cx.c.polyline(&arc(0.0, 1.0), 2.0, color.alpha(0.22));
    let f = a.progress.clamp(0.0, 1.0);
    if f > 0.01 {
        cx.c.polyline(&arc(0.0, f), 2.4, color);
    }
    cx.c.fill_round(Rect::new(q.x, base, q.w, 1.0), 0.0, p.line);
    let dot = at(f);
    cx.c.circle(dot, 9.0, color.alpha(0.22));
    cx.c.circle(dot, 5.0, color);
    let left = (a.to - now).max(0) / 60;
    let rest = if left >= 60 { format!("{} h {} min", left / 60, left % 60) } else { format!("{left} min") };
    let mut mid = Rect::new(cx0 - 60.0, base - 36.0, 120.0, 32.0);
    let t = cx.t(12.5, p.text).weight(Weight::Semibold).center().tabular();
    cx.c.text(&rest, mid.cut_top(17.0), &t);
    cx.c.text(if a.is_day { "de luz" } else { "para que salga" }, mid, &cx.t(11.0, p.text2).center());
    let foot = Rect::new(q.x, base + 5.0, q.w, 16.0);
    let t = cx.t(11.5, p.text2).tabular();
    let (from, to) = if a.is_day { ("Salió", "Se pone") } else { ("Se puso", "Sale") };
    cx.c.text(&format!("{from} {}", k.clock(a.from, h24)), foot, &t);
    cx.c.text(&format!("{to} {}", k.clock(a.to, h24)), foot, &t.end());
}
fn night_color(p: &Palette) -> Color {
    Color::hex(if p.dark { 0xC9D3F2 } else { 0x5A6B96 })
}
fn night(cx: &mut Cx, r: Rect, now: i64, south: bool) {
    let p = cx.p;
    cx.card(r);
    let m = moon(now);
    let mut q = r.inset_xy(14.0, 0.0);
    let b = q.cut_left(48.0);
    disc(cx.c, b.center(), 22.0, m.cycle, south, night_color(p), p.text3.alpha(0.28));
    q.cut_left(12.0);
    let mut two = q.centered(q.w, 48.0);
    cx.c.text(m.phase.text(), two.cut_top(32.0), &cx.t(12.5, p.text).weight(Weight::Semibold).lines(2));
    cx.c.text(&format!("{} % iluminada", percent(m.lit)), two, &cx.t(11.0, p.text2));
}
/// La luna por franjas: la frontera de la luz es media elipse.
fn disc(c: &Canvas, at: (f32, f32), r: f32, cycle: f32, south: bool, lit: Color, dark: Color) {
    c.circle(at, r, dark);
    let edge = (cycle * std::f32::consts::TAU).cos();
    let step = 0.5;
    let mut y = -r + step;
    while y < r {
        let w = (r * r - y * y).max(0.0).sqrt();
        let (a, b) = if cycle < 0.5 { (w * edge, w) } else { (-w, -w * edge) };
        let (a, b) = if south { (-b, -a) } else { (a, b) };
        if b - a > 0.4 {
            c.fill_round(Rect::new(at.0 + a, at.1 + y - step / 2.0, b - a, step + 0.15), 0.0, lit);
        }
        y += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_online::sky::{Hour, Quarter};
    #[test]
    fn lluvia_que_viene() {
        let now = 1_000_000_000;
        let mut k = (*crate::demo_b::sky(now)).clone();
        k.quarters = (0..8).map(|i| Quarter { time: now + i * 900 - 300, rain: 0.0 }).collect();
        k.hours = (0..12).map(|i| Hour { time: now + i * 3600, rain: 0.0, chance: Some(5 * i as u8), code: 1, uv: None, gusts: None }).collect();
        assert_eq!(rain(&k, now), ("No se ve".into(), "hasta 55 % en 12 h".into()));
        k.hours[5].rain = 0.8;
        assert_eq!(rain(&k, now).0, "En 5 h");
        (k.quarters[3].rain, k.quarters[4].rain) = (0.4, 0.6);
        assert_eq!(rain(&k, now), ("En 40 min".into(), "1.0 mm en una hora".into()));
        k.quarters[0].rain = 0.2;
        assert_eq!(rain(&k, now).0, "Ahora");
        (k.uv, k.air, k.pressure, k.hours, k.quarters) = (None, None, None, Vec::new(), Vec::new());
        assert!(tiles(&Arc::new(k), now).iter().take(3).all(|t| t.1 == "Sin dato"));
    }
}
