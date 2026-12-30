//! Fase de la luna: ángulo entre la luna y el sol vistos desde la Tierra, con los términos principales de Meeus.
//! Error menor de medio grado (menos de una hora).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}
impl Phase {
    pub fn text(self) -> &'static str {
        match self {
            Phase::New => "Luna nueva",
            Phase::WaxingCrescent => "Luna creciente",
            Phase::FirstQuarter => "Cuarto creciente",
            Phase::WaxingGibbous => "Gibosa creciente",
            Phase::Full => "Luna llena",
            Phase::WaningGibbous => "Gibosa menguante",
            Phase::LastQuarter => "Cuarto menguante",
            Phase::WaningCrescent => "Luna menguante",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moon {
    pub phase: Phase,
    /// 0 nueva, 0.25 cuarto creciente, 0.5 llena, 0.75 cuarto menguante.
    pub cycle: f32,
    /// Parte iluminada, 0..1. En el hemisferio sur el dibujo va volteado.
    pub lit: f32,
}

pub fn moon(unix: i64) -> Moon {
    let angle = elongation(unix);
    // Los cuatro nombres exactos duran un día: es lo que la gente espera leer.
    let phase = match angle {
        a if !(6.1..353.9).contains(&a) => Phase::New,
        a if a < 83.9 => Phase::WaxingCrescent,
        a if a < 96.1 => Phase::FirstQuarter,
        a if a < 173.9 => Phase::WaxingGibbous,
        a if a < 186.1 => Phase::Full,
        a if a < 263.9 => Phase::WaningGibbous,
        a if a < 276.1 => Phase::LastQuarter,
        _ => Phase::WaningCrescent,
    };
    Moon { phase, cycle: (angle / 360.0) as f32, lit: ((1.0 - angle.to_radians().cos()) / 2.0) as f32 }
}
/// Grados, 0..360.
fn elongation(unix: i64) -> f64 {
    // Siglos desde el 1 de enero de 2000 a mediodía; 69 s entre la hora civil y la de las efemérides.
    let t = (unix as f64 + 69.0 - 946_728_000.0) / 86_400.0 / 36_525.0;
    let rad = |deg: f64| deg.rem_euclid(360.0).to_radians();
    let d = 297.850_192 + 445_267.111_403 * t;
    let (d_, m, l) = (rad(d), rad(357.529_109 + 35_999.050_291 * t), rad(134.963_396 + 477_198.867_505 * t));
    let f = rad(93.272_095 + 483_202.017_523 * t);
    let moon = 6.289 * l.sin() + 1.274 * (2.0 * d_ - l).sin() + 0.658 * (2.0 * d_).sin() + 0.214 * (2.0 * l).sin() - 0.185 * m.sin() - 0.114 * (2.0 * f).sin()
        + 0.059 * (2.0 * d_ - 2.0 * l).sin() + 0.057 * (2.0 * d_ - m - l).sin() + 0.053 * (2.0 * d_ + l).sin() + 0.046 * (2.0 * d_ - m).sin() - 0.041 * (m - l).sin()
        - 0.035 * d_.sin() - 0.030 * (m + l).sin();
    let sun = 1.915 * m.sin() + 0.020 * (2.0 * m).sin();
    (d + moon - sun).rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eclipses_y_fases_conocidas() {
        // Un eclipse fija la hora de la luna nueva o llena.
        for (unix, want, phase) in [
            (947_182_440, 0.0, Phase::New),            // 2000-01-06 18:14
            (1_712_600_460, 0.0, Phase::New),          // 2024-04-08 18:21, eclipse total de sol
            (1_741_935_300, 180.0, Phase::Full),       // 2025-03-14 06:55, eclipse de luna
            (1_772_537_880, 180.0, Phase::Full),       // 2026-03-03 11:38, eclipse de luna
            (1_786_556_220, 0.0, Phase::New),          // 2026-08-12 17:37, eclipse total de sol
        ] {
            let off = (elongation(unix) - want + 180.0f64).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 0.5, "{unix}: {off}");
            let m = moon(unix);
            assert_eq!(m.phase, phase);
            assert!((m.lit - if want == 0.0 { 0.0 } else { 1.0 }).abs() < 0.001);
        }
        let quarter = moon(947_182_440 + 638_000);
        assert_eq!((quarter.phase, (quarter.lit * 10.0).round()), (Phase::FirstQuarter, 5.0));
        assert_eq!(moon(947_182_440 + 4 * 86_400).phase, Phase::WaxingCrescent);
        for t in [i64::MIN / 2, -1, 0, i64::MAX / 2] {
            assert!((0.0..=1.0).contains(&moon(t).lit));
        }
    }
}
