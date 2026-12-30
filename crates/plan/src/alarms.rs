//! Alarmas por hora de pared. Cada una recuerda desde cuándo vigila (`after`): lo que cayó entre ese instante y ahora
//! suena o se da por perdido, y así da igual si la PC estaba suspendida, apagada o si cambió el horario.
use crate::time::{weekday, Now, Zone, DAY};
use serde::{Deserialize, Serialize};

/// Una alarma que llega tarde por hasta 10 min aún sirve; después solo se avisa.
pub const GRACE: i64 = 600;
const MAX_ALARMS: usize = 100;
const MAX_LABEL: usize = 200;

/// Lo que el usuario elige.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmSpec {
    pub hour: u8,
    pub minute: u8,
    /// Bit 0 = lunes … bit 6 = domingo. Cero: suena una vez y se apaga.
    pub days: u8,
    pub enabled: bool,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub id: u64,
    pub spec: AlarmSpec,
    /// Pospuesta hasta (segundos desde 1970).
    pub snoozed: Option<u64>,
    /// Próxima vez que sonará, pospuesta o no.
    pub next: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    id: u64,
    #[serde(flatten)]
    spec: AlarmSpec,
    after: i64,
    #[serde(default)]
    snoozed: Option<i64>,
}
#[derive(Debug, PartialEq)]
pub enum Ring {
    Now(Alarm),
    /// Con la hora a la que debió sonar.
    Missed(Alarm, u64),
}

fn normal(mut s: AlarmSpec) -> AlarmSpec {
    (s.hour, s.minute, s.days) = (s.hour.min(23), s.minute.min(59), s.days & 0x7F);
    s.label = s.label.trim().chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect();
    s
}
impl Saved {
    /// Instantes en que toca, uno por día local, desde el día de `from` y hacia `step`.
    fn times<'a>(&'a self, from: i64, step: i64, zone: &'a Zone) -> impl Iterator<Item = i64> + 'a {
        let day = zone.day(from);
        let time = self.spec.hour as i64 * 3600 + self.spec.minute as i64 * 60;
        (-1..=9).map(move |i| day + i * step).filter(|d| self.spec.days == 0 || self.spec.days >> weekday(*d) & 1 == 1).map(move |d| zone.to_utc(d * DAY + time))
    }
    fn regular(&self, zone: &Zone) -> Option<i64> {
        self.spec.enabled.then(|| self.times(self.after, 1, zone).find(|t| *t > self.after)).flatten()
    }
    fn next(&self, zone: &Zone) -> Option<i64> {
        self.regular(zone).into_iter().chain(self.snoozed).min()
    }
    fn view(&self, zone: &Zone) -> Alarm {
        let t = |v: i64| v.max(0) as u64;
        Alarm { id: self.id, spec: self.spec.clone(), snoozed: self.snoozed.map(t), next: self.next(zone).map(t) }
    }
}

