//! Trazados puros: silueta de la isla y lector de los datos de iconos. Sin Windows, para poder probarlos.
use crate::geom::Rect;

pub(crate) type Pt = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Seg {
    Move(Pt),
    Line(Pt),
    Cubic(Pt, Pt, Pt),
    Close,
}

/// Silueta principal. Píxeles lógicos.
///
/// `r_top`/`r_bottom`: radios. `ears` > 0: el borde superior de `rect` es el de la pantalla y la forma se
/// ensancha hacia él con curvas cóncavas que sobresalen `ears` px a cada lado (en ese modo `r_top` se ignora).
/// Los radios se reducen solos si no caben.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Island {
    pub rect: Rect,
    pub r_top: f32,
    pub r_bottom: f32,
    pub ears: f32,
}

/// Cuánto más allá del radio empieza la curva cuando hay sitio: es lo que quita el "golpe" del arco simple.
const SMOOTH: f32 = 0.5;

/// Esquina en `v`, llegando en dirección `i` y saliendo en dirección `o`. Dos cúbicas unidas en la diagonal.
/// Con suavizado 1 la curvatura va de 0 a 1/r y vuelve a 0; con 0 es un cuarto de círculo.
/// Cada lado lleva su propio suavizado: así una cápsula es redonda en los costados y continua arriba.
fn corner(out: &mut Vec<Seg>, v: Pt, i: Pt, o: Pt, r: f32, (si, so): (f32, f32)) {
    if r <= 0.01 {
        out.push(Seg::Line(v));
        return;
    }
    let at = |a: f32, b: f32| (v.0 + r * (o.0 * b - i.0 * a), v.1 + r * (o.1 * b - i.1 * a));
    let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let half = |s: f32| (1.0 + SMOOTH * s, m(0.7348, 0.9498, s), m(0.4804, 0.5858, s), m(0.1054, 0.0, s));
    let d = 0.29289;
    let (p, a1, a2, b2) = half(si);
    out.push(Seg::Line(at(p, 0.0)));
    out.push(Seg::Cubic(at(a1, 0.0), at(a2, b2), at(d, d)));
    let (p, a1, a2, b2) = half(so);
    out.push(Seg::Cubic(at(b2, a2), at(0.0, a1), at(0.0, p)));
}

impl Island {
    pub fn new(rect: Rect, r_top: f32, r_bottom: f32, ears: f32) -> Self {
        Self { rect, r_top, r_bottom, ears }
    }
    /// Todo lo que ocupa, orejas incluidas.
    pub fn bounds(&self) -> Rect {
        let e = self.fit().2;
        Rect::new(self.rect.x - e, self.rect.y, self.rect.w + 2.0 * e, self.rect.h)
    }
    /// Radios que de verdad caben: (superior, inferior, orejas).
    fn fit(&self) -> (f32, f32, f32) {
        let (w, h) = (self.rect.w.max(0.0), self.rect.h.max(0.0));
        let ears = if self.ears > 0.01 { self.ears.min(h / 2.0) } else { 0.0 };
        let mut rt = if ears > 0.0 { 0.0 } else { self.r_top.clamp(0.0, w / 2.0) };
        let mut rb = self.r_bottom.clamp(0.0, w / 2.0);
        let free = h - ears;
        if rt + rb > free {
            let k = free / (rt + rb);
            rt *= k;
            rb *= k;
        }
        (rt, rb, ears)
    }
    /// `open`: sin el borde superior, para trazar el contorno cuando está pegada a la pantalla.
    pub(crate) fn path(&self, open: bool) -> Vec<Seg> {
        let (rt, rb, ears) = self.fit();
        let r = self.rect;
        let (l, t, rg, b) = (r.x, r.y, r.right(), r.bottom());
        let part = |free: f32, radios: f32| if radios > 0.01 { (free / radios / SMOOTH).clamp(0.0, 1.0) } else { 0.0 };
        let sv = part(r.h - rt - rb - ears, rt + rb);
        let (st, sb) = (part(r.w - 2.0 * rt, 2.0 * rt), part(r.w - 2.0 * rb, 2.0 * rb));
        const R: Pt = (1.0, 0.0);
        const L: Pt = (-1.0, 0.0);
        const D: Pt = (0.0, 1.0);
        const U: Pt = (0.0, -1.0);
        let mut p = Vec::with_capacity(18);
        if ears > 0.0 {
            // La curva completa mide `ears`: radio menor, con suavizado entero.
            let re = ears / (1.0 + SMOOTH);
            corner(&mut p, (rg, t), L, D, re, (1.0, 1.0));
            corner(&mut p, (rg, b), D, L, rb, (sv, sb));
            corner(&mut p, (l, b), L, U, rb, (sb, sv));
            corner(&mut p, (l, t), U, L, re, (1.0, 1.0));
        } else {
            corner(&mut p, (l, t), U, R, rt, (sv, st));
            corner(&mut p, (rg, t), R, D, rt, (st, sv));
            corner(&mut p, (rg, b), D, L, rb, (sv, sb));
            corner(&mut p, (l, b), L, U, rb, (sb, sv));
        }
        if let Some(Seg::Line(q)) = p.first().copied() {
            p[0] = Seg::Move(q);
        }
        if !(open && ears > 0.0) {
            p.push(Seg::Close);
        }
        p
    }
    /// La misma silueta metida `d` hacia dentro (las orejas siguen tocando el borde de la pantalla).
    pub fn inset(&self, d: f32) -> Self {
        let r = self.rect;
        if self.ears > 0.01 {
            let rect = Rect::new(r.x + d, r.y, (r.w - 2.0 * d).max(0.0), (r.h - d).max(0.0));
            Self { rect, r_top: 0.0, r_bottom: (self.r_bottom - d).max(0.0), ears: self.ears + d }
        } else {
            Self { rect: r.inset(d), r_top: (self.r_top - d).max(0.0), r_bottom: (self.r_bottom - d).max(0.0), ears: 0.0 }
        }
    }
    /// Contorno como polígono cerrado (para `CreatePolygonRgn` o pruebas de clic).
    pub fn polygon(&self) -> Vec<Pt> {
        flatten(&self.path(false), 12).into_iter().next().unwrap_or_default()
    }
    /// ¿El punto cae dentro de la silueta de verdad (no de su rectángulo)?
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.bounds().contains(x, y) && inside(&self.polygon(), x, y)
    }
}

