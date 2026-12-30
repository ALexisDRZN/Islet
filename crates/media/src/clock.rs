//! Posición de la canción a partir de lo que informan las apps, que suelen actualizarla tarde o nunca.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Unidades de WinRT: 100 ns.
const SECOND: i64 = 10_000_000;
/// Segundos entre 1601 (origen de FILETIME) y 1970.
const EPOCH_GAP: i64 = 11_644_473_600;
/// Una fecha más vieja que esto no es creíble (muchas apps dejan 1601).
const MAX_AGE: i64 = 24 * 3600 * SECOND;
/// Las transmisiones en vivo informan duraciones absurdas.
const MAX_DURATION: i64 = 48 * 3600 * SECOND;

/// Línea de tiempo tal cual la da Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raw { pub start: i64, pub end: i64, pub position: i64, pub updated: i64 }
impl Raw {
    pub fn duration(&self) -> Duration {
        let d = self.end.saturating_sub(self.start);
        if d > 0 && d <= MAX_DURATION { to_duration(d) } else { Duration::ZERO }
    }
}

pub fn to_duration(ticks: i64) -> Duration { Duration::from_nanos((ticks.max(0) as u64).saturating_mul(100)) }
pub fn to_ticks(d: Duration) -> i64 { i64::try_from(d.as_nanos() / 100).unwrap_or(i64::MAX) }
pub fn utc_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(to_ticks).unwrap_or(0) + EPOCH_GAP * SECOND
}

