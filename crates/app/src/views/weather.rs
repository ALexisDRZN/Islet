//! Clima: apagado hasta que el usuario escribe una ciudad y elige una de las encontradas.
use super::weather_b;
use crate::{app::Do, fmt, state::State, state_b::Module, theme::Palette, ui::{id, Cmd, Cx, FieldId, Look}};
use islet_core::{Place, Units};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};
use islet_weather::{Condition, Forecast, WeatherError};

const HEAD: f32 = 54.0;
const HOURS: f32 = 86.0;
const DAYS: f32 = 54.0;
const FOOT: f32 = 28.0;
const FULL: f32 = HEAD + 6.0 + HOURS + 8.0 + DAYS + 4.0 + FOOT;
const ROW: f32 = 40.0;
/// Encabezado y campo del buscador de ciudad.
const ASK: f32 = 44.0 + 10.0 + 34.0 + 8.0;

fn asking(s: &State) -> bool {
    s.config.place.is_none() || s.sky.editing
}
pub fn height(s: &State) -> f32 {
    if s.config.offline && (asking(s) || s.sky.forecast.is_none()) {
        return 190.0;
    }
    if asking(s) {
        let rows = match &s.sky.found {
            Some(Ok(v)) if !v.is_empty() => (v.len() as f32 * (ROW + 4.0) - 4.0).min(super::LIST_BODY - ASK - keep(s)),
            _ => 40.0,
        };
        return ASK + rows + keep(s);
    }
    match (&s.sky.forecast, s.config.tools.sky) {
        _ if s.extra.asking == Some(Module::Sky) => 220.0,
        (Some(_), true) => super::MAX_BODY,
        (Some(_), false) => FULL,
        _ => 190.0,
    }
}
/// Fila de abajo mientras se cambia una ciudad que ya había.
fn keep(s: &State) -> f32 {
    if s.config.place.is_some() { 36.0 } else { 0.0 }
}

pub fn draw(cx: &mut Cx, r: Rect) {
    if asking(cx.s) {
        return if cx.s.config.offline { super::no_internet(cx, r, "Para buscar tu ciudad y ver el clima hay que permitirlo.") } else { ask(cx, r) };
    }
    if cx.s.extra.asking == Some(Module::Sky) {
        return super::consent::page(cx, r, Module::Sky, true);
    }
    if let Some(f) = cx.s.sky.forecast.clone() {
        return full(cx, r, &f);
    }
    if cx.s.config.offline {
        return super::no_internet(cx, r, "El clima no se actualiza ni abre ninguna conexión mientras tanto.");
    }
    let city = cx.s.config.place.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    match cx.s.sky.error {
        Some(e) => {
            let hint = format!("{}. Se vuelve a intentar solo.", e.message());
            cx.empty_with(r, Icon::Cloud, &format!("Sin datos de {city}"), &hint, vec![("Reintentar", Some(Icon::Refresh), Look::Soft, Cmd::RefreshWeather), super::quiet_button("Cambiar ciudad", Cmd::EditCity(true))]);
        }
        None => {
            let (x, y) = r.center();
            cx.spinner((x, y - 14.0), 13.0);
            let t = cx.t(12.5, cx.p.text2).center();
            cx.c.text(&format!("Consultando el clima de {city}…"), Rect::new(r.x, y + 12.0, r.w, 22.0), &t);
        }
    }
}

// --- Elegir ciudad ---

