//! Textos con números: fechas, duraciones, tamaños.
use crate::clock::{to_local, Local};

const DAYS: [&str; 7] = ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"];
const MONTHS: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

fn day(l: &Local) -> &'static str {
    DAYS[l.weekday as usize % 7]
}
fn month(l: &Local) -> &'static str {
    MONTHS[(l.month.max(1) as usize - 1) % 12]
}
fn cut3(s: &str) -> String {
    s.chars().take(3).collect()
}
/// "Martes 29 de diciembre"
pub fn long_date(l: &Local) -> String {
    let s = format!("{} {} de {}", day(l), l.day, month(l));
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
/// "mar 29 dic"
pub fn short_date(l: &Local) -> String {
    format!("{} {} {}", cut3(day(l)), l.day, cut3(month(l)))
}
/// "14:05" o "2:05"; la parte de a. m./p. m. va aparte porque se dibuja más chica.
pub fn time(l: &Local, h24: bool) -> String {
    if h24 {
        format!("{:02}:{:02}", l.hour, l.minute)
    } else {
        format!("{}:{:02}", (l.hour + 11) % 12 + 1, l.minute)
    }
}
pub fn meridiem(l: &Local, h24: bool) -> &'static str {
    match (h24, l.hour < 12) {
        (true, _) => "",
        (_, true) => "a. m.",
        _ => "p. m.",
    }
}
pub fn time_full(l: &Local, h24: bool) -> String {
    format!("{} {}", time(l, h24), meridiem(l, h24)).trim_end().to_owned()
}
/// La hora como la eligió el usuario, con segundos si los quiere: "14:05:09".
pub fn clock(l: &Local, c: &islet_core::Config) -> String {
    let secs = if c.clock_seconds { format!(":{:02}", l.second) } else { String::new() };
    format!("{}{secs} {}", time(l, c.clock_24h), meridiem(l, c.clock_24h)).trim_end().to_owned()
}
/// "Hoy 17:30", "Mañana 9:00", "vie 2 ene 17:30"
pub fn when(due: u64, now: u64, h24: bool) -> String {
    let (d, n, tomorrow) = (to_local(due), to_local(now), to_local(now + 86_400));
    let same = |a: &Local, b: &Local| (a.year, a.month, a.day) == (b.year, b.month, b.day);
    let t = time_full(&d, h24);
    if same(&d, &n) {
        format!("Hoy {t}")
    } else if same(&d, &tomorrow) {
        format!("Mañana {t}")
    } else {
        format!("{} {t}", short_date(&d))
    }
}
/// "04:32", "1:04:32"
pub fn countdown(s: u64) -> String {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}
/// "3:58": posición en una canción.
pub fn track(s: u64) -> String {
    if s >= 3600 {
        countdown(s)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
/// "25 min", "1 h 30 min", "45 s"
pub fn duration(s: u64) -> String {
    let (h, m, r) = (s / 3600, s / 60 % 60, s % 60);
    let mut v = Vec::new();
    if h > 0 {
        v.push(format!("{h} h"));
    }
    if m > 0 {
        v.push(format!("{m} min"));
    }
    if r > 0 && h == 0 {
        v.push(format!("{r} s"));
    }
    if v.is_empty() {
        "0 s".into()
    } else {
        v.join(" ")
    }
}
pub fn ago(s: u64) -> String {
    match s {
        0..=59 => "ahora".into(),
        60..=3599 => format!("hace {} min", s / 60),
        3600..=86_399 => format!("hace {} h", s / 3600),
        86_400..=172_799 => "ayer".into(),
        _ => format!("hace {} días", s / 86_400),
    }
}
/// (número, unidad): "2.4", "MB/s"
pub fn speed(b: f64) -> (String, &'static str) {
    let k = b.max(0.0) / 1000.0;
    let n = |v: f64| if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    if k < 0.05 {
        ("0".into(), "KB/s")
    } else if k < 999.5 {
        (n(k), "KB/s")
    } else if k < 999_500.0 {
        (n(k / 1000.0), "MB/s")
    } else {
        (n(k / 1e6), "GB/s")
    }
}
pub fn percent(f: f32) -> u32 {
    (f.clamp(0.0, 1.0) * 100.0).round() as u32
}
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn textos() {
        let l = Local { year: 2026, month: 12, day: 29, weekday: 2, hour: 0, minute: 5, second: 0 };
        assert_eq!(long_date(&l), "Martes 29 de diciembre");
        assert_eq!(short_date(&l), "mar 29 dic");
        assert_eq!((time(&l, true), time_full(&l, false)), ("00:05".into(), "12:05 a. m.".into()));
        let p = Local { hour: 15, ..l };
        assert_eq!(time_full(&p, false), "3:05 p. m.");
        let c = islet_core::Config { clock_seconds: true, clock_24h: false, ..Default::default() };
        assert_eq!((clock(&Local { second: 7, ..p }, &c), clock(&p, &Default::default())), ("3:05:07 p. m.".into(), "15:05".into()));
        assert_eq!((countdown(272), countdown(3872)), ("04:32".into(), "1:04:32".into()));
        assert_eq!((duration(1500), duration(5400), duration(90), duration(0)), ("25 min".into(), "1 h 30 min".into(), "1 min 30 s".into(), "0 s".into()));
        assert_eq!((ago(30), ago(600), ago(90_000)), ("ahora".into(), "hace 10 min".into(), "ayer".into()));
        assert_eq!((speed(0.0), speed(2_400_000.0), speed(310_000.0)), (("0".into(), "KB/s"), ("2.4".into(), "MB/s"), ("310".into(), "KB/s")));
        assert_eq!(count(1, "archivo", "archivos"), "1 archivo");
    }
    #[test]
    fn dias() {
        let now = 1_798_570_000;
        assert!(when(now + 60, now, true).starts_with("Hoy") || when(now + 60, now, true).starts_with("Mañana"));
        assert!(when(now + 86_400, now, true).starts_with("Mañana"));
    }
}
