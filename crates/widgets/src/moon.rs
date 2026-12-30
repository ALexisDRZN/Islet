//! Luna: fase con los términos periódicos principales (Meeus, cap. 48) y su dibujo, calculado píxel a píxel.
use islet_core::Pixels;

/// Días de una lunación media.
const MONTH: f64 = 29.530_588_853;

/// Separación aparente entre la Luna y el Sol, 0..360: 0 nueva, 90 cuarto creciente, 180 llena.
pub fn elongation(unix: f64) -> f64 {
    let t = (unix / 86_400.0 + 2_440_587.5 - 2_451_545.0) / 36_525.0;
    let r = |deg: f64| deg.to_radians();
    let d = 297.850_192_1 + 445_267.111_403_4 * t;
    let m = 357.529_109_2 + 35_999.050_290_9 * t;
    let k = 134.963_396_4 + 477_198.867_505_5 * t;
    (d + 6.289 * r(k).sin() - 2.100 * r(m).sin() + 1.274 * r(2.0 * d - k).sin() + 0.658 * r(2.0 * d).sin() + 0.214 * r(2.0 * k).sin() + 0.110 * r(d).sin()).rem_euclid(360.0)
}
/// Parte iluminada, 0..1.
pub fn lit(e: f64) -> f64 {
    (1.0 - e.to_radians().cos()) / 2.0
}
pub fn name(e: f64) -> &'static str {
    // Un día (12.2°) a cada lado de las cuatro fases principales.
    let near = |a: f64| ((e - a + 180.0).rem_euclid(360.0) - 180.0).abs() < 9.0;
    match e {
        _ if near(0.0) => "Luna nueva",
        _ if near(90.0) => "Cuarto creciente",
        _ if near(180.0) => "Luna llena",
        _ if near(270.0) => "Cuarto menguante",
        e if e < 90.0 => "Luna creciente",
        e if e < 180.0 => "Gibosa creciente",
        e if e < 270.0 => "Gibosa menguante",
        _ => "Luna menguante",
    }
}
/// Próximo momento en que la separación vale `target` (0, 90, 180 o 270), en segundos UTC.
pub fn next(unix: f64, target: f64) -> f64 {
    let ahead = |t: f64| (target - elongation(t)).rem_euclid(360.0);
    // Primero el cálculo medio, que falla menos de un día, y luego se afina.
    let mut t = unix + ahead(unix) / 360.0 * MONTH * 86_400.0;
    for _ in 0..8 {
        let miss = (target - elongation(t) + 180.0).rem_euclid(360.0) - 180.0;
        t += miss / 360.0 * MONTH * 86_400.0;
    }
    // Justo ahora mismo cuenta como la siguiente vuelta.
    if t <= unix { next(unix + 3.0 * 86_400.0, target) } else { t }
}

