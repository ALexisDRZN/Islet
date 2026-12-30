//! Prueba con red real y una ciudad conocida: `cargo run -p islet-weather --example clima -- Tokio`.
use islet_weather::*;
use std::{
    sync::{mpsc::channel, Arc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn main() {
    let city = std::env::args().nth(1).unwrap_or_else(|| "Tokio".into());
    let (tx, rx) = channel();
    let w = Weather::start(None, false, Arc::new(move |e| drop(tx.send(e)))).expect("hilos");
    let t = Instant::now();
    w.search_city(&city);
    while let Ok(e) = rx.recv_timeout(Duration::from_secs(25)) {
        println!("[{} ms]", t.elapsed().as_millis());
        match e {
            WeatherEvent::Search { result: Ok(v), .. } => {
                v.iter().for_each(|p| println!("  {} ({}, {})", p.label(), p.lat, p.lon));
                let Some(p) = v.into_iter().next() else { return };
                w.set_place(Some(p));
            }
            WeatherEvent::Search { result: Err(e), .. } | WeatherEvent::Failed(e) => return println!("  {e} ({e:?})"),
            WeatherEvent::Updated(f) => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                let (c, u) = (&f.current, Units::Celsius);
                println!("  {} {} | {} {} (sensación {})", f.place.name, f.local(now).clock(true), c.condition.text(c.is_day), u.long(c.temp), u.short(c.feels_like.unwrap_or(c.temp)));
                println!("  en °F: {} | humedad {:?} viento {:?} lluvia {:?}", Units::Fahrenheit.long(c.temp), c.humidity, c.wind.map(|k| u.wind(k)), c.rain_chance);
                if let Some(d) = f.today(now) {
                    println!("  hoy {} / {}", u.short(d.high), u.short(d.low));
                }
                for h in f.next_hours(now) {
                    println!("  {} {} {} {:?}", f.local(h.time).clock(true), u.short(h.temp), h.condition.text(h.is_day), h.rain_chance);
                }
                for d in f.next_days(now) {
                    println!("  {} {} {}/{} {} {:?}", d.date.weekday_short(), d.date.day, u.short(d.high), u.short(d.low), d.condition.text(true), d.rain_chance);
                }
                break;
            }
        }
    }
    let t = Instant::now();
    drop(w);
    println!("cierre en {} ms", t.elapsed().as_millis());
}