fn ask(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let mut head = r.cut_top(44.0);
    let b = head.cut_left(44.0).centered(40.0, 40.0);
    cx.c.fill_round(b, 13.0, p.accent.alpha(0.13));
    sky(cx.c, p, Condition::PartlyCloudy, true, b.centered(27.0, 27.0));
    head.cut_left(12.0);
    let mut two = head.centered(head.w, 38.0);
    cx.c.text("¿De qué ciudad quieres el clima?", two.cut_top(20.0), &cx.t(14.0, p.text).weight(Weight::Semibold));
    cx.c.text("Islet no detecta dónde estás: solo envía el nombre que escribas.", two, &cx.t(12.0, p.text2));
    r.cut_top(10.0);
    let mut line = r.cut_top(34.0);
    let w = cx.button_width("Buscar", None) + 10.0;
    let go = line.cut_right(w);
    line.cut_right(8.0);
    cx.field(FieldId::City, line, Icon::Search, "Ciudad, por ejemplo Guadalajara");
    cx.button(id("ciudad-buscar", 0), go, "Buscar", None, Look::Primary, Cmd::Submit(FieldId::City));
    r.cut_top(8.0);
    if cx.s.config.place.is_some() {
        let mut foot = r.cut_bottom(28.0);
        r.cut_bottom(8.0);
        let w = cx.button_width("Cancelar", None);
        cx.button(id("ciudad-no", 0), foot.cut_right(w), "Cancelar", None, Look::Ghost, Cmd::EditCity(false));
        let off = cx.set(|c| c.place = None);
        let w = cx.button_width("Apagar el clima", Some(Icon::Power));
        cx.button(id("ciudad-quitar", 0), foot.cut_left(w), "Apagar el clima", Some(Icon::Power), Look::Ghost, off);
    }
    let note = |cx: &mut Cx, s: &str, c: Color| {
        let t = cx.t(12.0, c).center();
        cx.c.text(s, r.centered(r.w, 40.0), &t);
    };
    if cx.s.sky.waiting.is_some() {
        let (x, y) = r.center();
        return cx.spinner((x, y), 10.0);
    }
    match cx.s.sky.found.clone() {
        None => note(cx, "Después eliges la correcta de una lista.", p.text3),
        Some(Err(e)) => note(cx, e.message(), p.warn),
        Some(Ok(v)) if v.is_empty() => note(cx, "No encontré esa ciudad. Revisa cómo está escrita.", p.warn),
        Some(Ok(v)) => {
            let n = v.len();
            cx.scroll(id("ciudades", 0), r, n as f32 * (ROW + 4.0) - 4.0, cx.s.config.place.is_some(), |cx, body| {
                for (i, (place, row)) in v.iter().zip(body.rows(n, 4.0)).enumerate() {
                    candidate(cx, i, place, row);
                }
            });
        }
    }
}
fn candidate(cx: &mut Cx, i: usize, place: &Place, r: Rect) {
    let p = cx.p;
    let key = id("ciudad", i as u64);
    cx.button_hit(key, r, Cmd::PickCity(place.clone()));
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key);
    cx.c.fill_round(r, 12.0, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r.inset(2.5), 9.5);
    let mut k = r.inset_xy(14.0, 0.0);
    let t = cx.t(13.0, p.text).weight(Weight::Semibold);
    let w = cx.c.measure(&place.name, 240.0, &t).0;
    cx.c.text(&place.name, k.cut_left(w), &t);
    k.cut_left(10.0);
    cx.c.icon(Icon::Right, k.cut_right(14.0), p.text3.mix(p.accent, h));
    k.cut_right(8.0);
    let rest = Place { name: String::new(), ..place.clone() }.label();
    cx.c.text(&rest, k, &cx.t(12.0, p.text2));
}

// --- Con datos ---

