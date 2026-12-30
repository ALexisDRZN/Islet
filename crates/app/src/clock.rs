//! Hora: el instante que usan las vistas y la conversión entre UTC y hora local.
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// 0 = domingo.
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// Una sola lectura del reloj por cuadro: todo lo que se dibuja coincide.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Segundos desde 1970, con fracción.
    pub unix: f64,
    pub local: Local,
    pub inst: Instant,
    /// Segundos desde que arrancó el programa. En f64: con f32, tras semanas encendida sumar 0.1 s ya no cambia nada.
    pub t: f64,
}

impl Now {
    pub fn read(start: Instant) -> Self {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        Self { unix, local: to_local(unix as u64), inst: Instant::now(), t: start.elapsed().as_secs_f64() }
    }
    pub fn secs(&self) -> u64 {
        self.unix as u64
    }
    /// Segundos enteros que faltan, redondeando hacia arriba: una cuenta de 5 min empieza en 05:00.
    pub fn left(&self, due: u64) -> u64 {
        (due as f64 - self.unix).ceil().max(0.0) as u64
    }
}

/// Segundos entre 1601 (Windows) y 1970 (Unix).
const EPOCH: u64 = 11_644_473_600;

pub fn to_local(unix: u64) -> Local {
    let t = (unix + EPOCH) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut l).is_err() {
            l = utc;
        }
    }
    Local { year: l.wYear, month: l.wMonth, day: l.wDay, weekday: l.wDayOfWeek, hour: l.wHour, minute: l.wMinute, second: l.wSecond }
}

/// Hora local a segundos UTC. None si la fecha no existe.
pub fn to_unix(l: &Local) -> Option<u64> {
    let st = SYSTEMTIME { wYear: l.year, wMonth: l.month, wDayOfWeek: 0, wDay: l.day, wHour: l.hour, wMinute: l.minute, wSecond: l.second, wMilliseconds: 0 };
    let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &st, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    let t = (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64;
    (t / 10_000_000).checked_sub(EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ida_y_vuelta() {
        for t in [1_767_000_000u64, 1_798_570_000, 1_751_000_123] {
            assert_eq!(to_unix(&to_local(t)), Some(t));
        }
        assert_eq!(to_unix(&Local { year: 2026, month: 2, day: 31, ..Default::default() }), None);
    }
    #[test]
    fn faltan() {
        let n = Now { unix: 100.2, local: Local::default(), inst: Instant::now(), t: 0.0 };
        assert_eq!((n.left(400), n.left(101), n.left(90)), (300, 1, 0));
    }
}