fn inside(poly: &[Pt], x: f32, y: f32) -> bool {
    let mut c = false;
    let Some(mut a) = poly.last().copied() else { return false };
    for &b in poly {
        if (b.1 > y) != (a.1 > y) && x < (a.0 - b.0) * (y - b.1) / (a.1 - b.1) + b.0 {
            c = !c;
        }
        a = b;
    }
    c
}

/// Un polígono por figura; `n` tramos por curva.
pub(crate) fn flatten(p: &[Seg], n: u32) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    for s in p {
        match *s {
            Seg::Move(q) => out.push(vec![q]),
            Seg::Line(q) => {
                if let Some(f) = out.last_mut() {
                    f.push(q)
                }
            }
            Seg::Cubic(b, c, d) => {
                let Some(f) = out.last_mut() else { continue };
                let Some(&a) = f.last() else { continue };
                for k in 1..=n {
                    let t = k as f32 / n as f32;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    f.push((w[0] * a.0 + w[1] * b.0 + w[2] * c.0 + w[3] * d.0, w[0] * a.1 + w[1] * b.1 + w[2] * c.1 + w[3] * d.1));
                }
            }
            Seg::Close => {}
        }
    }
    out
}

/// Lee datos de trazado: `M L H V C A Z` (y minúsculas relativas) más `O cx cy r` = círculo.
/// Devuelve None si algo no cuadra; los iconos se comprueban en las pruebas.
pub(crate) fn parse(src: &str) -> Option<Vec<Seg>> {
    let mut t = Tokens { s: src.as_bytes(), i: 0 };
    let mut out = Vec::new();
    let (mut p, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let mut cmd = b' ';
    while let Some(c) = t.peek() {
        if c.is_ascii_alphabetic() {
            cmd = c;
            t.i += 1;
        } else if matches!(cmd, b' ' | b'Z' | b'z') {
            return None;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { p } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                p = (ox + t.num()?, oy + t.num()?);
                start = p;
                out.push(Seg::Move(p));
                // Pares extra después de M son líneas, como en SVG.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                p = (ox + t.num()?, oy + t.num()?);
                out.push(Seg::Line(p));
            }
            b'H' => {
                p.0 = ox + t.num()?;
                out.push(Seg::Line(p));
            }
            b'V' => {
                p.1 = oy + t.num()?;
                out.push(Seg::Line(p));
            }
            b'C' => {
                let a = (ox + t.num()?, oy + t.num()?);
                let b = (ox + t.num()?, oy + t.num()?);
                p = (ox + t.num()?, oy + t.num()?);
                out.push(Seg::Cubic(a, b, p));
            }
            b'A' => {
                // Solo arcos circulares: los iconos no usan otros. rx ry giro grande sentido x y
                let r = t.num()?;
                let (_ry, _rot) = (t.num()?, t.num()?);
                let (large, sweep) = (t.num()? != 0.0, t.num()? != 0.0);
                let to = (ox + t.num()?, oy + t.num()?);
                arc(&mut out, p, to, r, large, sweep);
                p = to;
            }
            b'O' => {
                let (cx, cy, r) = (t.num()?, t.num()?, t.num()?);
                out.push(Seg::Move((cx + r, cy)));
                arc_center(&mut out, (cx, cy), r, 0.0, std::f32::consts::TAU);
                out.push(Seg::Close);
            }
            b'Z' => {
                out.push(Seg::Close);
                p = start;
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}
impl Tokens<'_> {
    fn peek(&mut self) -> Option<u8> {
        while matches!(self.s.get(self.i), Some(b' ' | b',' | b'\n' | b'\t')) {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }
    fn num(&mut self) -> Option<f32> {
        self.peek()?;
        let from = self.i;
        let mut dot = false;
        while let Some(&c) = self.s.get(self.i) {
            match c {
                b'-' if self.i == from => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok()
    }
}

fn arc(out: &mut Vec<Seg>, a: Pt, b: Pt, r: f32, large: bool, sweep: bool) {
    let (dx, dy) = ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0);
    let half = dx.hypot(dy);
    if half < 1e-4 || r < 1e-4 {
        out.push(Seg::Line(b));
        return;
    }
    let r = r.max(half);
    let k = (r * r - half * half).max(0.0).sqrt() / half * if large == sweep { 1.0 } else { -1.0 };
    let c = (a.0 + dx + k * dy, a.1 + dy - k * dx);
    let a0 = (a.1 - c.1).atan2(a.0 - c.0);
    let mut d = (b.1 - c.1).atan2(b.0 - c.0) - a0;
    let tau = std::f32::consts::TAU;
    if sweep && d < 0.0 {
        d += tau;
    }
    if !sweep && d > 0.0 {
        d -= tau;
    }
    arc_center(out, c, r, a0, d);
}

/// Arco como cúbicas de 90° como mucho, a partir del punto actual. Ángulos en radianes, horario en pantalla.
pub(crate) fn arc_center(out: &mut Vec<Seg>, c: Pt, r: f32, from: f32, sweep: f32) {
    let n = (sweep.abs() / std::f32::consts::FRAC_PI_2 - 1e-3).ceil().max(1.0);
    let d = sweep / n;
    let k = 4.0 / 3.0 * (d / 4.0).tan() * r;
    let mut a = from;
    for _ in 0..n as u32 {
        let e = a + d;
        let ((s0, c0), (s1, c1)) = (a.sin_cos(), e.sin_cos());
        let (p0, p1) = ((c.0 + r * c0, c.1 + r * s0), (c.0 + r * c1, c.1 + r * s1));
        out.push(Seg::Cubic((p0.0 - k * s0, p0.1 + k * c0), (p1.0 + k * s1, p1.1 - k * c1), p1));
        a = e;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isla(w: f32, h: f32, rt: f32, rb: f32, e: f32) -> Island {
        Island::new(Rect::new(20.0, 0.0, w, h), rt, rb, e)
    }
    fn area(p: &[Pt]) -> f32 {
        (0..p.len()).map(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); a.0 * b.1 - b.0 * a.1 }).sum::<f32>().abs() / 2.0
    }
    /// Curvatura con signo de una cúbica en `t`.
    fn curvatura(a: Pt, b: Pt, c: Pt, d: Pt, t: f32) -> f32 {
        let u = 1.0 - t;
        let v = |f: fn(Pt) -> f32| {
            let (a, b, c, d) = (f(a), f(b), f(c), f(d));
            (3.0 * u * u * (b - a) + 6.0 * u * t * (c - b) + 3.0 * t * t * (d - c), 6.0 * u * (c - 2.0 * b + a) + 6.0 * t * (d - 2.0 * c + b))
        };
        let ((x1, x2), (y1, y2)) = (v(|p| p.0), v(|p| p.1));
        (x1 * y2 - y1 * x2) / (x1 * x1 + y1 * y1).powf(1.5)
    }

    #[test]
    fn curvatura_continua() {
        let r = 30.0;
        let mut p = (0.0, 0.0);
        let mut ks = Vec::new();
        for s in isla(560.0, 300.0, r, r, 0.0).path(false).into_iter().take(3) {
            match s {
                Seg::Move(q) | Seg::Line(q) => p = q,
                Seg::Cubic(b, c, d) => {
                    ks.extend((0..=100).map(|i| curvatura(p, b, c, d, i as f32 / 100.0) * r));
                    p = d;
                }
                Seg::Close => {}
            }
        }
        assert_eq!(ks.len(), 202);
        assert!(ks[0].abs() < 0.01 && ks[201].abs() < 0.01, "sale de la recta sin salto");
        assert!((ks[100] - ks[101]).abs() < 0.01, "sin salto en la diagonal");
        assert!(ks.iter().all(|k| *k > -0.01 && *k < 1.3), "sin ondas ni picos: {:?}", ks.iter().cloned().fold(0.0, f32::max));
        assert!(ks[..=100].windows(2).all(|w| w[1] >= w[0] - 0.02), "crece hasta la diagonal");
    }
    #[test]
    fn capsula_es_redonda() {
        let p = isla(200.0, 36.0, 18.0, 18.0, 0.0);
        // En los costados debe parecerse a un círculo de radio 18.
        for (x, y) in p.polygon().into_iter().filter(|q| q.0 < 20.0 + 5.0) {
            let d = (x - 38.0).hypot(y - 18.0);
            assert!((d - 18.0).abs() < 0.35, "{x} {y} {d}");
        }
    }
    #[test]
    fn nunca_se_sale_ni_da_nan() {
        for (w, h) in [(0.0, 0.0), (1.0, 1.0), (10.0, 40.0), (190.0, 36.0), (560.0, 320.0), (30.0, 4.0)] {
            for (rt, rb, e) in [(0.0, 0.0, 0.0), (18.0, 18.0, 0.0), (99.0, 5.0, 0.0), (5.0, 99.0, 12.0), (0.0, 30.0, 40.0)] {
                let i = isla(w, h, rt, rb, e);
                let b = i.bounds().inset(-0.01);
                for (x, y) in i.polygon() {
                    assert!(x.is_finite() && y.is_finite());
                    assert!(x >= b.x && x <= b.right() && y >= b.y && y <= b.bottom(), "{i:?} {x} {y}");
                }
            }
        }
    }
    #[test]
    fn orejas_concavas() {
        let i = isla(200.0, 40.0, 0.0, 18.0, 12.0);
        assert_eq!(i.bounds(), Rect::new(8.0, 0.0, 224.0, 40.0));
        assert!(i.contains(15.0, 0.2), "la punta toca el borde superior");
        assert!(!i.contains(12.0, 6.0), "debajo de la oreja está vacío");
        assert!(i.contains(120.0, 20.0) && !i.contains(21.0, 39.0));
        // El contorno abierto no recorre el borde de la pantalla.
        assert!(!i.path(true).contains(&Seg::Close) && i.path(false).contains(&Seg::Close));
    }
    #[test]
    fn clic_respeta_esquinas() {
        let i = isla(190.0, 36.0, 18.0, 18.0, 0.0);
        assert!(!i.contains(21.0, 1.0) && i.contains(21.0, 18.0) && !i.contains(300.0, 18.0));
    }
    #[test]
    fn trazados() {
        assert_eq!(parse("M1 2 3 4h-1.5.5"), Some(vec![Seg::Move((1.0, 2.0)), Seg::Line((3.0, 4.0)), Seg::Line((1.5, 4.0)), Seg::Line((2.0, 4.0))]));
        assert!(parse("M1").is_none() && parse("1 2").is_none() && parse("M0 0 X1").is_none());
        let a = area(&flatten(&parse("O10 10 5").unwrap(), 16)[0]);
        assert!((a - std::f32::consts::PI * 25.0).abs() < 0.5, "{a}");
        // Medio círculo por arriba (sentido horario, de izquierda a derecha).
        let q = &flatten(&parse("M5 10a5 5 0 0 1 10 0").unwrap(), 8)[0];
        assert!(q.iter().all(|p| p.1 < 10.01) && q.iter().any(|p| (p.1 - 5.0).abs() < 0.01));
    }
}
