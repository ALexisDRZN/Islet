//! Fechas civiles, zonas horarias y el reloj. Segundos UTC desde 1970 (`i64`) para instantes; "local" son los mismos
//! segundos contados sobre la hora de pared de una zona.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::{
    Foundation::SYSTEMTIME,
    System::Time::{GetDynamicTimeZoneInformation, GetTimeZoneInformationForYear, DYNAMIC_TIME_ZONE_INFORMATION, TIME_ZONE_INFORMATION},
};

pub const DAY: i64 = 86_400;

/// Días desde 1970 (algoritmo de Hinnant).
pub fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m as i64 + if m > 2 { -3 } else { 9 }) + 2) / 5 + d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}
/// 0 = lunes.
pub fn weekday(days: i64) -> u8 {
    (days + 3).rem_euclid(7) as u8
}
pub fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
pub fn month_len(y: i64, m: u32) -> u32 {
    match m {
        2 => 28 + leap(y) as u32,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Desfases respecto a UTC, en segundos: el inicial y cada cambio con el instante UTC en que ocurre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub base: i64,
    pub changes: Vec<(i64, i64)>,
}
impl Zone {
    pub fn fixed(offset: i64) -> Self {
        Self { base: offset, changes: Vec::new() }
    }
    pub fn offset(&self, utc: i64) -> i64 {
        match self.changes.partition_point(|c| c.0 <= utc) {
            0 => self.base,
            n => self.changes[n - 1].1,
        }
    }
    pub fn to_local(&self, utc: i64) -> i64 {
        utc + self.offset(utc)
    }
    /// Hora repetida: la primera. Hora que no existe: con el desfase anterior al salto, como pide el RFC 5545.
    pub fn to_utc(&self, local: i64) -> i64 {
        let before = self.offset(local - DAY);
        let after = self.offset(local + DAY);
        [before, after].into_iter().map(|o| local - o).find(|u| self.to_local(*u) == local).unwrap_or(local - before)
    }
    pub fn day(&self, utc: i64) -> i64 {
        self.to_local(utc).div_euclid(DAY)
    }
    /// Zona de Windows por su nombre de registro, válida entre esos años. `None`: este Windows no la conoce.
    pub fn windows(name: &str, years: (i64, i64)) -> Option<Self> {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // El nombre viene de un archivo ajeno y termina en una clave del registro.
        let safe = |c: u8| c.is_ascii_alphanumeric() || b" .+-()".contains(&c);
        if name.is_empty() || name.len() >= z.TimeZoneKeyName.len() || !name.bytes().all(safe) {
            return None;
        }
        z.TimeZoneKeyName.iter_mut().zip(name.bytes()).for_each(|(a, b)| *a = b as u16);
        Self::from_windows(&z, years)
    }
    fn from_windows(z: &DYNAMIC_TIME_ZONE_INFORMATION, (from, to): (i64, i64)) -> Option<Self> {
        let mut rules = Vec::new();
        for y in from..=to {
            let mut t = TIME_ZONE_INFORMATION::default();
            // SAFETY: ambas estructuras viven durante la llamada.
            unsafe { GetTimeZoneInformationForYear(y as u16, Some(z), &mut t) }.ok()?;
            rules.push((y, t));
        }
        Some(from_rules(&rules))
    }
    pub fn system(years: (i64, i64)) -> Self {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // SAFETY: solo escribe en `z`.
        unsafe { GetDynamicTimeZoneInformation(&mut z) };
        let fixed = Self::fixed(-(z.Bias as i64 + z.StandardBias as i64) * 60);
        // "Ajustar automáticamente al horario de verano" apagado.
        if z.DynamicDaylightTimeDisabled != 0 {
            return fixed;
        }
        Self::from_windows(&z, years).unwrap_or(fixed)
    }
}
/// Hora de pared, en segundos, del cambio que Windows describe como "último domingo de octubre a las 3:00".
fn change_at(year: i64, s: &SYSTEMTIME) -> i64 {
    let m = (s.wMonth as u32).clamp(1, 12);
    let day = if s.wYear != 0 {
        days(year, m, (s.wDay as u32).max(1))
    } else {
        let first = days(year, m, 1);
        let ahead = ((s.wDayOfWeek as i64 + 6) - weekday(first) as i64).rem_euclid(7);
        let mut d = first + ahead + 7 * (s.wDay as i64 - 1).clamp(0, 4);
        while d >= first + month_len(year, m) as i64 {
            d -= 7;
        }
        d
    };
    // Hay zonas que cambian a las 23:59:59.999.
    day * DAY + s.wHour as i64 * 3600 + s.wMinute as i64 * 60 + s.wSecond as i64 + (s.wMilliseconds >= 500) as i64
}
fn from_rules(rules: &[(i64, TIME_ZONE_INFORMATION)]) -> Zone {
    let mut z = Zone::default();
    for (i, (y, t)) in rules.iter().enumerate() {
        let new_year = days(*y, 1, 1) * DAY;
        let mut add = |at: i64, offset: i64| {
            if i == 0 && at == i64::MIN {
                z.base = offset;
            } else if z.changes.last().map_or(z.base, |c| c.1) != offset {
                z.changes.push((at, offset));
            }
        };
        let start = |offset: i64| if i == 0 { i64::MIN } else { new_year - offset };
        if t.StandardDate.wMonth == 0 || t.DaylightDate.wMonth == 0 {
            let o = -(t.Bias as i64) * 60;
            add(start(o), o);
            continue;
        }
        let standard = -(t.Bias as i64 + t.StandardBias as i64) * 60;
        let summer = -(t.Bias as i64 + t.DaylightBias as i64) * 60;
        let (on, off) = (change_at(*y, &t.DaylightDate) - standard, change_at(*y, &t.StandardDate) - summer);
        let (a, b) = if on < off { ((on, summer), (off, standard)) } else { ((off, standard), (on, summer)) };
        add(start(b.1), b.1);
        add(a.0, a.1);
        add(b.0, b.1);
    }
    z
}

/// Una lectura de ambos relojes. `Instant` en Windows también corre con el equipo suspendido.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Milisegundos UTC desde 1970.
    pub wall: i64,
    pub mono: Instant,
}
impl Now {
    pub fn read() -> Self {
        Self { wall: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64), mono: Instant::now() }
    }
    pub fn secs(&self) -> i64 {
        self.wall.div_euclid(1000)
    }
    /// Hora de reloj, en ms, que habrá en `at`.
    pub fn wall_at(&self, at: Instant) -> i64 {
        match at.checked_duration_since(self.mono) {
            Some(d) => self.wall.saturating_add(d.as_millis() as i64),
            None => self.wall.saturating_sub((self.mono - at).as_millis() as i64),
        }
    }
}
pub fn ms(n: i64) -> Duration {
    Duration::from_millis(n.max(0) as u64)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn at(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
        days(y, m, d) * DAY + h * 3600 + min * 60
    }
    pub fn madrid() -> Zone {
        Zone::windows("Romance Standard Time", (2020, 2032)).unwrap()
    }
    #[test]
    fn fechas_civiles() {
        assert_eq!((days(1970, 1, 1), days(2000, 3, 1), days(1601, 1, 1)), (0, 11_017, -134_774));
        for d in -140_000..200_000 {
            let (y, m, dd) = civil(d);
            assert_eq!(days(y, m, dd), d);
            assert!((1..=month_len(y, m)).contains(&dd));
        }
        assert_eq!(weekday(days(2026, 12, 28)), 0);
        assert_eq!(weekday(days(1969, 12, 28)), 6);
    }
    #[test]
    fn horario_de_verano_de_madrid() {
        let z = madrid();
        assert_eq!(z.offset(at(2026, 1, 15, 0, 0)), 3600);
        assert_eq!(z.offset(at(2026, 3, 29, 0, 59)), 3600);
        assert_eq!(z.offset(at(2026, 3, 29, 1, 0)), 7200);
        assert_eq!(z.offset(at(2026, 10, 25, 0, 59)), 7200);
        assert_eq!(z.offset(at(2026, 10, 25, 1, 0)), 3600);
        // 2:30 no existe el 29 de marzo: suena a las 3:30. El 25 de octubre existe dos veces: la primera.
        assert_eq!(z.to_local(z.to_utc(at(2026, 3, 29, 2, 30))), at(2026, 3, 29, 3, 30));
        assert_eq!(z.to_utc(at(2026, 10, 25, 2, 30)), at(2026, 10, 25, 0, 30));
    }
    #[test]
    fn hemisferio_sur_y_mexico() {
        let z = Zone::windows("AUS Eastern Standard Time", (2025, 2028)).unwrap();
        assert_eq!((z.offset(at(2026, 1, 1, 0, 0)), z.offset(at(2026, 7, 1, 0, 0)), z.offset(at(2026, 12, 1, 0, 0))), (39_600, 36_000, 39_600));
        // México dejó el horario de verano en 2022.
        let z = Zone::windows("Central Standard Time (Mexico)", (2021, 2028)).unwrap();
        assert_eq!((z.offset(at(2021, 7, 1, 0, 0)), z.offset(at(2026, 7, 1, 0, 0))), (-18_000, -21_600));
    }
    /// Contra la propia conversión de Windows, cada 6 h durante dos años.
    #[test]
    fn coincide_con_windows() {
        use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;
        for name in ["Romance Standard Time", "Pacific Standard Time", "AUS Eastern Standard Time", "Pacific SA Standard Time", "UTC", "India Standard Time", "Lord Howe Standard Time", "Cuba Standard Time"] {
            let z = Zone::windows(name, (2024, 2029)).unwrap();
            let mut w = DYNAMIC_TIME_ZONE_INFORMATION::default();
            w.TimeZoneKeyName.iter_mut().zip(name.encode_utf16()).for_each(|(a, b)| *a = b);
            // La misma estructura que usa Windows trae también las reglas por omisión.
            unsafe { GetTimeZoneInformationForYear(2026, Some(&w), &mut *(&mut w as *mut _ as *mut TIME_ZONE_INFORMATION)) }.unwrap();
            for i in 0..2920 {
                let t = at(2025, 6, 1, 0, 0) + i * 6 * 3600;
                let ((y, m, d), h) = (civil(t.div_euclid(DAY)), t.rem_euclid(DAY) / 3600);
                let s = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: h as u16, ..Default::default() };
                let mut o = SYSTEMTIME::default();
                assert!(unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&w), &s, &mut o) }.is_ok());
                let local = at(o.wYear as i64, o.wMonth as u32, o.wDay as u32, o.wHour as i64, o.wMinute as i64);
                assert_eq!(z.to_local(t), local, "{name} {y}-{m}-{d} {h}h");
            }
        }
    }
    #[test]
    fn nombres_hostiles() {
        for n in ["", "No Existe", "..\\Romance Standard Time", "Romance Standard Time\\Dynamic DST", &"a".repeat(500), "ñ"] {
            assert!(Zone::windows(n, (2025, 2027)).is_none(), "{n}");
        }
    }
}
