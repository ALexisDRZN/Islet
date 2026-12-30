//! Lo que los widgets del escritorio necesitan de la isla. Es el único sitio donde se arma `Data`.
use crate::{hub::activity::event_title, state::State, ui::id, views::home};
use islet_weather::{Condition, Forecast};
use islet_widgets::{App, Channel, Data, Day, Device, Event, Hour, Kind, Note, Sky, Stopwatch, Todo, Weather};

/// El volumen de toda la PC. Los demás canales son programas, con el id del mezclador.
pub const GENERAL: &str = "general";

/// Los tipos que se pueden poner ahora: los que tienen de dónde sacar lo que enseñan.
pub fn offered(s: &State) -> Vec<Kind> {
    Kind::ALL.into_iter().filter(|k| *k != Kind::Battery || s.battery.is_some() || !s.hub.devices.is_empty()).collect()
}

/// Los pendientes no tienen número propio: vale su texto, y para los repetidos cuántos iguales hay antes.
pub fn todo_ids(s: &State) -> Vec<u64> {
    let t = &s.config.todos;
    t.iter().enumerate().map(|(i, x)| id(&x.text, t[..i].iter().filter(|y| y.text == x.text).count() as u64)).collect()
}

pub fn data(s: &State, now: i64) -> Data {
    let (c, h) = (&s.config, &s.hub);
    let general = Channel { id: GENERAL.into(), name: "General".into(), icon: None, volume: s.audio.volume, muted: s.audio.muted };
    let programs = h.programs.iter().map(|p| Channel { id: p.id.clone(), name: p.name.clone(), icon: p.icon.clone(), volume: p.volume, muted: p.muted });
    Data {
        h24: c.clock_24h,
        units: c.units,
        media: s.media.clone(),
        weather: s.sky.forecast.as_ref().map(|f| weather(f, now)),
        stats: s.stats_history[s.stats_history.len().saturating_sub(60)..].to_vec(),
        battery: s.battery,
        todos: todo_ids(s).into_iter().zip(&c.todos).map(|(id, t)| Todo { id, text: t.text.clone(), done: t.done }).collect(),
        channels: std::iter::once(general).chain(programs).collect(),
        devices: h.devices.iter().map(|d| Device { name: d.name.clone(), percent: d.percent, charging: false }).collect(),
        notes: h.notes.iter().map(|n| Note { id: n.id, text: n.text.to_string() }).collect(),
        made: s.desk.made.clone(),
        events: h.calendar.events.iter().map(|e| Event { title: event_title(e), start: e.start, all_day: e.all_day }).collect(),
        stopwatch: Stopwatch { since: h.stopwatch.since, elapsed: h.stopwatch.before, laps: h.stopwatch.lap_times() },
        apps: c.favorites.iter().map(|p| App { id: p.to_string_lossy().into_owned(), name: home::app_name(p), icon: s.icons.get(p).cloned().flatten() }).collect(),
    }
}

fn weather(f: &Forecast, now: i64) -> Weather {
    let (c, today) = (&f.current, f.today(now));
    Weather {
        place: f.place.name.clone(),
        temp: c.temp,
        feels: c.feels_like,
        sky: sky(c.condition),
        is_day: c.is_day,
        text: c.condition.text(c.is_day).into(),
        high: today.map(|d| d.high),
        low: today.map(|d| d.low),
        humidity: c.humidity,
        wind: c.wind,
        hours: f.next_hours(now).iter().map(|h| Hour { hour: f.local(h.time).hour, temp: h.temp, sky: sky(h.condition), is_day: h.is_day, rain: h.rain_chance }).collect(),
        days: f.next_days(now).iter().map(|d| Day { name: super::views::weather::capital(d.date.weekday_short()), high: d.high, low: d.low, sky: sky(d.condition), rain: d.rain_chance }).collect(),
        stale: f.is_stale(now),
    }
}
fn sky(c: Condition) -> Sky {
    use Condition::*;
    match c {
        Clear => Sky::Clear,
        MostlyClear => Sky::MostlyClear,
        PartlyCloudy => Sky::PartlyCloudy,
        Cloudy => Sky::Cloudy,
        Fog => Sky::Fog,
        Drizzle | LightRain => Sky::Drizzle,
        FreezingRain | Rain | Showers => Sky::Rain,
        HeavyRain => Sky::HeavyRain,
        LightSnow | Snow | HeavySnow => Sky::Snow,
        Thunderstorm | Hail => Sky::Storm,
        Unknown => Sky::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn todo_sale_de_lo_que_ya_se_sabe() {
        let (mut s, now) = demo::state();
        s.config.favorites = vec![r"C:\Ejemplo\Dibujo.exe".into()];
        let d = data(&s, now.secs() as i64);
        assert_eq!((d.stats.len(), d.todos.len(), d.channels[0].volume, d.apps[0].name.as_str()), (60, 3, 0.62, "Dibujo"));
        let w = d.weather.unwrap();
        assert_eq!((w.place.as_str(), w.sky, w.hours.len(), w.high), ("Madrid", Sky::PartlyCloudy, 12, Some(15.0)));
        assert!(!w.days.is_empty() && d.media.is_some() && d.battery.is_some());
        let (e, now) = demo::empty();
        assert_eq!(data(&e, now.secs() as i64), Data { h24: true, channels: d.channels[..1].iter().map(|c| Channel { volume: e.audio.volume, ..c.clone() }).collect(), ..Data::default() });
    }
    #[test]
    fn pendientes_iguales_tienen_ids_distintos() {
        let (mut s, _) = demo::state();
        s.config.todos[1].text = s.config.todos[0].text.clone();
        let v = todo_ids(&s);
        assert!(v[0] != v[1] && v[1] != v[2]);
        s.config.todos.remove(2);
        assert_eq!(todo_ids(&s), v[..2], "borrar otro no los cambia");
    }
    #[test]
    fn sin_bateria_no_se_ofrece_su_widget() {
        let (mut s, now) = demo::state();
        assert_eq!(offered(&s), Kind::ALL);
        (s.battery, s.hub.devices) = (None, Vec::new());
        assert!(!offered(&s).contains(&Kind::Battery) && offered(&s).len() == Kind::ALL.len() - 1);
        s.hub = crate::hub::demo::hub(now.secs());
        assert!(!s.hub.devices.is_empty() && offered(&s).contains(&Kind::Battery), "con los aparatos basta");
    }
    #[test]
    fn los_del_control_y_la_agenda_tambien() {
        let (mut s, now) = demo::state();
        s.hub = crate::hub::demo::hub(now.secs());
        let (d, h) = (data(&s, now.secs() as i64), &s.hub);
        assert_eq!((d.channels.len(), d.devices.len(), d.notes.len(), d.events.len()), (1 + h.programs.len(), h.devices.len(), h.notes.len(), h.calendar.events.len()));
        assert!(!d.notes.is_empty() && !d.events.is_empty() && d.channels.len() > 1);
        assert_eq!((d.stopwatch.total(now.inst), d.stopwatch.laps.len()), (h.stopwatch.elapsed(now.inst), h.stopwatch.laps.len()));
    }
}
