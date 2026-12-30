//! Figuras libres hechas de puntos: se deforman aquí y `Canvas` solo las rellena.
use islet_gfx::{Canvas, Color, Rect};
use std::f32::consts::TAU;

pub type Pt = (f32, f32);

/// Matriz afín: `(a, b, c, d, x, y)`.
#[derive(Clone, Copy, Debug)]
pub struct Xf([f32; 6]);
impl Xf {
    pub const ID: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    pub fn at(self, p: Pt) -> Pt {
        let m = self.0;
        (p.0 * m[0] + p.1 * m[2] + m[4], p.0 * m[1] + p.1 * m[3] + m[5])
    }
    /// Primero `self`, después `o`.
    pub fn then(self, o: Self) -> Self {
        let (m, n) = (self.0, o.0);
        Self([m[0] * n[0] + m[1] * n[2], m[0] * n[1] + m[1] * n[3], m[2] * n[0] + m[3] * n[2], m[2] * n[1] + m[3] * n[3], m[4] * n[0] + m[5] * n[2] + n[4], m[4] * n[1] + m[5] * n[3] + n[5]])
    }
    pub fn moved(self, x: f32, y: f32) -> Self {
        self.then(Self([1.0, 0.0, 0.0, 1.0, x, y]))
    }
    pub fn scaled(self, x: f32, y: f32) -> Self {
        self.then(Self([x, 0.0, 0.0, y, 0.0, 0.0]))
    }
    /// En grados, horario.
    pub fn turned(self, deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        self.then(Self([c, s, -s, c, 0.0, 0.0]))
    }
    /// Se inclina hacia la derecha `k` por cada unidad de altura.
    pub fn leaned(self, k: f32) -> Self {
        self.then(Self([1.0, 0.0, -k, 1.0, 0.0, 0.0]))
    }
    /// Lo mismo, con `o` como punto fijo.
    pub fn about(o: Pt, f: impl FnOnce(Self) -> Self) -> Self {
        f(Self::ID.moved(-o.0, -o.1)).moved(o.0, o.1)
    }
    /// Cuánto agranda, en promedio.
    pub fn zoom(self) -> f32 {
        (self.0[0] * self.0[3] - self.0[1] * self.0[2]).abs().sqrt()
    }
}