#[derive(Debug)]
pub struct Clock {
    raw: Option<Raw>,
    raw_at: Instant,
    /// `position` era cierta en `at`.
    position: Duration,
    at: Instant,
    playing: bool,
    rate: f64,
    seen: Instant,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Self { raw: None, raw_at: now, position: Duration::ZERO, at: now, playing: false, rate: 1.0, seen: now }
    }

    pub fn raw(&self) -> Option<Raw> { self.raw }

    fn position_at(&self, now: Instant) -> Duration {
        if self.playing { self.position + now.saturating_duration_since(self.at).mul_f64(self.rate) } else { self.position }
    }

    /// `new_track`: cambió el título; si la línea de tiempo no se movió, es la de la canción anterior.
    pub fn update(&mut self, raw: Raw, playing: bool, rate: f64, new_track: bool, now: Instant, utc: i64) {
        let rate = if rate.is_finite() && rate > 0.0 { rate.min(16.0) } else { 1.0 };
        let was_playing = self.playing;
        let first = self.raw.is_none();
        if self.raw != Some(raw) {
            let mut position = to_duration(raw.position.saturating_sub(raw.start));
            let age = utc.saturating_sub(raw.updated);
            let credible = raw.updated > 0 && (0..=MAX_AGE).contains(&age);
            let mut at = if credible { now.checked_sub(to_duration(age)).unwrap_or(now) } else { now };
            // Se reanudó después de ese dato: el tiempo en pausa no cuenta.
            if playing && !was_playing && !first && at < self.seen { at = now; }
            // Aplicado a la duración: si ya se habría pasado del final, el dato está viejo y solo sirve la posición.
            let ahead = now.saturating_duration_since(at).mul_f64(rate);
            let end = raw.duration();
            if !end.is_zero() && position + ahead > end + Duration::from_secs(2) { at = now; }
            if !playing {
                if was_playing && !first { position += now.saturating_duration_since(at).mul_f64(rate); }
                at = now;
            }
            (self.position, self.at) = (position, at);
            (self.raw, self.raw_at) = (Some(raw), now);
        } else if new_track && now.saturating_duration_since(self.raw_at) > Duration::from_secs(5) {
            (self.position, self.at) = (Duration::ZERO, now);
        } else if playing != was_playing || rate != self.rate {
            (self.position, self.at) = (self.position_at(now), now);
        }
        self.playing = playing;
        self.rate = rate;
        self.seen = now;
        let end = raw.duration();
        if !end.is_zero() { self.position = self.position.min(end); }
    }

    pub fn odd_rate(&self) -> bool { self.playing && (self.rate - 1.0).abs() > 0.01 }

    /// La interfaz avanza a velocidad normal, así que a otra velocidad se le da la posición ya calculada.
    pub fn sample(&self, now: Instant) -> (Duration, Instant) {
        if !self.odd_rate() { return (self.position, self.at); }
        let mut p = self.position_at(now);
        if let Some(end) = self.raw.map(|r| r.duration()).filter(|d| !d.is_zero()) { p = p.min(end); }
        (p, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: Duration = Duration::from_secs(1);
    const UTC: i64 = 134_000_000_000_000_000;

    fn raw(pos: i64, updated: i64) -> Raw { Raw { start: 0, end: 200 * SECOND, position: pos * SECOND, updated } }
    /// Instante base alejado del origen, para poder restar.
    fn base() -> Instant { Instant::now() + 1000 * S }
    fn shown(c: &Clock, now: Instant) -> f64 {
        let (p, at) = c.sample(now);
        let p = if c.playing { p + now.saturating_duration_since(at) } else { p };
        p.as_secs_f64()
    }
    fn near(a: f64, b: f64) { assert!((a - b).abs() < 0.01, "{a} != {b}"); }

    #[test]
    fn usa_la_hora_del_dato() {
        let t = base();
        let mut c = Clock::new(t);
        c.update(raw(30, UTC - 12 * SECOND), true, 1.0, true, t, UTC);
        near(shown(&c, t), 42.0);
        near(shown(&c, t + 3 * S), 45.0);
    }
    #[test]
    fn fechas_imposibles_se_ignoran() {
        for updated in [0, -5, UTC + 60 * SECOND, UTC - 40 * 24 * 3600 * SECOND] {
            let t = base();
            let mut c = Clock::new(t);
            c.update(raw(30, updated), true, 1.0, true, t, UTC);
            near(shown(&c, t), 30.0);
        }
    }
    #[test]
    fn dato_que_se_pasa_del_final() {
        let t = base();
        let mut c = Clock::new(t);
        c.update(raw(30, UTC - 900 * SECOND), true, 1.0, true, t, UTC);
        near(shown(&c, t), 30.0);
    }
    #[test]
    fn la_pausa_congela_aunque_la_app_no_actualice() {
        let t = base();
        let mut c = Clock::new(t);
        let r = raw(10, UTC);
        c.update(r, true, 1.0, true, t, UTC);
        c.update(r, false, 1.0, false, t + 5 * S, UTC + 5 * SECOND);
        near(shown(&c, t + 60 * S), 15.0);
        c.update(r, true, 1.0, false, t + 60 * S, UTC + 60 * SECOND);
        near(shown(&c, t + 62 * S), 17.0);
    }
    #[test]
    fn al_reanudar_no_cuenta_el_tiempo_en_pausa() {
        let t = base();
        let mut c = Clock::new(t);
        c.update(raw(10, UTC), false, 1.0, true, t, UTC);
        c.update(raw(10, UTC - 1), true, 1.0, false, t + 90 * S, UTC + 90 * SECOND);
        near(shown(&c, t + 90 * S), 10.0);
    }
    #[test]
    fn cancion_nueva_sin_linea_de_tiempo_nueva() {
        let t = base();
        let mut c = Clock::new(t);
        let r = raw(0, UTC);
        c.update(r, true, 1.0, true, t, UTC);
        c.update(r, true, 1.0, true, t + 100 * S, UTC + 100 * SECOND);
        near(shown(&c, t + 101 * S), 1.0);
        // Pero si la línea de tiempo acaba de llegar, el título solo venía un poco atrás.
        let mut c = Clock::new(t);
        c.update(raw(7, UTC), true, 1.0, true, t, UTC);
        c.update(raw(7, UTC), true, 1.0, true, t + S, UTC + SECOND);
        near(shown(&c, t + S), 8.0);
    }
    #[test]
    fn sin_cambios_la_muestra_es_identica() {
        let t = base();
        let mut c = Clock::new(t);
        c.update(raw(7, UTC), true, 1.0, true, t, UTC);
        let a = c.sample(t);
        c.update(raw(7, UTC), true, 1.0, false, t + 9 * S, UTC + 9 * SECOND);
        assert_eq!(a, c.sample(t + 9 * S));
    }
    #[test]
    fn otra_velocidad_y_valores_raros() {
        let t = base();
        let mut c = Clock::new(t);
        c.update(raw(10, UTC), true, 2.0, true, t, UTC);
        near(shown(&c, t + 5 * S), 20.0);
        near(shown(&c, t + 500 * S), 200.0);
        for rate in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            c.update(raw(10, UTC), true, rate, false, t + 5 * S, UTC + 5 * SECOND);
            assert!(!c.odd_rate());
        }
        c.update(Raw { start: i64::MIN, end: i64::MAX, position: i64::MAX, updated: i64::MIN }, true, 1.0, false, t, UTC);
        assert_eq!(Raw { start: 0, end: i64::MAX, position: 0, updated: 0 }.duration(), Duration::ZERO);
        assert_eq!(to_ticks(to_duration(123)), 123);
    }
}
