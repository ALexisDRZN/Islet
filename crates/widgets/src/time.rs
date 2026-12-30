//! Hora local, calendario y fechas escritas a mano.
use std::{sync::OnceLock, time::{Instant, SystemTime, UNIX_EPOCH}};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

pub const DAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
pub const MONTHS: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}
impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let d = Self { year, month, day };
        ((1970..3000).contains(&year) && (1..=12).contains(&month) && day >= 1 && Self::from_days(d.days()) == d).then_some(d)
    }
    /// Días desde 1970-01-01 (algoritmo de Howard Hinnant).
    pub fn days(self) -> i64 {
        let (m, d) = (self.month as i64, self.day as i64);
        let y = self.year as i64 - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    }
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Self { year: (yoe + era * 400 + i64::from(month <= 2)) as i32, month: month as u8, day: (doy - (153 * mp + 2) / 5 + 1) as u8 }
    }
    /// 0 = lunes.
    pub fn weekday(self) -> usize {
        (self.days() + 3).rem_euclid(7) as usize
    }
    pub fn first(self) -> Self {
        Self { day: 1, ..self }
    }
    pub fn month_len(self) -> u8 {
        let next = if self.month == 12 { Self { year: self.year + 1, month: 1, day: 1 } } else { Self { month: self.month + 1, day: 1, ..self } };
        (next.days() - self.first().days()) as u8
    }
    pub fn add_months(self, n: i32) -> Self {
        let m = self.year * 12 + self.month as i32 - 1 + n;
        let first = Self { year: m.div_euclid(12), month: (m.rem_euclid(12) + 1) as u8, day: 1 };
        Self { day: self.day.min(first.month_len()), ..first }
    }
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    /// "29 dic 2026"
    pub fn short(self) -> String {
        format!("{} {} {}", self.day, &MONTHS[self.month as usize - 1][..3], self.year)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub date: Date,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Una sola lectura del reloj por cuadro.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Segundos desde 1970 (UTC), con fracción.
    pub unix: f64,
    pub local: Local,
    pub inst: Instant,
}
impl Now {
    pub fn read() -> Self {
        Self::at(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()))
    }
    pub fn at(unix: f64) -> Self {
        Self { unix, local: to_local(unix as u64), inst: Instant::now() }
    }
}

/// Segundos entre 1601 (Windows) y 1970 (Unix).
const EPOCH: u64 = 11_644_473_600;

pub fn to_local(unix: u64) -> Local {
    let t = (unix + EPOCH) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: conversiones puras sobre estructuras propias.
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut l).is_err() {
            l = utc;
        }
    }
    Local { date: Date { year: l.wYear as i32, month: l.wMonth.max(1) as u8, day: l.wDay as u8 }, hour: l.wHour as u8, minute: l.wMinute as u8, second: l.wSecond as u8 }
}
/// Hora local a segundos UTC.
pub fn to_unix(l: &Local) -> Option<u64> {
    let st = SYSTEMTIME { wYear: l.date.year as u16, wMonth: l.date.month as u16, wDay: l.date.day as u16, wHour: l.hour as u16, wMinute: l.minute as u16, wSecond: l.second as u16, ..Default::default() };
    let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: igual que arriba.
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &st, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    (((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) / 10_000_000).checked_sub(EPOCH)
}

/// Primer día de la semana según Windows, 0 = lunes.
pub fn week_start() -> usize {
    static DAY: OnceLock<usize> = OnceLock::new();
    *DAY.get_or_init(|| {
        let mut n = [0u16; 2];
        // SAFETY: con RETURN_NUMBER escribe un u32 en dos u16.
        let r = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER, Some(&mut n)) };
        if r > 0 && n[0] < 7 { n[0] as usize } else { 0 }
    })
}

/// "14:05" o "2:05".
pub fn clock(hour: u8, minute: u8, h24: bool) -> String {
    if h24 { format!("{hour:02}:{minute:02}") } else { format!("{}:{minute:02}", (hour + 11) % 12 + 1) }
}
pub fn meridiem(hour: u8) -> &'static str {
    if hour < 12 { "a. m." } else { "p. m." }
}
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
/// "04:32", "1:04:32"
pub fn track(s: u64) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Fecha escrita a mano: "15/8/2027", "2027-08-15", "15 de agosto de 2027", "25 dic". Sin año, la próxima vez que llegue.
pub fn parse_date(s: &str, today: Date) -> Option<Date> {
    let s = s.to_lowercase();
    let parts: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty() && *p != "de" && *p != "del").collect();
    let month = |p: &str| -> Option<u8> {
        if let Ok(n) = p.parse() {
            return Some(n);
        }
        (p.chars().count() >= 3).then(|| MONTHS.iter().position(|m| m.starts_with(p) || (p == "set" && *m == "septiembre")))?.map(|i| i as u8 + 1)
    };
    let year = |p: &str| p.parse::<i32>().ok().map(|y| if y < 100 { y + 2000 } else { y });
    match parts[..] {
        [y, m, d] if y.len() == 4 => Date::new(y.parse().ok()?, month(m)?, d.parse().ok()?),
        [d, m, y] => Date::new(year(y)?, month(m)?, d.parse().ok()?),
        [d, m] => {
            let (m, d) = (month(m)?, d.parse().ok()?);
            // Ocho años: el 29 de febrero puede tardar tanto.
            (0..9).filter_map(|i| Date::new(today.year + i, m, d)).find(|x| *x >= today)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(y: i32, m: u8, d: u8) -> Date {
        Date { year: y, month: m, day: d }
    }
    #[test]
    fn calendario() {
        assert_eq!(d(1970, 1, 1).days(), 0);
        assert_eq!(d(2026, 12, 29).weekday(), 1, "martes");
        for n in (0..60_000).step_by(37) {
            assert_eq!(Date::from_days(n).days(), n);
        }
        assert_eq!((d(2028, 2, 5).month_len(), d(2027, 2, 5).month_len(), d(2026, 12, 5).month_len()), (29, 28, 31));
        assert_eq!((d(2026, 12, 31).add_months(2), d(2026, 1, 31).add_months(-1)), (d(2027, 2, 28), d(2025, 12, 31)));
        assert_eq!(Date::new(2027, 2, 29), None);
    }
    #[test]
    fn fechas_a_mano() {
        let hoy = d(2026, 12, 29);
        for s in ["15/8/2027", "15-08-27", "2027-08-15", "15 de agosto de 2027", "15 ago", "15 AGOSTO"] {
            assert_eq!(parse_date(s, hoy), Some(d(2027, 8, 15)), "{s}");
        }
        assert_eq!((parse_date("29 dic", hoy), parse_date("29 feb", hoy)), (Some(hoy), Some(d(2028, 2, 29))));
        for s in ["", "mañana", "31/2/2027", "5", "1/2/3/4", "15 xx"] {
            assert_eq!(parse_date(s, hoy), None, "{s}");
        }
    }
    #[test]
    fn ida_y_vuelta() {
        for t in [1_767_000_000u64, 1_798_570_000] {
            assert_eq!(to_unix(&to_local(t)), Some(t));
        }
        assert_eq!((clock(0, 5, true), clock(0, 5, false), clock(15, 0, false)), ("00:05".into(), "12:05".into(), "3:00".into()));
    }
}