/// Contorno cerrado.
#[derive(Clone, Debug)]
pub struct Shape(pub Vec<Pt>);
impl Shape {
    pub fn ellipse(c: Pt, rx: f32, ry: f32) -> Self {
        let n = 28;
        Self((0..n).map(|i| { let (s, k) = (i as f32 / n as f32 * TAU).sin_cos(); (c.0 + rx * k, c.1 + ry * s) }).collect())
    }
    /// Curva suave que pasa por todos los puntos.
    pub fn smooth(p: &[Pt]) -> Self {
        let n = p.len();
        let mut out = Vec::with_capacity(n * 6);
        for i in 0..n {
            let [a, b, c, d] = [p[(i + n - 1) % n], p[i], p[(i + 1) % n], p[(i + 2) % n]];
            for k in 0..6 {
                let t = k as f32 / 6.0;
                let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
                out.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
            }
        }
        Self(out)
    }
    /// Polígono con las esquinas redondeadas.
    pub fn faceted(p: &[Pt], r: f32) -> Self {
        let n = p.len();
        let mut out = Vec::with_capacity(n * 5);
        for i in 0..n {
            let (a, v, b) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
            let to = |q: Pt| {
                let d = (q.0 - v.0).hypot(q.1 - v.1).max(1e-3);
                let k = (r / d).min(0.5);
                (v.0 + (q.0 - v.0) * k, v.1 + (q.1 - v.1) * k)
            };
            let (s, e) = (to(a), to(b));
            for k in 0..=4 {
                let t = k as f32 / 4.0;
                let u = 1.0 - t;
                out.push((u * u * s.0 + 2.0 * u * t * v.0 + t * t * e.0, u * u * s.1 + 2.0 * u * t * v.1 + t * t * e.1));
            }
        }
        Self(out)
    }
    /// Hoja de `a` a `b` que se comba hacia `mid`; `w` es su ancho en la parte más gruesa.
    pub fn leaf(a: Pt, mid: Pt, b: Pt, w: f32) -> Self {
        let n = 10;
        let q = |t: f32| { let u = 1.0 - t; (u * u * a.0 + 2.0 * u * t * mid.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * mid.1 + t * t * b.1) };
        let side = |k: f32| {
            move |i: i32| {
                let t = i as f32 / n as f32;
                let (p, e, s) = (q(t), q((t + 0.02).min(1.0)), q((t - 0.02).max(0.0)));
                let (dx, dy) = (e.0 - s.0, e.1 - s.1);
                let l = dx.hypot(dy).max(1e-4);
                // Más ancha cerca de la base que de la punta.
                let half = k * w / 2.0 * (t.powf(0.6) * std::f32::consts::PI).sin().max(0.0).powf(0.8);
                (p.0 - dy / l * half, p.1 + dx / l * half)
            }
        };
        Self((0..=n).map(side(1.0)).chain((1..n).rev().map(side(-1.0))).collect())
    }
    pub fn heart(c: Pt, r: f32) -> Self {
        let n = 30;
        Self((0..n).map(|i| {
            let t = i as f32 / n as f32 * TAU;
            let (x, y) = (16.0 * t.sin().powi(3), -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()));
            (c.0 + x * r / 16.0, c.1 + (y + 2.0) * r / 16.0)
        }).collect())
    }
    /// Destello de cuatro puntas.
    pub fn spark(c: Pt, r: f32) -> Self {
        let p: Vec<Pt> = (0..8).map(|i| { let (s, k) = (i as f32 / 8.0 * TAU).sin_cos(); let q = if i % 2 == 0 { r } else { r * 0.3 }; (c.0 + q * k, c.1 + q * s) }).collect();
        Self::faceted(&p, r * 0.12)
    }
    pub fn map(mut self, x: Xf) -> Self {
        self.0.iter_mut().for_each(|p| *p = x.at(*p));
        self
    }
    pub fn fill(&self, c: &Canvas, color: Color) {
        self.shade(c, color, color);
    }
    /// Degradado de arriba a abajo.
    pub fn shade(&self, c: &Canvas, top: Color, bottom: Color) {
        // `area` cierra contra una base horizontal: empezando y acabando en el punto más bajo, la base no añade nada.
        let Some(low) = (0..self.0.len()).max_by(|a, b| self.0[*a].1.total_cmp(&self.0[*b].1)) else { return };
        let ring: Vec<Pt> = self.0[low..].iter().chain(&self.0[..=low]).copied().collect();
        c.area(&ring, self.0[low].1, top, bottom);
    }
}
/// Curva abierta de tres puntos.
pub fn curve(a: Pt, mid: Pt, b: Pt) -> Vec<Pt> {
    (0..=10).map(|i| { let t = i as f32 / 10.0; let u = 1.0 - t; (u * u * a.0 + 2.0 * u * t * mid.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * mid.1 + t * t * b.1) }).collect()
}
/// Silueta de lado a lado de `r`, con la altura que dé `f(x)`, hasta el fondo.
pub fn ridge(c: &Canvas, r: Rect, step: f32, f: impl Fn(f32) -> f32, top: Color, bottom: Color) {
    let n = (r.w / step).ceil().max(2.0) as i32;
    let p: Vec<Pt> = (0..=n).map(|i| { let x = i as f32 / n as f32 * r.w; (r.x + x, f(x)) }).collect();
    c.area(&p, r.bottom() + 1.0, top, bottom);
}
/// Azar fijo: el mismo para los mismos números. 0..1.
pub fn rnd(i: u32, k: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE35);
    h = (h ^ (h >> 13)).wrapping_mul(0x27D4_EB2F);
    ((h ^ (h >> 16)) & 0xFF_FFFF) as f32 / 16_777_216.0
}
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matrices() {
        let p = Xf::about((10.0, 10.0), |x| x.scaled(2.0, 0.5).turned(90.0)).at((12.0, 14.0));
        assert!((p.0 - 8.0).abs() < 1e-4 && (p.1 - 14.0).abs() < 1e-4, "{p:?}");
        assert!((Xf::ID.scaled(2.0, 3.0).turned(33.0).zoom() - 6f32.sqrt()).abs() < 1e-4);
        assert!(Xf::ID.leaned(0.5).at((0.0, -10.0)).0 == 5.0);
    }
    #[test]
    fn azar_repartido() {
        let v: Vec<f32> = (0..1000).map(|i| rnd(i, 3)).collect();
        assert!((v.iter().sum::<f32>() / 1000.0 - 0.5).abs() < 0.03 && v.iter().all(|x| (0.0..1.0).contains(x)));
        assert_eq!(rnd(5, 1), rnd(5, 1));
    }
}
