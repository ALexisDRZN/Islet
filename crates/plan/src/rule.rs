//! Repeticiones de iCalendar (RRULE). Se recorren los días de cada periodo y se filtran: más simple que generar
//! fechas, y el costo se mide en días mirados, con un presupuesto que un calendario hostil no puede rebasar.
use crate::time::{civil, days, month_len, weekday, DAY};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Until {
    Day(i64),
    Local(i64),
    Utc(i64),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<Until>,
    /// Bit 1 = enero.
    months: u16,
    /// Bit n = día n del mes, y lo mismo contando desde el final.
    month_days: [u32; 2],
    /// (ordinal o 0, día con 0 = lunes)
    weekdays: Vec<(i16, u8)>,
    positions: Vec<i16>,
    week_start: u8,
}

/// Días mirados que quedan para todo el calendario.
pub struct Budget(pub u64);
impl Budget {
    pub fn take(&mut self, n: u64) -> bool {
        let ok = self.0 >= n;
        self.0 = self.0.saturating_sub(n);
        ok
    }
}

/// "20260131", "20260131T090000" o con Z: (segundos locales, ¿solo fecha?, ¿UTC?).
pub fn parse_stamp(s: &str) -> Option<(i64, bool, bool)> {
    let b = s.trim().as_bytes();
    let (b, utc) = match b.split_last() {
        Some((b'Z' | b'z', r)) => (r, true),
        _ => (b, false),
    };
    let n = |r: std::ops::Range<usize>| b.get(r)?.iter().try_fold(0i64, |a, c| c.is_ascii_digit().then(|| a * 10 + (c - b'0') as i64));
    let (y, m, d) = (n(0..4)?, n(4..6)? as u32, n(6..8)? as u32);
    // Los cumpleaños sin año de Apple empiezan en 1604.
    if !(1600..=9000).contains(&y) || !(1..=12).contains(&m) || d == 0 || d > month_len(y, m) {
        return None;
    }
    let day = days(y, m, d) * DAY;
    if b.len() == 8 {
        return Some((day, true, false));
    }
    let (h, min, s) = (n(9..11)?, n(11..13)?, if b.len() == 13 { 0 } else { n(13..15)? });
    if !matches!(b[8], b'T' | b't') || !matches!(b.len(), 13 | 15) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    Some((day + h * 3600 + min * 60 + s.min(59), false, utc))
}

fn day_name(s: &str) -> Option<u8> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| d.eq_ignore_ascii_case(s)).map(|i| i as u8)
}
fn numbers(v: &str, max: i32) -> Option<Vec<i16>> {
    let mut o = Vec::new();
    for p in v.split(',') {
        let n: i32 = p.trim().parse().ok()?;
        if n == 0 || n.abs() > max {
            return None;
        }
        o.push(n as i16);
    }
    o.sort_unstable();
    o.dedup();
    Some(o)
}

