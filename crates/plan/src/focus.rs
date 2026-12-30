//! Pomodoro y cronómetro. Guardan instantes, no cuentas: la interfaz calcula el tiempo al dibujar y nadie gira.
use crate::time::{ms, Now, Zone};
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Más tarde que esto, el fin de una fase ocurrió con la PC suspendida o Islet cerrado.
const LATE: Duration = Duration::from_secs(60);
const MAX_LAPS: usize = 1000;
/// Un cronómetro olvidado o un archivo tocado a mano no llega más allá.
const MAX_ELAPSED: Duration = Duration::from_secs(1000 * 3600);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Work,
    ShortBreak,
    LongBreak,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroSettings {
    /// Minutos.
    pub work: u32,
    pub short_break: u32,
    pub long_break: u32,
    /// Sesiones de trabajo antes del descanso largo.
    pub every: u32,
    /// Pedir No molestar durante el trabajo (`PlanEvent::Focus`).
    pub focus: bool,
}
impl Default for PomodoroSettings {
    fn default() -> Self {
        Self { work: 25, short_break: 5, long_break: 15, every: 4, focus: false }
    }
}
impl PomodoroSettings {
    fn valid(self) -> Self {
        let m = |n: u32| n.clamp(1, 240);
        Self { work: m(self.work), short_break: m(self.short_break), long_break: m(self.long_break), every: self.every.clamp(1, 12), focus: self.focus }
    }
    fn length(&self, p: Phase) -> Duration {
        let min = match p {
            Phase::Work => self.work,
            Phase::ShortBreak => self.short_break,
            Phase::LongBreak => self.long_break,
        };
        Duration::from_secs(min as u64 * 60)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Fase lista, sin empezar.
    Ready,
    Running { ends: Instant },
    Paused { left: Duration },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pomodoro {
    pub settings: PomodoroSettings,
    pub phase: Phase,
    pub status: Status,
    /// Duración de la fase actual: no cambia si se tocan los ajustes a la mitad.
    pub total: Duration,
    /// Sesión de trabajo dentro del ciclo, desde 1.
    pub round: u32,
    pub sessions_today: u32,
}
impl Pomodoro {
    pub fn left(&self, now: Instant) -> Duration {
        match self.status {
            Status::Ready => self.total,
            Status::Running { ends } => ends.saturating_duration_since(now),
            Status::Paused { left } => left,
        }
    }
    /// De 0 a 1.
    pub fn progress(&self, now: Instant) -> f32 {
        1.0 - self.left(now).as_secs_f32() / self.total.as_secs_f32().max(1.0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Finished,
    /// Terminó con la PC suspendida o Islet cerrado: la fase nueva espera a que el usuario la empiece.
    FinishedAway,
    Skipped,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum SavedStatus {
    Ready,
    /// Hora de reloj, en ms.
    Ends(i64),
    Left(i64),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedPomodoro {
    settings: PomodoroSettings,
    phase: Phase,
    status: SavedStatus,
    total: i64,
    round: u32,
    day: i64,
    sessions: u32,
}

pub struct Timer {
    p: Pomodoro,
    /// Día local al que pertenecen las sesiones.
    day: i64,
}
impl Default for Timer {
    fn default() -> Self {
        let s = PomodoroSettings::default();
        Self { p: Pomodoro { settings: s, phase: Phase::Work, status: Status::Ready, total: s.length(Phase::Work), round: 1, sessions_today: 0 }, day: 0 }
    }
}
/// (fase anterior, fase nueva, motivo)
pub type Change = (Phase, Phase, Cause);
impl Timer {
    pub fn load(s: SavedPomodoro, now: Now, zone: &Zone) -> (Self, Option<Change>) {
        let settings = s.settings.valid();
        let total = ms(s.total).clamp(Duration::from_secs(60), Duration::from_secs(240 * 60));
        let (mut status, mut late) = (Status::Ready, None);
        match s.status {
            SavedStatus::Ready => {}
            SavedStatus::Left(l) => status = Status::Paused { left: ms(l).min(total) },
            SavedStatus::Ends(at) if at > now.wall => status = Status::Running { ends: now.mono + ms(at - now.wall).min(total) },
            SavedStatus::Ends(at) => late = Some(ms(now.wall - at)),
        }
        let mut t = Self { p: Pomodoro { settings, phase: s.phase, status, total, round: s.round.clamp(1, settings.every), sessions_today: s.sessions }, day: s.day };
        let change = late.map(|l| t.finish(l, now, zone));
        t.roll(now, zone);
        (t, change)
    }
    pub fn save(&self, now: Now) -> SavedPomodoro {
        let status = match self.p.status {
            Status::Ready => SavedStatus::Ready,
            Status::Running { ends } => SavedStatus::Ends(now.wall_at(ends)),
            Status::Paused { left } => SavedStatus::Left(left.as_millis() as i64),
        };
        SavedPomodoro { settings: self.p.settings, phase: self.p.phase, status, total: self.p.total.as_millis() as i64, round: self.p.round, day: self.day, sessions: self.p.sessions_today }
    }
    pub fn view(&self) -> Pomodoro {
        self.p
    }
    pub fn ends(&self) -> Option<Instant> {
        match self.p.status {
            Status::Running { ends } => Some(ends),
            _ => None,
        }
    }
    /// Hasta cuándo conviene no molestar.
    pub fn quiet(&self) -> Option<Instant> {
        self.ends().filter(|_| self.p.settings.focus && self.p.phase == Phase::Work)
    }
    pub fn start(&mut self, now: Now) -> bool {
        let left = match self.p.status {
            Status::Running { .. } => return false,
            _ => self.p.left(now.mono),
        };
        self.p.status = Status::Running { ends: now.mono + left };
        true
    }
    pub fn pause(&mut self, now: Now) -> bool {
        let Status::Running { .. } = self.p.status else { return false };
        self.p.status = Status::Paused { left: self.p.left(now.mono) };
        true
    }
    pub fn reset(&mut self) -> bool {
        let before = self.p;
        (self.p.phase, self.p.round, self.p.status) = (Phase::Work, 1, Status::Ready);
        self.p.total = self.p.settings.length(Phase::Work);
        self.p != before
    }
    pub fn configure(&mut self, s: PomodoroSettings) -> bool {
        let before = self.p;
        self.p.settings = s.valid();
        self.p.round = self.p.round.min(self.p.settings.every);
        if self.p.status == Status::Ready {
            self.p.total = self.p.settings.length(self.p.phase);
        }
        self.p != before
    }
    fn advance(&mut self) {
        let (phase, round) = match self.p.phase {
            Phase::Work if self.p.round >= self.p.settings.every => (Phase::LongBreak, self.p.round),
            Phase::Work => (Phase::ShortBreak, self.p.round),
            Phase::ShortBreak => (Phase::Work, self.p.round % self.p.settings.every + 1),
            Phase::LongBreak => (Phase::Work, 1),
        };
        (self.p.phase, self.p.round) = (phase, round);
        self.p.total = self.p.settings.length(phase);
    }
    /// Pasa a la siguiente fase sin contar la sesión. Si corría, la nueva también corre.
    pub fn skip(&mut self, now: Now) -> Change {
        let from = self.p.phase;
        let running = self.ends().is_some();
        self.advance();
        self.p.status = if running { Status::Running { ends: now.mono + self.p.total } } else { Status::Ready };
        (from, self.p.phase, Cause::Skipped)
    }
    fn finish(&mut self, late: Duration, now: Now, zone: &Zone) -> Change {
        let from = self.p.phase;
        if from == Phase::Work {
            // Cuenta para el día en que terminó, no para el día en que se encendió la PC.
            let day = zone.day((now.wall - late.as_millis() as i64).div_euclid(1000));
            if day != self.day {
                (self.day, self.p.sessions_today) = (day, 0);
            }
            self.p.sessions_today = self.p.sessions_today.saturating_add(1);
        }
        self.advance();
        // Con retraso no se inventan las fases que habrían seguido.
        let away = late > LATE;
        self.p.status = if away { Status::Ready } else { Status::Running { ends: now.mono + self.p.total.saturating_sub(late) } };
        (from, self.p.phase, if away { Cause::FinishedAway } else { Cause::Finished })
    }
    pub fn tick(&mut self, now: Now, zone: &Zone) -> Option<Change> {
        let ends = self.ends().filter(|e| *e <= now.mono)?;
        Some(self.finish(now.mono - ends, now, zone))
    }
    /// Al cambiar el día, las sesiones vuelven a cero.
    pub fn roll(&mut self, now: Now, zone: &Zone) -> bool {
        let old = self.p.sessions_today != 0 && zone.day(now.secs()) != self.day;
        if old {
            self.p.sessions_today = 0;
        }
        old
    }
}

/// Tiempo en `now`: lo acumulado más lo que va desde `since`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stopwatch {
    pub since: Option<Instant>,
    pub before: Duration,
    /// Tiempo total en el que se marcó cada vuelta.
    pub laps: Arc<Vec<Duration>>,
}
impl Stopwatch {
    pub fn elapsed(&self, now: Instant) -> Duration {
        self.before + self.since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }
    /// Duración de cada vuelta, sin la que está en curso.
    pub fn lap_times(&self) -> Vec<Duration> {
        let starts = std::iter::once(&Duration::ZERO).chain(self.laps.iter());
        self.laps.iter().zip(starts).map(|(b, a)| b.saturating_sub(*a)).collect()
    }
    pub(crate) fn start(&mut self, now: Now) -> bool {
        self.since.is_none() && {
            self.since = Some(now.mono);
            true
        }
    }
    pub(crate) fn pause(&mut self, now: Now) -> bool {
        self.since.is_some() && {
            self.before = self.elapsed(now.mono);
            self.since = None;
            true
        }
    }
    pub(crate) fn lap(&mut self, now: Now) -> bool {
        self.since.is_some() && self.laps.len() < MAX_LAPS && {
            let at = self.elapsed(now.mono);
            Arc::make_mut(&mut self.laps).push(at);
            true
        }
    }
    pub(crate) fn reset(&mut self) -> bool {
        *self != Self::default() && {
            *self = Self::default();
            true
        }
    }
    pub(crate) fn save(&self, now: Now) -> SavedStopwatch {
        SavedStopwatch { since: self.since.map(|s| now.wall_at(s)), before: self.before.as_millis() as i64, laps: self.laps.iter().map(|l| l.as_millis() as i64).collect() }
    }
    /// Si corría, siguió corriendo mientras Islet estuvo cerrado.
    pub(crate) fn load(s: SavedStopwatch, now: Now) -> Self {
        let before = ms(s.before) + s.since.map_or(Duration::ZERO, |w| ms(now.wall.saturating_sub(w)));
        // El instante original puede ser anterior al arranque de la PC, y entonces no se puede representar.
        Self { since: s.since.map(|_| now.mono), before: before.min(MAX_ELAPSED), laps: Arc::new(s.laps.into_iter().take(MAX_LAPS).map(ms).collect()) }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedStopwatch {
    since: Option<i64>,
    before: i64,
    laps: Vec<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::tests::{at, madrid};
    const S: Duration = Duration::from_secs(1);
    const MIN: Duration = Duration::from_secs(60);
    fn t0() -> Now {
        Now { wall: at(2026, 12, 28, 9, 0) * 1000, mono: Instant::now() }
    }
    fn plus(n: Now, d: Duration) -> Now {
        Now { wall: n.wall + d.as_millis() as i64, mono: n.mono + d }
    }
    fn saved<T: Serialize + serde::de::DeserializeOwned>(s: T) -> T {
        serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap()
    }

    #[test]
    fn un_ciclo_completo_sin_deriva() {
        let (z, start) = (madrid(), t0());
        let mut t = Timer::default();
        assert!(t.start(start) && !t.start(start));
        let mut at = Duration::ZERO;
        let mut seen = Vec::new();
        for _ in 0..9 {
            at += t.p.total;
            assert_eq!(t.tick(plus(start, at - Duration::from_millis(1)), &z), None);
            // El hilo despierta siempre 40 ms tarde: no debe acumularse.
            let (_, to, cause) = t.tick(plus(start, at + Duration::from_millis(40)), &z).unwrap();
            assert_eq!(cause, Cause::Finished);
            seen.push((to, t.p.round));
        }
        use Phase::*;
        assert_eq!(seen, [(ShortBreak, 1), (Work, 2), (ShortBreak, 2), (Work, 3), (ShortBreak, 3), (Work, 4), (LongBreak, 4), (Work, 1), (ShortBreak, 1)]);
        assert_eq!(t.p.sessions_today, 5);
        assert_eq!(t.ends(), Some(start.mono + at + 5 * MIN));
    }
    #[test]
    fn pausa_saltar_y_reiniciar() {
        let (z, n) = (madrid(), t0());
        let mut t = Timer::default();
        assert!(!t.pause(n));
        t.start(n);
        assert!(t.pause(plus(n, 10 * MIN)));
        assert_eq!(t.p.left(n.mono + 500 * MIN), 15 * MIN);
        assert_eq!(t.tick(plus(n, 500 * MIN), &z), None);
        t.start(plus(n, 60 * MIN));
        assert_eq!(t.ends(), Some(n.mono + 75 * MIN));
        assert_eq!(t.skip(plus(n, 61 * MIN)), (Phase::Work, Phase::ShortBreak, Cause::Skipped));
        assert_eq!((t.p.sessions_today, t.ends()), (0, Some(n.mono + 66 * MIN)));
        t.pause(plus(n, 62 * MIN));
        t.skip(plus(n, 63 * MIN));
        assert_eq!((t.p.phase, t.p.round, t.p.status), (Phase::Work, 2, Status::Ready));
        assert!(t.reset() && !t.reset());
        assert_eq!(t.p.round, 1);
    }
    /// Cerrar la tapa a mitad del trabajo y volver tres horas después: una sesión, no seis inventadas.
    #[test]
    fn suspension_larga() {
        let (z, n) = (madrid(), t0());
        let mut t = Timer::default();
        t.start(n);
        let back = plus(n, 180 * MIN);
        assert_eq!(t.tick(back, &z), Some((Phase::Work, Phase::ShortBreak, Cause::FinishedAway)));
        assert_eq!((t.p.status, t.p.sessions_today, t.p.left(back.mono)), (Status::Ready, 1, 5 * MIN));
        assert_eq!(t.tick(plus(back, 60 * MIN), &z), None);
    }
    #[test]
    fn suspension_corta_no_altera_el_final() {
        let (z, n) = (madrid(), t0());
        let mut t = Timer::default();
        t.start(n);
        assert_eq!(t.tick(plus(n, 24 * MIN), &z), None);
        assert_eq!(t.p.left(n.mono + 24 * MIN), MIN);
    }
    #[test]
    fn reiniciar_islet() {
        let (z, n) = (madrid(), t0());
        let mut t = Timer::default();
        t.configure(PomodoroSettings { focus: true, ..Default::default() });
        t.start(n);
        let s = saved(t.save(plus(n, 5 * MIN)));
        // Tras reiniciar la PC el reloj monótono es otro.
        let fresh = Instant::now();
        let (t2, c) = Timer::load(s.clone(), Now { wall: n.wall + 600_000, mono: fresh }, &z);
        assert_eq!((c, t2.p.left(fresh), t2.quiet()), (None, 15 * MIN, Some(fresh + 15 * MIN)));
        let (t3, c) = Timer::load(s, Now { wall: n.wall + 3_600_000, mono: fresh }, &z);
        assert_eq!(c, Some((Phase::Work, Phase::ShortBreak, Cause::FinishedAway)));
        assert_eq!((t3.p.sessions_today, t3.quiet()), (1, None));
        let mut t = Timer::default();
        t.start(n);
        t.pause(plus(n, 5 * MIN));
        let (t4, _) = Timer::load(saved(t.save(n)), Now { wall: n.wall + 90_000_000, mono: fresh }, &z);
        assert_eq!(t4.p.status, Status::Paused { left: 20 * MIN });
    }
    #[test]
    fn sesiones_por_dia() {
        let z = madrid();
        // 23:50 en Madrid.
        let n = Now { wall: at(2026, 12, 28, 22, 50) * 1000, mono: Instant::now() };
        let mut t = Timer::default();
        t.configure(PomodoroSettings { work: 5, ..Default::default() });
        t.start(n);
        t.tick(plus(n, 5 * MIN), &z).unwrap();
        assert!(!t.roll(plus(n, 9 * MIN), &z));
        assert_eq!(t.p.sessions_today, 1);
        assert!(t.roll(plus(n, 10 * MIN), &z));
        assert_eq!(t.p.sessions_today, 0);
        t.skip(plus(n, 10 * MIN));
        t.tick(plus(n, 15 * MIN), &z).unwrap();
        assert_eq!(t.p.sessions_today, 1);
        // Terminó ayer con la PC apagada: hoy no suma.
        let mut t = Timer::default();
        t.configure(PomodoroSettings { work: 5, ..Default::default() });
        t.start(n);
        let (t, c) = Timer::load(saved(t.save(n)), Now { wall: n.wall + 36_000_000, mono: n.mono }, &z);
        assert!(c.is_some());
        assert_eq!(t.p.sessions_today, 0);
    }
    #[test]
    fn ajustes_a_mitad_de_fase() {
        let n = t0();
        let mut t = Timer::default();
        t.start(n);
        assert!(t.configure(PomodoroSettings { work: 50, every: 0, ..Default::default() }));
        assert_eq!((t.p.total, t.p.settings.every), (25 * MIN, 1));
        t.reset();
        assert_eq!(t.p.total, 50 * MIN);
        assert!(t.configure(PomodoroSettings { work: u32::MAX, ..Default::default() }));
        assert_eq!(t.p.total, 240 * MIN);
    }
    #[test]
    fn cronometro_con_vueltas() {
        let n = t0();
        let mut w = Stopwatch::default();
        assert!(!w.lap(n) && !w.pause(n) && !w.reset() && w.start(n) && !w.start(n));
        assert!(w.lap(plus(n, 3 * S)) && w.lap(plus(n, 7 * S)));
        assert!(w.pause(plus(n, 10 * S)) && !w.lap(plus(n, 11 * S)));
        assert_eq!(w.elapsed(n.mono + 90 * S), 10 * S);
        w.start(plus(n, 100 * S));
        w.lap(plus(n, 105 * S));
        assert_eq!((w.elapsed(n.mono + 106 * S), w.lap_times()), (16 * S, vec![3 * S, 4 * S, 8 * S]));
        // Reinicio de la PC con el cronómetro en marcha.
        let other = Now { wall: n.wall + 200_000, mono: Instant::now() };
        let r = Stopwatch::load(saved(w.save(plus(n, 110 * S))), other);
        assert_eq!((r.elapsed(other.mono), r.laps.len()), (110 * S, 3));
        assert_eq!(r.elapsed(other.mono + S), 111 * S);
        // El reloj retrocedió: no resta.
        let r = Stopwatch::load(w.save(plus(n, 110 * S)), Now { wall: 0, mono: other.mono });
        assert_eq!(r.elapsed(other.mono), 10 * S);
        assert!(w.reset() && w == Stopwatch::default());
    }
}