fn full(cx: &mut Cx, mut r: Rect, f: &Forecast) {
    let foot = r.cut_bottom(FOOT);
    r.cut_bottom(4.0);
    if cx.s.config.tools.sky {
        let h = FULL - FOOT - 4.0;
        cx.scroll(id("clima", 0), Rect { h: r.h - 6.0, ..r }, h + weather_b::HEIGHT, false, |cx, mut body| {
            main(cx, body.cut_top(h), f);
            weather_b::draw(cx, body);
        });
    } else {
        main(cx, r, f);
    }
    footer(cx, foot, f);
}
/// Ahora, las próximas horas y los días.
fn main(cx: &mut Cx, mut r: Rect, f: &Forecast) {
    let (p, s, now) = (cx.p, cx.s, cx.now.secs() as i64);
    let u = s.config.units;
    let old = f.is_stale(now);
    let mut head = r.cut_top(HEAD);
    r.cut_top(6.0);

    // La ciudad es el botón para cambiarla.
    let name = &f.place.name;
    let t = cx.t(12.5, p.text).weight(Weight::Semibold);
    let w = (cx.c.measure(name, 130.0, &t).0 + 40.0).min(170.0);
    let mut side = head.cut_right(w.max(148.0));
    let mut b = side.cut_top(30.0).offset(6.0, 0.0);
    b = b.cut_right(w);
    let key = id("clima-ciudad", 0);
    let h = cx.heat(key);
    cx.c.fill_round(b, 10.0, p.fill2.alpha(h));
    cx.focus_ring(key, b, 10.0);
    cx.button_hit(key, b, Cmd::EditCity(true));
    cx.tip(key, b, "Cambiar de ciudad");
    let mut q = b.inset_xy(10.0, 0.0);
    cx.c.icon(Icon::Search, q.cut_right(13.0), p.text3.mix(p.text, h));
    q.cut_right(7.0);
    cx.c.text(name, q, &t.end());
    let more: Vec<String> = [f.current.humidity.map(|h| format!("Humedad {h} %")), f.current.wind.map(|w| format!("viento {}", u.wind(w)))].into_iter().flatten().collect();
    let t = cx.t(11.0, p.text3).end();
    let line = more.join(" · ");
    let w = cx.c.measure(&line, 220.0, &t).0;
    cx.c.text(&line, Rect::new(side.right() - w - 4.0, side.y, w + 2.0, 18.0), &t);

    let c = cx.c;
    let faded = if old { 0.62 } else { 1.0 };
    c.layer(faded, |_| {
        sky(c, p, f.current.condition, f.current.is_day, head.cut_left(52.0).centered(50.0, 50.0));
        head.cut_left(10.0);
        let t = cx.t(42.0, p.text).weight(Weight::Semibold).tabular();
        let v = u.short(f.current.temp);
        let w = c.measure(&v, 160.0, &t).0;
        c.text(&v, head.cut_left(w).offset(0.0, -1.0), &t);
        head.cut_left(12.0);
        let mut two = head.centered(head.w, 38.0);
        c.text(f.current.condition.text(f.current.is_day), two.cut_top(20.0), &cx.t(14.0, p.text).weight(Weight::Semibold));
        let mut v = Vec::new();
        if let Some(d) = f.today(now) {
            v.push(format!("{} / {}", u.short(d.high), u.short(d.low)));
        }
        v.extend(f.current.feels_like.map(|t| format!("se siente {}", u.short(t))));
        c.text(&v.join(" · "), two, &cx.t(12.0, p.text2).tabular());

        let card = r.cut_top(HOURS);
        r.cut_top(8.0);
        cx.card(card);
        let hours = f.next_hours(now);
        let n = hours.len().min(9);
        for (h, b) in hours.iter().take(n).zip(card.inset_xy(6.0, 9.0).columns(n.max(1), 0.0)) {
            let mut b = b;
            let time = f.local(h.time);
            let label = if s.config.clock_24h { format!("{}:00", time.hour) } else { format!("{} {}", (time.hour + 11) % 12 + 1, if time.hour < 12 { "am" } else { "pm" }) };
            c.text(&label, b.cut_top(14.0), &cx.t(11.0, p.text2).center().tabular());
            sky(c, p, h.condition, h.is_day, b.cut_top(27.0).centered(24.0, 24.0));
            c.text(&u.short(h.temp), b.cut_top(16.0), &cx.t(12.5, p.text).weight(Weight::Semibold).center().tabular());
            if let Some(r) = h.rain_chance.filter(|r| *r >= 10) {
                c.text(&format!("{r} %"), b.cut_top(13.0), &cx.t(11.0, rain(p)).center().tabular());
            }
        }
        let card = r.cut_top(DAYS);
        cx.card(card);
        let days = f.next_days(now);
        for (d, b) in days.iter().zip(card.inset_xy(8.0, 0.0).columns(days.len().max(1), 0.0)) {
            let mut b = b.centered(80.0, DAYS);
            sky(c, p, d.condition, true, b.cut_left(28.0));
            b.cut_left(9.0);
            let mut two = b.centered(b.w, 34.0);
            c.text(&capital(d.date.weekday_short()), two.cut_top(17.0), &cx.t(12.0, p.text2).weight(Weight::Medium));
            let t = cx.t(12.5, p.text).weight(Weight::Semibold).tabular();
            let hi = u.short(d.high);
            let w = c.measure(&hi, 60.0, &t).0;
            c.text(&hi, two.cut_left(w), &t);
            two.cut_left(5.0);
            c.text(&u.short(d.low), two, &cx.t(12.0, p.text3).tabular());
        }
    });
}
fn footer(cx: &mut Cx, mut foot: Rect, f: &Forecast) {
    let (p, s) = (cx.p, cx.s);
    let (u, old) = (s.config.units, f.is_stale(cx.now.secs() as i64));
    let units = [("°C", Units::Celsius), ("°F", Units::Fahrenheit)].map(|(l, v)| (l, u == v, cx.set(|c| c.units = v)));
    cx.segments("grados", foot.cut_right(84.0), units.into());
    foot.cut_right(6.0);
    let again = foot.cut_right(28.0);
    cx.icon_button(id("clima-otra", 0), again, Icon::Refresh, 15.0, p.text3, Cmd::RefreshWeather);
    cx.tip(id("clima-otra", 0), again, "Actualizar");
    if !s.config.tools.sky && !s.config.offline {
        let w = cx.button_width("Más datos", None);
        cx.button(id("clima-mas", 0), foot.cut_right(w), "Más datos", None, Look::Ghost, Cmd::Extra(Do::Consent(Module::Sky)));
    }
    foot.cut_right(8.0);
    foot.cut_left(2.0);
    let at = fmt::time_full(&crate::clock::to_local(f.observed_at.max(0) as u64), s.config.clock_24h);
    let why = match s.sky.error {
        _ if s.config.offline => Some("«Sin internet» está encendido"),
        Some(WeatherError::Offline) | None => None,
        Some(e) => Some(e.message()),
    };
    let (text, color) = match (why, old) {
        (Some(w), _) => (format!("De las {at} · {w}"), p.warn),
        (_, true) => (format!("De las {at} · esperando datos nuevos"), p.warn),
        _ => (format!("Actualizado {at} · Open-Meteo.com (CC BY 4.0)"), p.text3),
    };
    cx.c.text(&text, foot, &cx.t(11.0, color));
}
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Tarjeta de Inicio.
pub fn card(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    let key = id("inicio-clima", 0);
    let h = cx.heat(key);
    cx.c.fill_round(r, 13.0, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r, 13.0);
    cx.button_hit(key, r, Cmd::Go(crate::views::View::Weather));
    let mut k = r.inset_xy(10.0, 0.0);
    let icon = k.cut_left(24.0);
    k.cut_left(8.0);
    let mut two = k.centered(k.w, 33.0);
    let (s, now) = (cx.s, cx.now.secs() as i64);
    let (a, b) = (cx.t(12.5, p.text).weight(Weight::Medium), cx.t(11.5, p.text2));
    match (&s.sky.forecast, &s.config.place) {
        (Some(f), Some(_)) => {
            let u = s.config.units;
            cx.c.layer(if f.is_stale(now) { 0.6 } else { 1.0 }, |c| {
                sky(c, p, f.current.condition, f.current.is_day, icon.centered(24.0, 24.0));
                c.text(&format!("{} · {}", u.short(f.current.temp), f.place.name), two.cut_top(17.0), &a.weight(Weight::Semibold));
                c.text(f.current.condition.text(f.current.is_day), two, &b);
            });
        }
        (None, Some(place)) => {
            cx.c.icon(Icon::Cloud, icon.centered(19.0, 19.0), p.text3);
            cx.c.text(&place.name, two.cut_top(17.0), &a);
            cx.c.text(if s.sky.error.is_some() { "Sin conexión" } else { "Consultando…" }, two, &b);
        }
        _ => {
            sky(cx.c, p, Condition::PartlyCloudy, true, icon.centered(22.0, 22.0));
            cx.c.text("Ver el clima", two.cut_top(17.0), &a);
            cx.c.text("Elige tu ciudad", two, &b);
        }
    }
}