/// Mares: centro, radio y profundidad, sobre un disco de radio 1.
const SEAS: [(f32, f32, f32, f32); 11] = [
    (-0.28, -0.46, 0.30, 0.24), (0.21, -0.43, 0.19, 0.24), (0.41, -0.14, 0.24, 0.26), (0.73, -0.29, 0.11, 0.26), (-0.60, -0.12, 0.33, 0.20), (-0.50, 0.40, 0.13, 0.22),
    (-0.20, 0.34, 0.21, 0.18), (0.66, 0.09, 0.16, 0.20), (0.45, 0.26, 0.10, 0.20), (0.02, -0.80, 0.20, 0.10), (-0.05, -0.05, 0.16, 0.12),
];
/// Cráteres claros: centro y radio.
const CRATERS: [(f32, f32, f32); 5] = [(-0.12, 0.69, 0.085), (-0.34, -0.17, 0.06), (-0.62, -0.13, 0.04), (0.34, 0.60, 0.05), (0.05, 0.12, 0.035)];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Ruido suave y repetible, 0..1.
fn noise(x: f32, y: f32) -> f32 {
    let h = |i: i32, j: i32| {
        let n = (i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263)) as u32;
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        (n ^ (n >> 16)) as f32 / u32::MAX as f32
    };
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (smooth(0.0, 1.0, x - i), smooth(0.0, 1.0, y - j));
    let (i, j) = (i as i32, j as i32);
    let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
    m(m(h(i, j), h(i + 1, j), u), m(h(i, j + 1), h(i + 1, j + 1), u), v)
}
fn albedo(x: f32, y: f32) -> f32 {
    let wob = (noise(x * 5.0 + 9.0, y * 5.0) - 0.5) * 0.14;
    let mut a = 0.93 + (noise(x * 9.0, y * 9.0) - 0.5) * 0.10 + (noise(x * 26.0, y * 26.0) - 0.5) * 0.07;
    let sea = SEAS.iter().map(|s| s.3 * (1.0 - smooth(s.2 * 0.62, s.2 * 1.18, (x - s.0).hypot(y - s.1) + wob))).fold(0.0, |m: f32, v| m.max(v) + 0.25 * m.min(v));
    a -= sea;
    for c in CRATERS {
        let d = (x - c.0).hypot(y - c.1) / c.2;
        a += 0.10 * (1.0 - smooth(0.5, 2.4, d)) - 0.10 * (1.0 - smooth(0.0, 0.7, d));
    }
    a
}
/// Disco lunar de `n` píxeles de lado con fondo transparente. `south`: como se ve desde el hemisferio sur.
pub fn picture(n: u32, e: f64, south: bool) -> Pixels {
    let (s, c) = (e.to_radians() as f32).sin_cos();
    let half = n as f32 / 2.0;
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for j in 0..n {
        for i in 0..n {
            let (mut x, mut y) = ((i as f32 + 0.5 - half) / (half - 1.0), (j as f32 + 0.5 - half) / (half - 1.0));
            if south {
                (x, y) = (-x, -y);
            }
            let r = x.hypot(y);
            let edge = ((1.0 - r) * (half - 1.0) + 0.5).clamp(0.0, 1.0);
            let z = (1.0 - (r * r).min(1.0)).sqrt();
            let sun = x * s - z * c;
            let light = smooth(-0.03, 0.22, sun) * (0.80 + 0.20 * sun.max(0.0).sqrt());
            let a = albedo(x, y);
            // La cara oscura se adivina: la ilumina la Tierra.
            let (day, night) = (a * light, 0.085 + 0.05 * a);
            let v = [1.0, 0.975, 0.93].map(|k: f32| day * k);
            let q = [v[0] + night * 0.80, v[1] + night * 0.92, v[2] + night * 1.15].map(|k| (k.clamp(0.0, 1.0) * edge * 255.0) as u8);
            data.extend([q[2], q[1], q[0], (edge * 255.0) as u8]);
        }
    }
    Pixels { width: n, height: n, data }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fases_conocidas() {
        // 2024-01-25 17:54 llena; 2024-04-08 18:21 nueva (eclipse total); 2025-01-06 23:56 cuarto creciente.
        for (from, target, real) in [(1_705_600_000.0, 180.0, 1_706_205_240.0), (1_712_000_000.0, 0.0, 1_712_600_460.0), (1_735_900_000.0, 90.0, 1_736_207_760.0)] {
            let t = next(from, target);
            assert!((t - real).abs() < 2.0 * 3600.0, "{target}: {} min", (t - real) / 60.0);
            let after = next(t + 60.0, target) - t;
            assert!((29.0..30.1).contains(&(after / 86_400.0)), "{after}");
        }
        assert!(lit(180.0) > 0.999 && lit(0.0) < 0.001 && (lit(90.0) - 0.5).abs() < 1e-6);
        assert_eq!((name(2.0), name(357.0), name(45.0), name(181.0), name(300.0)), ("Luna nueva", "Luna nueva", "Luna creciente", "Luna llena", "Luna menguante"));
    }
    #[test]
    fn el_lado_iluminado() {
        let at = |p: &Pixels, x: u32| p.data[((32 * 64 + x) * 4 + 1) as usize];
        let p = picture(64, 90.0, false);
        assert!(at(&p, 52) > 120 && at(&p, 10) < 50, "creciente: derecha en el norte");
        let p = picture(64, 90.0, true);
        assert!(at(&p, 10) > 120 && at(&p, 52) < 50);
        assert_eq!(p.data[3], 0, "esquina transparente");
    }
}