impl Rule {
    /// `None` si la regla está mal o usa algo que no se sabe interpretar: mejor sin repetir que con fechas inventadas.
    pub fn parse(s: &str, start: i64) -> Option<Self> {
        let mut freq = None;
        let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, months: 0, month_days: [0; 2], weekdays: Vec::new(), positions: Vec::new(), week_start: 0 };
        for part in s.trim().split(';').filter(|p| !p.trim().is_empty()) {
            let (k, v) = part.split_once('=')?;
            let v = v.trim();
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return None,
                    })
                }
                "INTERVAL" => r.interval = v.parse::<u32>().ok().filter(|n| *n > 0)? as i64,
                "COUNT" => r.count = Some(v.parse::<u32>().ok().filter(|n| *n > 0)?),
                "UNTIL" => {
                    r.until = Some(match parse_stamp(v)? {
                        (t, true, _) => Until::Day(t.div_euclid(DAY)),
                        (t, _, true) => Until::Utc(t),
                        (t, ..) => Until::Local(t),
                    })
                }
                "BYMONTH" => numbers(v, 12)?.iter().try_for_each(|m| (*m > 0).then(|| r.months |= 1 << m))?,
                "BYMONTHDAY" => numbers(v, 31)?.iter().for_each(|d| r.month_days[(*d < 0) as usize] |= 1 << d.unsigned_abs()),
                "BYDAY" => {
                    for p in v.split(',') {
                        let p = p.trim();
                        let (n, d) = p.split_at_checked(p.len().checked_sub(2)?)?;
                        let n = if n.is_empty() { 0 } else { n.parse::<i16>().ok().filter(|n| *n != 0 && n.abs() <= 53)? };
                        r.weekdays.push((n, day_name(d)?));
                    }
                    r.weekdays.sort_unstable();
                    r.weekdays.dedup();
                }
                "BYSETPOS" => r.positions = numbers(v, 366)?,
                "WKST" => r.week_start = day_name(v)?,
                // Algunos programas repiten aquí la hora de inicio.
                "BYHOUR" if v.parse() == Ok(start.rem_euclid(DAY) / 3600) => {}
                "BYMINUTE" if v.parse() == Ok(start.rem_euclid(3600) / 60) => {}
                "BYSECOND" if v.parse() == Ok(start.rem_euclid(60)) => {}
                k if k.starts_with("X-") => {}
                _ => return None,
            }
        }
        r.freq = freq?;
        if r.freq == Freq::Weekly {
            r.month_days = [0; 2];
        }
        let (_, month, day) = civil(start.div_euclid(DAY));
        let no_days = r.weekdays.is_empty() && r.month_days == [0; 2];
        match r.freq {
            Freq::Weekly if no_days => r.weekdays.push((0, weekday(start.div_euclid(DAY)))),
            Freq::Monthly if no_days => r.month_days[0] = 1 << day,
            Freq::Yearly if no_days => {
                r.month_days[0] = 1 << day;
                if r.months == 0 {
                    r.months = 1 << month;
                }
            }
            _ => {}
        }
        Some(r)
    }
    pub fn until_utc(&self) -> Option<i64> {
        self.until.map(|u| match u {
            Until::Day(d) => (d + 1) * DAY,
            Until::Local(t) | Until::Utc(t) => t,
        })
    }

    fn matches(&self, day: i64) -> bool {
        let (y, m, d) = civil(day);
        if self.months != 0 && self.months >> m & 1 == 0 {
            return false;
        }
        let len = month_len(y, m);
        if self.month_days != [0; 2] && self.month_days[0] >> d & 1 == 0 && self.month_days[1] >> (len - d + 1) & 1 == 0 {
            return false;
        }
        let w = weekday(day);
        self.weekdays.is_empty()
            || self.weekdays.iter().any(|&(n, wd)| {
                if wd != w {
                    return false;
                }
                let (index, total) = match self.freq {
                    Freq::Daily | Freq::Weekly => return true,
                    _ if n == 0 => return true,
                    Freq::Yearly if self.months == 0 => (day - days(y, 1, 1), days(y + 1, 1, 1) - days(y, 1, 1)),
                    _ => (d as i64 - 1, len as i64),
                };
                if n > 0 {
                    index / 7 + 1 == n as i64
                } else {
                    (total - 1 - index) / 7 + 1 == -n as i64
                }
            })
    }

    /// Fechas (hora local de la zona del evento) hasta el día `to`; las anteriores a `from` se pueden omitir. La primera
    /// siempre es `start`. Devuelve `false` si se agotó el presupuesto.
    pub fn expand(&self, start: i64, (from, to): (i64, i64), to_utc: impl Fn(i64) -> i64, budget: &mut Budget, mut out: impl FnMut(i64)) -> bool {
        let (first, time) = (start.div_euclid(DAY), start.rem_euclid(DAY));
        let ended = |t: i64| match self.until {
            None => false,
            Some(Until::Day(d)) => t.div_euclid(DAY) > d,
            Some(Until::Local(u)) => t > u,
            Some(Until::Utc(u)) => to_utc(t) > u,
        };
        if first > to {
            return true;
        }
        out(start);
        let mut seen = 1;
        let (y0, m0, _) = civil(first);
        let month0 = y0 * 12 + m0 as i64 - 1;
        let week0 = first - (weekday(first) as i64 - self.week_start as i64).rem_euclid(7);
        // Sin COUNT no hace falta contar desde el principio.
        let near = from.max(first);
        let mut k = match (self.count, self.freq) {
            (Some(_), _) => 0,
            (_, Freq::Daily) => (near - first) / self.interval,
            (_, Freq::Weekly) => (near - week0) / 7 / self.interval,
            (_, Freq::Monthly) => {
                let (y, m, _) = civil(near);
                (y * 12 + m as i64 - 1 - month0) / self.interval
            }
            (_, Freq::Yearly) => (civil(near).0 - y0) / self.interval,
        };
        let mut set = Vec::new();
        loop {
            // `interval` cabe en 32 bits y `k` está acotado por el año 9000: no desborda.
            let step = k * self.interval;
            k += 1;
            let (a, b) = match self.freq {
                Freq::Daily => (first + step, first + step + 1),
                Freq::Weekly => (week0 + 7 * step, week0 + 7 * step + 7),
                Freq::Monthly => {
                    let m = month0 + step;
                    let a = days(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1);
                    (a, a + month_len(m.div_euclid(12), m.rem_euclid(12) as u32 + 1) as i64)
                }
                Freq::Yearly => (days(y0 + step, 1, 1), days(y0 + step + 1, 1, 1)),
            };
            if a > to {
                return true;
            }
            if !budget.take((b - a) as u64 * (1 + self.weekdays.len() as u64 / 7)) {
                return false;
            }
            set.clear();
            set.extend((a..b).filter(|d| self.matches(*d)));
            let n = set.len();
            for (i, d) in set.iter().enumerate() {
                let chosen = self.positions.is_empty() || [i as i16 + 1, i as i16 - n as i16].iter().any(|p| self.positions.binary_search(p).is_ok());
                // El inicio ya se contó, coincida o no con la regla.
                if !chosen || *d <= first {
                    continue;
                }
                let t = d * DAY + time;
                if *d > to || self.count.is_some_and(|c| seen >= c) || ended(t) {
                    return true;
                }
                seen += 1;
                if *d >= from {
                    out(t);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::tests::at;

    fn run(rule: &str, start: i64, to: (i64, u32, u32)) -> Vec<String> {
        let r = Rule::parse(rule, start).unwrap_or_else(|| panic!("{rule}"));
        let mut v = Vec::new();
        assert!(r.expand(start, (i64::MIN / DAY, days(to.0, to.1, to.2)), |t| t, &mut Budget(10_000_000), |t| v.push(t)));
        v.iter().map(|t| { let (_, m, d) = civil(t.div_euclid(DAY)); format!("{m}/{d}") }).collect()
    }
    const S: fn(i64, u32, u32) -> i64 = |y, m, d| days(y, m, d) * DAY + 9 * 3600;

    /// Ejemplos del RFC 5545, §3.8.5.3 (empiezan el martes 2 de septiembre de 1997, 9:00).
    #[test]
    fn ejemplos_del_rfc() {
        let s = S(1997, 9, 2);
        let list = |r: &str, to| run(r, s, to).join(" ");
        assert_eq!(run("FREQ=DAILY;COUNT=10", s, (1998, 1, 1)).len(), 10);
        assert_eq!(run("FREQ=DAILY;UNTIL=19971224T000000Z", s, (1999, 1, 1)).last().unwrap(), "12/23");
        assert_eq!(list("FREQ=DAILY;INTERVAL=10;COUNT=5", (1999, 1, 1)), "9/2 9/12 9/22 10/2 10/12");
        assert_eq!(list("FREQ=WEEKLY;INTERVAL=2;UNTIL=19971224T000000Z;WKST=SU;BYDAY=MO,WE,FR", (1999, 1, 1)), "9/2 9/3 9/5 9/15 9/17 9/19 9/29 10/1 10/3 10/13 10/15 10/17 10/27 10/29 10/31 11/10 11/12 11/14 11/24 11/26 11/28 12/8 12/10 12/12 12/22");
        assert_eq!(list("FREQ=WEEKLY;INTERVAL=2;COUNT=8;WKST=SU;BYDAY=TU,TH", (1999, 1, 1)), "9/2 9/4 9/16 9/18 9/30 10/2 10/14 10/16");
        assert_eq!(run("FREQ=MONTHLY;COUNT=10;BYDAY=1FR", S(1997, 9, 5), (1999, 1, 1)).join(" "), "9/5 10/3 11/7 12/5 1/2 2/6 3/6 4/3 5/1 6/5");
        assert_eq!(run("FREQ=MONTHLY;INTERVAL=2;COUNT=10;BYDAY=1SU,-1SU", S(1997, 9, 7), (1999, 1, 1)).join(" "), "9/7 9/28 11/2 11/30 1/4 1/25 3/1 3/29 5/3 5/31");
        assert_eq!(run("FREQ=MONTHLY;COUNT=6;BYDAY=-2MO", S(1997, 9, 22), (1999, 1, 1)).join(" "), "9/22 10/20 11/17 12/22 1/19 2/16");
        assert_eq!(run("FREQ=MONTHLY;BYMONTHDAY=-3;COUNT=6", S(1997, 9, 28), (1999, 1, 1)).join(" "), "9/28 10/29 11/28 12/29 1/29 2/26");
        assert_eq!(run("FREQ=MONTHLY;COUNT=10;BYMONTHDAY=1,-1", S(1997, 9, 30), (1999, 1, 1)).join(" "), "9/30 10/1 10/31 11/1 11/30 12/1 12/31 1/1 1/31 2/1");
        assert_eq!(run("FREQ=YEARLY;COUNT=10;BYMONTH=6,7", S(1997, 6, 10), (2003, 1, 1)).join(" "), "6/10 7/10 6/10 7/10 6/10 7/10 6/10 7/10 6/10 7/10");
        assert_eq!(run("FREQ=YEARLY;BYDAY=20MO;COUNT=3", S(1997, 5, 19), (2003, 1, 1)).join(" "), "5/19 5/18 5/17");
        assert_eq!(run("FREQ=YEARLY;BYMONTH=3;BYDAY=TH;COUNT=11", S(1997, 3, 13), (2003, 1, 1)).join(" "), "3/13 3/20 3/27 3/5 3/12 3/19 3/26 3/4 3/11 3/18 3/25");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13;COUNT=6", s, (2003, 1, 1)).join(" "), "9/2 2/13 3/13 11/13 8/13 10/13");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=SA;BYMONTHDAY=7,8,9,10,11,12,13;COUNT=4", S(1997, 9, 13), (2003, 1, 1)).join(" "), "9/13 10/11 11/8 12/13");
        assert_eq!(run("FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8;COUNT=3", S(1996, 11, 5), (2010, 1, 1)).join(" "), "11/5 11/7 11/2");
        assert_eq!(run("FREQ=MONTHLY;COUNT=3;BYDAY=TU,WE,TH;BYSETPOS=3", S(1997, 9, 4), (2003, 1, 1)).join(" "), "9/4 10/7 11/6");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2;COUNT=7", S(1997, 9, 29), (2003, 1, 1)).join(" "), "9/29 10/30 11/27 12/30 1/29 2/26 3/30");
        let wkst = S(1997, 8, 5);
        assert_eq!(run("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO", wkst, (1999, 1, 1)).join(" "), "8/5 8/10 8/19 8/24");
        assert_eq!(run("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU", wkst, (1999, 1, 1)).join(" "), "8/5 8/17 8/19 8/31");
        assert_eq!(run("FREQ=MONTHLY;BYMONTHDAY=15,30;COUNT=5", S(2007, 1, 15), (2009, 1, 1)).join(" "), "1/15 1/30 2/15 3/15 3/30");
    }
    #[test]
    fn dias_que_no_existen_se_saltan() {
        assert_eq!(run("FREQ=MONTHLY;COUNT=4", S(2026, 1, 31), (2027, 1, 1)).join(" "), "1/31 3/31 5/31 7/31");
        assert_eq!(run("FREQ=YEARLY", S(2024, 2, 29), (2033, 1, 1)).join(" "), "2/29 2/29 2/29");
        assert_eq!(run("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", S(2024, 1, 1), (2050, 1, 1)).len(), 1);
    }
    #[test]
    fn limites_de_until() {
        let s = S(2026, 1, 5);
        assert_eq!(run("FREQ=DAILY;UNTIL=20260107", s, (2027, 1, 1)).len(), 3);
        assert_eq!(run("FREQ=DAILY;UNTIL=20260107T090000", s, (2027, 1, 1)).len(), 3);
        assert_eq!(run("FREQ=DAILY;UNTIL=20260107T085959Z", s, (2027, 1, 1)).len(), 2);
        // UNTIL en UTC se compara en la zona del evento.
        let r = Rule::parse("FREQ=DAILY;UNTIL=20260107T150000Z", s).unwrap();
        let mut n = 0;
        r.expand(s, (0, days(2027, 1, 1)), |t| t + 6 * 3600, &mut Budget(1000), |_| n += 1);
        assert_eq!(n, 3);
    }
    /// Empezar cerca de la ventana da lo mismo que recorrer desde el principio.
    #[test]
    fn saltar_al_presente_no_cambia_nada() {
        let start = S(2003, 5, 14);
        let (from, to) = (days(2026, 11, 20), days(2027, 1, 20));
        for rule in ["FREQ=DAILY;INTERVAL=7", "FREQ=DAILY;INTERVAL=11;BYMONTH=12", "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,SU;WKST=SU", "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,SU", "FREQ=MONTHLY;INTERVAL=5", "FREQ=MONTHLY;BYDAY=-1FR", "FREQ=YEARLY;INTERVAL=1;BYMONTH=1,12;BYDAY=2WE", "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1,-1"] {
            let r = Rule::parse(rule, start).unwrap();
            let get = |from: i64| {
                let mut v = Vec::new();
                assert!(r.expand(start, (from, to), |t| t, &mut Budget(1_000_000), |t| v.push(t)));
                v.retain(|t| *t >= days(2026, 11, 20) * DAY);
                v
            };
            assert_eq!(get(from), get(0), "{rule}");
        }
    }
    #[test]
    fn reglas_que_no_se_entienden() {
        let s = S(2026, 1, 5);
        for r in ["", "FREQ", "FREQ=HOURLY", "FREQ=SECONDLY", "COUNT=3", "FREQ=DAILY;INTERVAL=0", "FREQ=DAILY;COUNT=0", "FREQ=DAILY;COUNT=-1", "FREQ=DAILY;INTERVAL=99999999999", "FREQ=YEARLY;BYWEEKNO=20", "FREQ=DAILY;BYHOUR=9,10", "FREQ=WEEKLY;BYDAY=XX", "FREQ=WEEKLY;BYDAY=ñ", "FREQ=WEEKLY;BYDAY=€", "FREQ=MONTHLY;BYDAY=0MO", "FREQ=MONTHLY;BYMONTHDAY=32", "FREQ=YEARLY;BYMONTH=13", "FREQ=YEARLY;BYMONTH=-1", "FREQ=DAILY;UNTIL=ayer", "FREQ=DAILY;BYSETPOS=0"] {
            assert!(Rule::parse(r, s).is_none(), "{r}");
        }
        assert!(Rule::parse("freq=daily;byhour=9;byminute=0;bysecond=0;X-ALGO=1;", s).is_some());
    }
    #[test]
    fn el_presupuesto_corta() {
        let r = Rule::parse("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30;COUNT=5", at(1601, 1, 1, 0, 0)).unwrap();
        let mut b = Budget(5000);
        assert!(!r.expand(at(1601, 1, 1, 0, 0), (0, days(2027, 1, 1)), |t| t, &mut b, |_| {}));
        assert_eq!(b.0, 0);
        // El intervalo más grande posible no desborda.
        let r = Rule::parse("FREQ=YEARLY;INTERVAL=4294967295", at(2026, 1, 1, 0, 0)).unwrap();
        assert!(r.expand(at(2026, 1, 1, 0, 0), (0, days(2027, 1, 1)), |t| t, &mut Budget(5000), |_| {}));
    }
    #[test]
    fn sellos_de_tiempo() {
        assert_eq!(parse_stamp("20260131"), Some((at(2026, 1, 31, 0, 0), true, false)));
        assert_eq!(parse_stamp("20260131T0905"), Some((at(2026, 1, 31, 9, 5), false, false)));
        assert_eq!(parse_stamp("20260131T090500Z"), Some((at(2026, 1, 31, 9, 5), false, true)));
        for s in ["", "Z", "2026013", "20260230", "20261301", "20260131T", "20260131T9", "20260131X090500", "20260131T250000", "20260131T0905000", "-0260131", "ñ0260131", "00000000"] {
            assert_eq!(parse_stamp(s), None, "{s}");
        }
    }
}