#[derive(Default)]
pub struct Alarms(pub Vec<Saved>);
impl Alarms {
    pub fn merge(&mut self, saved: Vec<Saved>, now: Now) {
        for mut s in saved {
            if self.0.len() < MAX_ALARMS && !self.0.iter().any(|a| a.id == s.id) {
                s.spec = normal(s.spec);
                // Un `after` absurdo haría que nunca sonara.
                s.after = s.after.clamp(0, now.secs());
                self.0.push(s);
            }
        }
    }
    /// Por hora del día.
    pub fn view(&self, zone: &Zone) -> Vec<Alarm> {
        let mut v: Vec<Alarm> = self.0.iter().map(|a| a.view(zone)).collect();
        v.sort_by_key(|a| (a.spec.hour, a.spec.minute, a.id));
        v
    }
    fn find(&mut self, id: u64) -> Option<&mut Saved> {
        self.0.iter_mut().find(|a| a.id == id)
    }
    /// `false`: ya no caben más.
    pub fn add(&mut self, id: u64, spec: AlarmSpec, now: Now) -> bool {
        let fits = self.0.len() < MAX_ALARMS;
        if fits {
            self.0.push(Saved { id, spec: normal(spec), after: now.secs(), snoozed: None });
        }
        fits
    }
    pub fn change(&mut self, id: u64, spec: AlarmSpec, now: Now) -> bool {
        let spec = normal(spec);
        let Some(a) = self.find(id).filter(|a| a.spec != spec) else { return false };
        // Cambiar solo la etiqueta no vuelve a armarla ni cancela lo pospuesto.
        if (a.spec.hour, a.spec.minute, a.spec.days, a.spec.enabled) != (spec.hour, spec.minute, spec.days, spec.enabled) {
            (a.after, a.snoozed) = (now.secs(), None);
        }
        a.spec = spec;
        true
    }
    pub fn enable(&mut self, id: u64, on: bool, now: Now) -> bool {
        let Some(mut spec) = self.find(id).map(|a| a.spec.clone()) else { return false };
        spec.enabled = on;
        // Apagar una de una sola vez que ya sonó también quita lo pospuesto.
        self.change(id, spec, now) || (!on && self.dismiss(id))
    }
    pub fn delete(&mut self, id: u64) -> bool {
        let n = self.0.len();
        self.0.retain(|a| a.id != id);
        n != self.0.len()
    }
    pub fn snooze(&mut self, id: u64, minutes: u32, now: Now) -> bool {
        let Some(a) = self.find(id) else { return false };
        a.snoozed = Some(now.secs() + minutes.clamp(1, 24 * 60) as i64 * 60);
        true
    }
    pub fn dismiss(&mut self, id: u64) -> bool {
        self.find(id).is_some_and(|a| a.snoozed.take().is_some())
    }
    pub fn next(&self, zone: &Zone) -> Option<i64> {
        self.0.iter().filter_map(|a| a.next(zone)).min()
    }
    pub fn tick(&mut self, now: Now, zone: &Zone) -> Vec<Ring> {
        let now = now.secs();
        let mut out = Vec::new();
        for a in &mut self.0 {
            // Una alarma de un solo uso vale la primera vez; de una repetida solo importa la última que ya pasó.
            let regular = match a.spec.days {
                _ if !a.spec.enabled => None,
                0 => a.regular(zone).filter(|t| *t <= now),
                _ => {
                    let after = a.after;
                    a.times(now, -1, zone).find(|t| *t <= now && *t > after)
                }
            };
            let snoozed = a.snoozed.filter(|t| *t <= now);
            let Some(due) = regular.max(snoozed) else { continue };
            if regular.is_some() {
                a.after = now;
                a.spec.enabled = a.spec.days != 0;
            }
            // Si suena por su hora normal, lo pospuesto sobra.
            a.snoozed = None;
            let view = a.view(zone);
            out.push(if now.saturating_sub(due) <= GRACE { Ring::Now(view) } else { Ring::Missed(view, due.max(0) as u64) });
        }
        out
    }
    /// El usuario o Windows cambió la hora del reloj en `by` segundos.
    pub fn clock_changed(&mut self, by: i64, now: Now) -> bool {
        let mut any = false;
        for a in &mut self.0 {
            // Un salto grande hacia delante no "pierde" alarmas; hacia atrás, vuelven a tocar las que quedan por venir.
            // Un ajuste pequeño no debe saltarse una ni repetirla.
            if by > GRACE || a.after > now.secs() + 60 {
                a.after = now.secs();
                any = true;
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::tests::{at, madrid};
    use std::time::Instant;
    fn now(t: i64) -> Now {
        Now { wall: t * 1000, mono: Instant::now() }
    }
    fn spec(hour: u8, minute: u8, days: u8) -> AlarmSpec {
        AlarmSpec { hour, minute, days, enabled: true, label: String::new() }
    }
    fn one(s: AlarmSpec, from: i64) -> Alarms {
        let mut a = Alarms::default();
        assert!(a.add(1, s, now(from)));
        a
    }
    /// Avanza minuto a minuto y devuelve cuándo sonó.
    fn rings(a: &mut Alarms, z: &Zone, from: i64, to: i64) -> Vec<i64> {
        (from..to).step_by(60).filter(|t| a.tick(now(*t), z).iter().any(|r| matches!(r, Ring::Now(_)))).collect()
    }

    #[test]
    fn una_vez_y_se_apaga() {
        let z = madrid();
        // Lunes 28 de diciembre de 2026, 10:00 en Madrid.
        let t = at(2026, 12, 28, 9, 0);
        let mut a = one(spec(7, 30, 0), t);
        assert_eq!(a.next(&z), Some(at(2026, 12, 29, 6, 30)));
        assert_eq!(rings(&mut a, &z, t, t + 5 * DAY), [at(2026, 12, 29, 6, 30)]);
        assert!(!a.0[0].spec.enabled && a.next(&z).is_none());
        assert!(a.enable(1, true, now(t + 5 * DAY)));
        assert_eq!(a.next(&z), Some(at(2027, 1, 3, 6, 30)));
    }
    #[test]
    fn dias_de_la_semana() {
        let z = madrid();
        let t = at(2026, 12, 28, 9, 0);
        // Lunes, miércoles y domingo.
        let mut a = one(spec(8, 0, 0b100_0101), t);
        assert_eq!(rings(&mut a, &z, t, t + 8 * DAY), [at(2026, 12, 30, 7, 0), at(2027, 1, 3, 7, 0), at(2027, 1, 4, 7, 0)]);
    }
    #[test]
    fn cambio_de_horario() {
        let z = madrid();
        // Diaria a las 7:00: la misma hora de pared antes y después del 29 de marzo y del 25 de octubre.
        let t = at(2026, 3, 27, 12, 0);
        assert_eq!(rings(&mut one(spec(7, 0, 127), t), &z, t, t + 3 * DAY), [at(2026, 3, 28, 6, 0), at(2026, 3, 29, 5, 0), at(2026, 3, 30, 5, 0)]);
        // 2:30 no existe el 29 de marzo: suena a las 3:30, y solo una vez el 25 de octubre.
        assert_eq!(rings(&mut one(spec(2, 30, 127), t), &z, t, t + 3 * DAY), [at(2026, 3, 28, 1, 30), at(2026, 3, 29, 1, 30), at(2026, 3, 30, 0, 30)]);
        let t = at(2026, 10, 24, 12, 0);
        assert_eq!(rings(&mut one(spec(2, 30, 127), t), &z, t, t + 2 * DAY), [at(2026, 10, 25, 0, 30), at(2026, 10, 26, 1, 30)]);
    }
    #[test]
    fn al_despertar_suena_o_se_da_por_perdida() {
        let z = madrid();
        let t = at(2026, 12, 28, 20, 0);
        let due = at(2026, 12, 29, 6, 0);
        for (late, rings) in [(0, true), (GRACE, true), (GRACE + 1, false), (5 * 3600, false)] {
            for days in [0, 127] {
                let mut a = one(spec(7, 0, days), t);
                let r = a.tick(now(due + late), &z);
                match &r[..] {
                    [Ring::Now(_)] => assert!(rings, "{late}"),
                    [Ring::Missed(_, at)] => assert!(!rings && *at == due as u64, "{late}"),
                    r => panic!("{r:?}"),
                }
                assert!(a.tick(now(due + late + 1), &z).is_empty());
                assert_eq!(a.0[0].spec.enabled, days != 0);
            }
        }
    }
    /// Dos semanas de vacaciones: un solo aviso, con la última que tocaba; la de una vez, con su fecha.
    #[test]
    fn muchas_perdidas_un_aviso() {
        let z = madrid();
        let t = at(2026, 12, 1, 20, 0);
        let back = at(2026, 12, 15, 12, 0);
        assert!(matches!(one(spec(7, 0, 127), t).tick(now(back), &z)[..], [Ring::Missed(_, at_)] if at_ as i64 == at(2026, 12, 15, 6, 0)));
        assert!(matches!(one(spec(7, 0, 0), t).tick(now(back), &z)[..], [Ring::Missed(_, at_)] if at_ as i64 == at(2026, 12, 2, 6, 0)));
    }
    #[test]
    fn posponer_y_descartar() {
        let z = madrid();
        let t = at(2026, 12, 28, 20, 0);
        let due = at(2026, 12, 29, 6, 0);
        let mut a = one(spec(7, 0, 0), t);
        a.tick(now(due), &z);
        assert!(a.snooze(1, 9, now(due + 20)) && !a.snooze(2, 9, now(due)));
        assert_eq!(a.next(&z), Some(due + 560));
        assert!(a.tick(now(due + 559), &z).is_empty());
        assert!(matches!(a.tick(now(due + 560), &z)[..], [Ring::Now(_)]));
        assert!(a.snooze(1, 0, now(due + 600)) && a.dismiss(1) && !a.dismiss(1));
        a.snooze(1, 5, now(due + 600));
        assert!(a.enable(1, false, now(due + 601)) && a.next(&z).is_none());
        // Pospuesta que alcanza a la siguiente: suena una vez.
        let mut a = one(spec(7, 0, 127), t);
        a.snooze(1, 1440, now(due - DAY));
        assert_eq!(a.tick(now(due), &z).len(), 1);
        assert!(a.tick(now(due + 1), &z).is_empty());
        // Pospuesta y perdida.
        a.snooze(1, 10, now(due + 60));
        assert!(matches!(a.tick(now(due + 7200), &z)[..], [Ring::Missed(..)]));
    }
    #[test]
    fn el_reloj_cambia() {
        let z = madrid();
        let t = at(2026, 12, 28, 5, 50);
        let due = at(2026, 12, 28, 6, 0);
        // Una hora hacia delante: ni suena ni se da por perdida; sigue para mañana.
        let mut a = one(spec(7, 0, 0), t);
        assert!(a.clock_changed(3600, now(t + 3600)));
        assert!(a.tick(now(t + 3600), &z).is_empty());
        assert_eq!(a.next(&z), Some(due + DAY));
        // Ajuste de segundos que cruza la hora: suena.
        let mut a = one(spec(7, 0, 0), t);
        assert!(!a.clock_changed(8, now(due + 5)));
        assert_eq!(a.tick(now(due + 5), &z).len(), 1);
        // Retrocede un poco justo después de sonar: no se repite.
        let mut a = one(spec(7, 0, 127), t);
        a.tick(now(due), &z);
        assert!(!a.clock_changed(-4, now(due - 4)));
        assert!(a.tick(now(due), &z).is_empty());
        // Retrocede dos horas: la de hoy vuelve a estar pendiente.
        assert!(a.clock_changed(-7200, now(due - 7000)));
        assert_eq!(a.next(&z), Some(due));
    }
    #[test]
    fn cambio_de_zona() {
        let t = at(2026, 12, 28, 9, 0);
        let a = one(spec(7, 0, 127), t);
        assert_eq!(a.next(&madrid()), Some(at(2026, 12, 29, 6, 0)));
        assert_eq!(a.next(&Zone::fixed(-6 * 3600)), Some(at(2026, 12, 28, 13, 0)));
    }
    #[test]
    fn valores_absurdos_y_tope() {
        let z = madrid();
        let t = at(2026, 12, 28, 9, 0);
        let mut a = Alarms::default();
        let s = AlarmSpec { hour: 99, minute: 99, days: 0xFF, enabled: true, label: format!(" a\n{}", "b".repeat(999)) };
        let raw = |id, after| Saved { id, spec: s.clone(), after, snoozed: Some(i64::MIN) };
        a.merge(vec![raw(1, i64::MAX), raw(1, 0), raw(2, i64::MIN)], now(t));
        assert_eq!(a.0.len(), 2);
        assert_eq!((a.0[0].spec.hour, a.0[0].spec.minute, a.0[0].spec.days, a.0[0].spec.label.chars().count()), (23, 59, 127, 200));
        a.tick(now(t), &z);
        assert_eq!(a.next(&z), Some(at(2026, 12, 28, 22, 59)));
        for i in 10..200 {
            assert_eq!(a.add(i, spec(1, 1, 0), now(t)), i < 108);
        }
    }
    #[test]
    fn editar() {
        let z = madrid();
        let t = at(2026, 12, 28, 9, 0);
        let mut a = one(spec(7, 0, 127), t);
        a.snooze(1, 5, now(t));
        assert!(a.change(1, AlarmSpec { label: "gym".into(), ..spec(7, 0, 127) }, now(t)));
        assert_eq!(a.view(&z)[0].snoozed, Some(t as u64 + 300));
        assert!(a.change(1, spec(6, 0, 127), now(t)) && !a.change(1, spec(6, 0, 127), now(t)));
        assert_eq!((a.view(&z)[0].snoozed, a.next(&z)), (None, Some(at(2026, 12, 29, 5, 0))));
        assert!(a.delete(1) && !a.delete(1));
    }
}
