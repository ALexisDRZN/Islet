//! Una frase sobre lo que viene: primero la lluvia, luego lo que conviene evitar y, si no hay nada, la calma.
use super::*;

/// Milímetros a partir de los que se nota: en 15 minutos y en una hora.
const WET_QUARTER: f32 = 0.1;
const WET_HOUR: f32 = 0.3;

pub fn build(s: &Sky, now: i64, h24: bool) -> String {
    let at = |t: i64| {
        let c = s.clock(t, h24);
        if c.starts_with("1:") { format!("la {c}") } else { format!("las {c}") }
    };
    let hours: Vec<&Hour> = s.hours.iter().filter(|h| h.time + 3600 > now && h.time < now + 12 * 3600).collect();
    let quarters: Vec<&Quarter> = s.quarters.iter().filter(|q| q.time + 900 > now).collect();
    let name = |t: i64| {
        let code = s.hours.iter().rev().find(|h| h.time <= t).or(s.hours.first()).map_or(0, |h| h.code);
        match code {
            71..=77 | 85 | 86 => "La nieve",
            95..=99 => "La tormenta",
            _ => "La lluvia",
        }
    };
    let wet = |q: &&&Quarter| q.rain >= WET_QUARTER;

    if quarters.first().is_some_and(|q| q.rain >= WET_QUARTER) {
        let what = name(now);
        // Una pausa de 15 minutos no es el final.
        if let Some(w) = quarters.windows(2).find(|w| w[0].rain < WET_QUARTER && w[1].rain < WET_QUARTER) {
            return if w[0].time - now <= 15 * 60 { format!("{what} para en unos minutos") } else { format!("{what} para hacia {}", at(w[0].time)) };
        }
        let end = quarters.last().map_or(now, |q| q.time);
        return match hours.iter().find(|h| h.time >= end && h.rain < WET_HOUR && h.chance.unwrap_or(0) < 50) {
            Some(h) => format!("{what} sigue hasta {} más o menos", at(h.time)),
            None => format!("{what} sigue durante las próximas horas"),
        };
    }
    if let Some(q) = quarters.iter().find(wet) {
        let what = name(q.time);
        return if q.time - now <= 15 * 60 { format!("{what} empieza en unos minutos") } else { format!("{what} empieza hacia {}", at(q.time)) };
    }
    let covered = quarters.last().map_or(now, |q| q.time);
    let later: Vec<_> = hours.iter().filter(|h| h.time >= covered).collect();
    if let Some(h) = later.iter().find(|h| h.rain >= WET_HOUR && h.chance.is_none_or(|c| c >= 40)) {
        return format!("{} empieza hacia {}", name(h.time), at(h.time));
    }
    if let Some(h) = later.iter().find(|h| h.chance.is_some_and(|c| c >= 50)) {
        return format!("Puede llover desde {}", at(h.time));
    }

    if let Some(a) = s.air.filter(|a| a.aqi > 80) {
        return format!("{}: mejor evitar ejercicio al aire libre", a.text());
    }
    if let Some(h) = hours.iter().find(|h| h.gusts.is_some_and(|g| g >= 60.0)) {
        return if h.time <= now { "Hay rachas de viento fuertes".into() } else { format!("Rachas de viento fuertes desde {}", at(h.time)) };
    }
    let strong = |h: &&&Hour| h.uv.is_some_and(|u| u >= 6.0);
    if let Some(first) = hours.iter().find(strong) {
        if first.time > now {
            return format!("Sol fuerte desde {}: usa protector", at(first.time));
        }
        return match hours.iter().find(|h| h.time > now && !strong(h)) {
            Some(h) => format!("Sol fuerte hasta {}: usa protector", at(h.time)),
            None => "Sol fuerte: usa protector".into(),
        };
    }
    if s.visibility_km.is_some_and(|v| v < 1.0) {
        return "Hay niebla: se ve a menos de 1 km".into();
    }
    if hours.is_empty() {
        return "Sin pronóstico por ahora".into();
    }
    match (now + s.utc_offset as i64).rem_euclid(86_400) / 3600 {
        5..=11 => "Sin lluvia durante el día",
        12..=17 => "Sin lluvia hasta la noche",
        _ => "Noche sin lluvia",
    }
    .into()
}