// --- Cielo ---

fn rain(p: &Palette) -> Color {
    Color::hex(if p.dark { 0x86BDFF } else { 0x1F5FA8 })
}
/// Dibujo del cielo en `r`: sol o luna, nubes y lo que caiga de ellas.
pub fn sky(c: &Canvas, p: &Palette, what: Condition, day: bool, r: Rect) {
    use Condition::*;
    let side = r.w.min(r.h);
    let r = r.centered(side, side);
    let at = |x: f32, y: f32, k: f32| Rect::new(r.x + side * x, r.y + side * y, side * k, side * k);
    let cloud = if p.dark { p.text.mix(p.bg, 0.10) } else { Color::hex(0x8C99A6) };
    let back = cloud.mix(p.bg, if p.dark { 0.48 } else { 0.0 }).mix(Color::WHITE, if p.dark { 0.0 } else { 0.35 });
    // Sobre papel el ámbar de los avisos es café: el sol lleva su propio dorado.
    let gold = if p.dark { p.warn } else { Color::hex(0xE8960C) };
    let star = |b: Rect| if day { c.icon(Icon::SunFull, b, gold) } else { c.icon(Icon::MoonFull, b.inset(b.w * 0.06), Color::hex(if p.dark { 0xC9D3F2 } else { 0x5A6B96 })) };
    match what {
        Clear => star(r),
        MostlyClear => {
            star(at(0.0, -0.02, 0.96));
            c.icon(Icon::CloudFull, at(0.42, 0.44, 0.56), cloud);
        }
        PartlyCloudy => {
            star(at(0.28, -0.04, 0.74));
            c.icon(Icon::CloudFull, at(-0.03, 0.16, 0.84), cloud);
        }
        Cloudy => {
            c.icon(Icon::CloudFull, at(0.32, 0.0, 0.68), back);
            c.icon(Icon::CloudFull, at(-0.03, 0.13, 0.86), cloud);
        }
        Unknown => c.icon(Icon::Cloud, r, p.text3),
        _ => {
            c.icon(Icon::CloudFull, at(0.05, -0.12, 0.90), cloud);
            let w = (side * 0.075).max(1.3);
            let drop = |x: f32, long: f32| c.line((r.x + side * x, r.y + side * 0.70), (r.x + side * (x - long * 0.3), r.y + side * (0.70 + long)), w, rain(p));
            let flake = |x: f32, y: f32| c.circle((r.x + side * x, r.y + side * y), side * 0.055, rain(p));
            match what {
                Fog => {
                    for (y, a, b) in [(0.76, 0.16, 0.78), (0.92, 0.30, 0.90)] {
                        c.line((r.x + side * a, r.y + side * y), (r.x + side * b, r.y + side * y), w, back);
                    }
                }
                Drizzle | LightRain => [0.38, 0.66].into_iter().for_each(|x| drop(x, 0.14)),
                Rain | Showers => [0.32, 0.54, 0.76].into_iter().for_each(|x| drop(x, 0.20)),
                HeavyRain => [0.24, 0.42, 0.60, 0.78].into_iter().for_each(|x| drop(x, 0.26)),
                FreezingRain => {
                    drop(0.34, 0.20);
                    flake(0.55, 0.88);
                    drop(0.78, 0.20);
                }
                LightSnow => [(0.36, 0.78), (0.64, 0.88)].into_iter().for_each(|(x, y)| flake(x, y)),
                Snow | HeavySnow => {
                    [(0.28, 0.76), (0.50, 0.90), (0.72, 0.76)].into_iter().for_each(|(x, y)| flake(x, y));
                    if what == HeavySnow {
                        [(0.28, 0.96), (0.72, 0.96), (0.50, 0.72)].into_iter().for_each(|(x, y)| flake(x, y));
                    }
                }
                _ => {
                    let q = [(0.56, 0.58), (0.40, 0.80), (0.53, 0.80), (0.45, 0.99)].map(|(x, y)| (r.x + side * x, r.y + side * y));
                    c.polyline(&q, w * 1.25, gold);
                    drop(0.28, 0.16);
                    if what == Hail {
                        flake(0.76, 0.84);
                    } else {
                        drop(0.78, 0.16);
                    }
                }
            }
        }
    }
}

/// Todos los cielos juntos, para revisarlos de un vistazo (`--shot cielos`).
pub fn sheet(c: &Canvas, p: &Palette) {
    use Condition::*;
    let all = [Clear, MostlyClear, PartlyCloudy, Cloudy, Fog, Drizzle, LightRain, Rain, HeavyRain, Showers, FreezingRain, LightSnow, Snow, HeavySnow, Thunderstorm, Hail, Unknown];
    c.fill_round(c.bounds(), 0.0, p.bg);
    for (i, w) in all.into_iter().enumerate() {
        for (j, (day, size)) in [(true, 50.0), (false, 50.0), (true, 24.0), (true, 18.0)].into_iter().enumerate() {
            let b = Rect::new(8.0 + i as f32 * 62.0, 8.0 + j as f32 * 60.0, 58.0, 56.0);
            sky(c, p, w, day, b.centered(size, size));
        }
        c.text(w.text(true), Rect::new(6.0 + i as f32 * 62.0, 246.0, 60.0, 30.0), &Text::new(9.0, p.text2).center().lines(2).top());
    }
}