pub fn clock(local: i64, h24: bool) -> String {
    let s = local.rem_euclid(86_400);
    let (h, m) = (s / 3600, s / 60 % 60);
    if h24 {
        return format!("{h}:{m:02}");
    }
    format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "a. m." } else { "p. m." })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::parse::tests::{sample, NOW};

    /// 13:00 en la ciudad; `rain` por cuartos desde ahora y (lluvia, probabilidad, código) por horas.
    fn sky(rain: &[f32], hours: &[(f32, u8, u8)]) -> Sky {
        Sky {
            uv: None,
            quarters: (0..24).map(|i| Quarter { time: NOW + i * 900, rain: rain.get(i as usize).copied().unwrap_or(0.0) }).collect(),
            hours: (0..12).map(|i| { let (rain, c, code) = hours.get(i as usize).copied().unwrap_or((0.0, 0, 1)); Hour { time: NOW + i * 3600, rain, chance: Some(c), code, uv: Some(1.0), gusts: Some(10.0) } }).collect(),
            ..sample()
        }
    }
    #[test]
    fn lluvia() {
        let say = |r: &[f32], h: &[(f32, u8, u8)]| sky(r, h).advice(NOW + 60, true);
        assert_eq!(say(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.5], &[]), "La lluvia empieza hacia las 14:15");
        assert_eq!(say(&[0.0, 0.5], &[]), "La lluvia empieza en unos minutos");
        assert_eq!(say(&[0.0, 0.0, 0.0, 0.5], &[(0.5, 90, 73)]), "La nieve empieza hacia las 13:45");
        assert_eq!(say(&[1.0, 1.0, 0.0, 1.0, 0.0, 0.0], &[]), "La lluvia para hacia las 14:00");
        assert_eq!(say(&[1.0, 0.0, 0.0], &[(1.0, 90, 95)]), "La tormenta para en unos minutos");
        assert_eq!(say(&[1.0; 24], &[(1.0, 90, 61); 8]), "La lluvia sigue hasta las 21:00 más o menos");
        assert_eq!(say(&[1.0; 24], &[(1.0, 90, 61); 12]), "La lluvia sigue durante las próximas horas");
        let mut h = [(0.0, 0, 1); 12];
        h[8] = (0.0, 60, 3);
        assert_eq!(say(&[], &h), "Puede llover desde las 21:00");
        h[7] = (1.2, 80, 80);
        assert_eq!(say(&[], &h), "La lluvia empieza hacia las 20:00");
        assert_eq!(sky(&[], &h).advice(NOW + 60, false), "La lluvia empieza hacia las 8:00 p. m.");
    }
    #[test]
    fn lo_demas() {
        assert_eq!(sky(&[], &[]).advice(NOW, true), "Sin lluvia hasta la noche");
        assert_eq!(sky(&[], &[]).advice(NOW + 7 * 3600, true), "Noche sin lluvia");
        let mut s = sky(&[], &[]);
        s.hours[0].uv = Some(8.0);
        s.hours[1].uv = Some(6.5);
        assert_eq!(s.advice(NOW, true), "Sol fuerte hasta las 15:00: usa protector");
        s.hours[4].gusts = Some(75.0);
        assert_eq!(s.advice(NOW, true), "Rachas de viento fuertes desde las 17:00");
        s.air = Some(Air { aqi: 95, pm2_5: None, pm10: None });
        assert_eq!(s.advice(NOW, true), "Aire muy malo: mejor evitar ejercicio al aire libre");
        assert_eq!(s.advice(NOW + 30 * 86_400, true), "Aire muy malo: mejor evitar ejercicio al aire libre");
        let fog = Sky { visibility_km: Some(0.4), ..sky(&[], &[]) };
        assert_eq!(fog.advice(NOW, true), "Hay niebla: se ve a menos de 1 km");
        let one = sky(&[0.0, 0.0, 0.0, 0.5], &[]);
        assert_eq!(Sky { utc_offset: -43_200 + 3600 - 3600, ..one }.advice(NOW, true), "La lluvia empieza hacia las 0:45");
        assert_eq!((clock(3660, true), clock(3660, false), clock(-60, false)), ("1:01".into(), "1:01 a. m.".into(), "11:59 p. m.".into()));
    }
}
