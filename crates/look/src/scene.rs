//! Escenas: un fondo que se mueve despacio dentro de la isla abierta. Todo es función del tiempo: pausar y seguir no da
//! saltos, y no hay partículas que recordar.
//!
//! Lo dibujado nunca pasa de los colores de `Tones`; con el velo de la paleta encima, el texto pasa AA en toda la isla.
use crate::{color::Rgb, shape::*, theme::Palette};
use islet_gfx::{Canvas, Color, Island, Rect};
use serde::{Deserialize, Serialize};
use std::{f32::consts::TAU, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    Spring,
    Summer,
    Autumn,
    Winter,
    Night,
    Sea,
}

/// Los únicos colores de una escena.
#[derive(Clone, Copy)]
struct Tones {
    sky: Color,
    low: Color,
    /// Siluetas, de lejos a cerca.
    land: [Color; 3],
    /// Lo que cae, brilla o flota.
    mote: [Color; 3],
    /// Sol, luna, espuma.
    light: Color,
}
impl Tones {
    fn of(v: [u32; 9]) -> Self {
        let c = v.map(Color::hex);
        Self { sky: c[0], low: c[1], land: [c[2], c[3], c[4]], mote: [c[5], c[6], c[7]], light: c[8] }
    }
    fn all(&self) -> [Color; 9] {
        [self.sky, self.low, self.land[0], self.land[1], self.land[2], self.mote[0], self.mote[1], self.mote[2], self.light]
    }
}

impl Scene {
    pub const ALL: [Self; 6] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter, Self::Night, Self::Sea];
    pub fn name(self) -> &'static str {
        match self {
            Self::Spring => "Primavera",
            Self::Summer => "Verano",
            Self::Autumn => "Otoño",
            Self::Winter => "Invierno",
            Self::Night => "Noche",
            Self::Sea => "Mar",
        }
    }
    /// La estación de ese mes (1..=12). En el hemisferio sur van al revés.
    pub fn of_month(month: u32, south: bool) -> Self {
        let m = if south { month + 6 } else { month } % 12;
        match m {
            0..=2 => Self::Winter,
            3..=5 => Self::Spring,
            6..=8 => Self::Summer,
            _ => Self::Autumn,
        }
    }
    /// Fondo y acento que le van.
    pub fn colors(self) -> (Rgb, Rgb) {
        let (a, b) = match self {
            Self::Spring => (0x170F1A, 0xF3A6C8),
            Self::Summer => (0x1C0F16, 0xFFB057),
            Self::Autumn => (0x1A100B, 0xFF9A5C),
            Self::Winter => (0x0D151F, 0x9FD4F5),
            Self::Night => (0x0A0D1F, 0xB3BCFF),
            Self::Sea => (0x071821, 0x6FDCE0),
        };
        (Rgb::hex(a), Rgb::hex(b))
    }
    fn tones(self, dark: bool) -> Tones {
        Tones::of(match (self, dark) {
            (Self::Spring, true) => [0x2A1636, 0x5A2A4E, 0x3B2A50, 0x26334A, 0x16302C, 0xB2577F, 0x9A4B8C, 0xC06C74, 0xA0587A],
            (Self::Summer, true) => [0x3A1440, 0x9A3A34, 0x5C2038, 0x3B142C, 0x210B1C, 0xB86A2A, 0xA65A24, 0xC07A3A, 0xB9602C],
            (Self::Autumn, true) => [0x33180F, 0x7A3A18, 0x552612, 0x3A180E, 0x220E0A, 0xB4531A, 0x9C3A1C, 0xA8701C, 0x9C5A22],
            (Self::Winter, true) => [0x0E1E38, 0x2E5480, 0x22456C, 0x2F5880, 0x3D6A94, 0x5C7E9E, 0x4F7698, 0x62829E, 0x587C9E],
            (Self::Night, true) => [0x090D34, 0x38348C, 0x222468, 0x14184A, 0x090C2A, 0x6A74B4, 0x5E68AC, 0x7A74A6, 0x737CB4],
            (Self::Sea, true) => [0x0A2A48, 0x1A6E86, 0x116078, 0x0C4664, 0x082C48, 0x34808E, 0x2A7284, 0x44808E, 0x3E8492],
            (Self::Spring, false) => [0xFBE9F1, 0xE6F2DC, 0xE3D6EE, 0xCFE6D2, 0xBCDDBE, 0xF2AFC8, 0xE9B6DE, 0xF6BFB8, 0xF7C6D8],
            (Self::Summer, false) => [0xFFE9C9, 0xFFC9A6, 0xF7BFA6, 0xEEB4A8, 0xE6AFA8, 0xFFC07A, 0xF9B878, 0xFFD08C, 0xFFD592],
            (Self::Autumn, false) => [0xFCEBD6, 0xF6CFA4, 0xECC39C, 0xE6B794, 0xDDB08E, 0xF0AE7C, 0xE6AC90, 0xE9C07C, 0xF6C998],
            (Self::Winter, false) => [0xE1EDF8, 0xC9DEF0, 0xC0D6E8, 0xD6E6F2, 0xEAF3FA, 0xFFFFFF, 0xF4FAFF, 0xFFFFFF, 0xFFFFFF],
            (Self::Night, false) => [0xDCDDF7, 0xC9C8EE, 0xC2C3EA, 0xB8BAE4, 0xB0B4DE, 0xFFFFFF, 0xF4F0FF, 0xFFF6E0, 0xFFF8E6],
            (Self::Sea, false) => [0xDDF2F6, 0xBDE3EA, 0xB2DEE6, 0xA6D6E0, 0x9CCEDA, 0xFFFFFF, 0xECFAFC, 0xFFFFFF, 0xF4FDFE],
        })
    }
    /// Lo más claro y lo más oscuro que puede dibujar.
    pub fn extremes(self, dark: bool) -> [Color; 2] {
        let all = self.tones(dark).all();
        let by = |f: fn(f32, f32) -> f32| all.into_iter().reduce(|a, b| if f(a.luminance(), b.luminance()) == a.luminance() { a } else { b }).unwrap_or(Color::BLACK);
        [by(f32::max), by(f32::min)]
    }
}

/// La escena en marcha.
#[derive(Clone, Debug)]
pub struct Stage {
    pub scene: Scene,
    t: f64,
    paused: bool,
}
impl Stage {
    const FRAME: Duration = Duration::from_micros(66_667);
    pub fn new(scene: Scene) -> Self {
        Self { scene, t: 40.0, paused: false }
    }
    /// Pausada (isla cerrada, animaciones apagadas en Windows, batería baja) se queda como una imagen fija.
    pub fn pause(&mut self, on: bool) {
        self.paused = on;
    }
    /// `dt`: tiempo real desde la llamada anterior.
    pub fn step(&mut self, dt: f32) {
        if !self.paused {
            // Tras una pausa larga sigue donde estaba.
            self.t += dt.clamp(0.0, 0.25) as f64;
        }
    }
    /// 15 cuadros por segundo; `None` en pausa.
    pub fn next_frame(&self) -> Option<Duration> {
        (!self.paused).then_some(Self::FRAME)
    }
    /// Escena y velo, recortados a la silueta. Va en lugar del degradado de fondo.
    pub fn draw(&self, c: &Canvas, i: &Island, p: &Palette) {
        c.clip_island(i, |c| self.draw_in(c, i.bounds(), p));
    }
    /// Lo mismo cuando ya se está dentro de un recorte, o para una miniatura.
    pub fn draw_in(&self, c: &Canvas, r: Rect, p: &Palette) {
        let k = self.scene.tones(p.dark);
        c.fill_gradient(r, 0.0, k.sky, k.low, 90.0);
        let s = Set { c, r, k, t: self.t };
        match self.scene {
            Scene::Spring => s.spring(),
            Scene::Summer => s.summer(),
            Scene::Autumn => s.autumn(),
            Scene::Winter => s.winter(),
            Scene::Night => s.night(),
            Scene::Sea => s.sea(),
        }
        c.fill_gradient(r, 0.0, p.bg.alpha(p.veil), p.bg2.alpha(p.veil), 90.0);
    }
}

struct Set<'a> {
    c: &'a Canvas<'a>,
    r: Rect,
    k: Tones,
    t: f64,
}
impl Set<'_> {
    /// Fase 0..1 que da la vuelta cada `period` segundos.
    fn turn(&self, period: f32, from: f32) -> f32 {
        (self.t / period as f64 + from as f64).rem_euclid(1.0) as f32
    }
    fn wave(&self, period: f32, from: f32) -> f32 {
        (self.turn(period, from) * TAU).sin()
    }
    /// Punto en fracciones de la isla.
    fn at(&self, x: f32, y: f32) -> Pt {
        (self.r.x + self.r.w * x, self.r.y + self.r.h * y)
    }
    /// Unidad de tamaño: 1 en la isla abierta, menos en las miniaturas.
    fn unit(&self) -> f32 {
        (self.r.w / 560.0).clamp(0.2, 1.4)
    }
    /// Colinas suaves: `base` y `high` en fracciones del alto.
    fn hills(&self, base: f32, high: f32, seed: f32, top: Color, bottom: Color) {
        let (r, u) = (self.r, self.unit());
        let f = |x: f32| r.y + r.h * (base - high * (0.55 * (x / (92.0 * u) + seed).sin() + 0.45 * (x / (41.0 * u) + seed * 2.3).sin()));
        ridge(self.c, r, 7.0 * u, f, top, bottom);
    }
    /// Lo que cae: de arriba a abajo en `period` segundos, meciéndose. Devuelve punto, fase del vaivén y opacidad.
    fn fall(&self, i: u32, period: f32, sway: f32) -> (Pt, f32, f32) {
        let q = self.turn(period * (0.8 + 0.5 * rnd(i, 1)), rnd(i, 2));
        let phase = self.turn(3.0 + 3.0 * rnd(i, 3), rnd(i, 4)) * TAU;
        // Con la isla apaisada lo repartido por igual se ve en columnas: el viento lo va llevando.
        let x = (rnd(i, 5) + 0.16 * q + sway * phase.sin()).rem_euclid(1.0);
        let edge = ease(x * 14.0) * ease((1.0 - x) * 14.0);
        (self.at(x, -0.06 + 1.12 * q), phase, edge)
    }

    fn spring(&self) {
        let (c, k, u) = (self.c, self.k, self.unit());
        c.glow(self.at(0.24, 0.86), self.r.w * 0.38, k.light.alpha(0.55));
        self.hills(0.80, 0.07, 1.0, k.land[0], k.land[0]);
        self.hills(0.89, 0.06, 4.2, k.land[1], k.land[1]);
        self.hills(1.0, 0.05, 2.4, k.land[2], k.land[2]);
        // Rama en flor desde la esquina.
        let sway = self.wave(7.0, 0.0) * 1.2;
        let tip = |x: f32, y: f32, w: f32| { let p = self.at(1.0, 0.0); (p.0 - x * u, p.1 + y * u + sway * w) };
        for (a, m, b, w) in [((-10.0, 26.0), (70.0, 20.0), (150.0, 58.0), 4.5), ((62.0, 30.0), (92.0, 62.0), (98.0, 88.0), 3.0), ((96.0, 36.0), (132.0, 24.0), (170.0, 30.0), 2.6)] {
            c.polyline(&curve(tip(a.0, a.1, 0.0), tip(m.0, m.1, 0.5), tip(b.0, b.1, 1.0)), w * u, k.land[1]);
        }
        for (i, (x, y, s)) in [(150.0, 58.0, 9.0), (128.0, 46.0, 7.5), (104.0, 38.0, 8.5), (98.0, 88.0, 9.0), (90.0, 66.0, 7.0), (170.0, 30.0, 8.0), (140.0, 28.0, 6.5), (66.0, 28.0, 8.0), (40.0, 26.0, 7.0)].into_iter().enumerate() {
            let p = tip(x, y, x / 170.0);
            for a in 0..5 {
                let (sn, cs) = (a as f32 / 5.0 * TAU + i as f32).sin_cos();
                c.circle((p.0 + cs * s * 0.52 * u, p.1 + sn * s * 0.52 * u), s * 0.46 * u, k.mote[i % 3]);
            }
            c.circle(p, s * 0.26 * u, k.land[0]);
        }
        for i in 0..16 {
            let (p, ph, a) = self.fall(i, 19.0, 0.02);
            let s = (3.4 + 2.6 * rnd(i, 6)) * u;
            // Gira en el aire: a ratos se ve de canto.
            let x = Xf::ID.scaled(s, s * (0.45 + 0.4 * (ph * 2.0).cos().abs())).turned(rnd(i, 7) * 360.0 + ph.sin() * 50.0).moved(p.0, p.1);
            Shape::leaf((-1.0, 0.0), (0.1, -0.35), (1.0, 0.0), 1.1).map(x).fill(c, k.mote[i as usize % 3].alpha(a));
        }
    }

    fn summer(&self) {
        let (c, k, u) = (self.c, self.k, self.unit());
        let sun = self.at(0.5, 0.80);
        let s = self.r.h.min(self.r.w * 0.55);
        c.glow(sun, s * (0.86 + 0.03 * self.wave(9.0, 0.0)), k.light.alpha(0.75));
        c.circle(sun, s * 0.27, k.mote[2]);
        // El mar en calma parte el reflejo del sol en franjas.
        let sea = self.at(0.0, 0.82).1;
        c.fill_gradient(Rect::new(self.r.x, sea, self.r.w, self.r.bottom() - sea), 0.0, k.land[0], k.land[2], 90.0);
        for i in 0..7 {
            let q = i as f32 / 7.0;
            let y = sea + (self.r.bottom() - sea) * (q * q * 0.9 + 0.05);
            let w = s * (0.25 - 0.13 * q) * (1.0 + 0.22 * self.wave(3.4 + q, q * 2.7));
            c.fill_round(Rect::centered_at(sun.0 + 5.0 * u * self.wave(5.0, q), y, w * 2.0, 2.6 * u), 1.3 * u, k.mote[1].alpha(0.85 - 0.5 * q));
        }
        // Palmas a contraluz en las dos orillas.
        for (side, h, n) in [(0.0f32, 0.40, 0u32), (1.0, 0.30, 9)] {
            let m = if side == 0.0 { 1.0 } else { -1.0 };
            let foot = self.at(side + 0.075 * m, 1.05);
            let sway = self.wave(6.5, side * 0.3) * 3.0 * u;
            let top = (foot.0 + m * 16.0 * u + sway, self.r.y + self.r.h * h);
            c.polyline(&curve(foot, (foot.0 - m * 6.0 * u, (foot.1 + top.1) / 2.0), top), 6.0 * u, k.land[2]);
            // Ninguna apunta derecho arriba: se doblaría sobre sí misma.
            for i in 0..6 {
                let a = (-200.0 + i as f32 * 44.0 + 8.0 * rnd(n + i, 1)).to_radians();
                let l = (54.0 + 14.0 * rnd(n + i, 2)) * u;
                let end = (top.0 + a.cos() * l + sway, top.1 + a.sin() * l * 0.55 + (20.0 + 14.0 * a.cos().abs()) * u);
                let mid = (top.0 + a.cos() * l * 0.55 + sway * 0.4, top.1 + a.sin() * l * 0.7 - 8.0 * u);
                Shape::leaf(top, mid, end, 11.0 * u).fill(c, k.land[2]);
            }
        }
        for i in 0..12 {
            let q = self.turn(13.0 + 8.0 * rnd(i, 1), rnd(i, 2));
            let p = self.at(rnd(i, 3) + 0.03 * self.wave(6.0, rnd(i, 4)), 0.95 - 0.75 * q);
            c.circle(p, (1.1 + rnd(i, 5)) * u, k.mote[2].alpha((q * std::f32::consts::PI).sin() * 0.8));
        }
    }

    fn autumn(&self) {
        let (c, k, u) = (self.c, self.k, self.unit());
        c.glow(self.at(0.78, 0.72), self.r.w * 0.36, k.light.alpha(0.7));
        self.hills(0.82, 0.05, 0.4, k.land[0], k.land[0]);
        // Bosque: copas redondas en dos filas.
        for row in 0..2u32 {
            let base = self.at(0.0, 0.90 + 0.13 * row as f32).1;
            for i in 0..15 {
                let n = i + row * 40;
                let x = self.at((i as f32 + 0.6 * rnd(n, 1)) / 14.0, 0.0).0;
                let s = (15.0 + 12.0 * rnd(n, 2)) * u;
                let lean = self.wave(8.0, rnd(n, 3)) * 0.02;
                let crown = Shape::smooth(&[(-0.62, -0.7), (-0.55, -1.7), (0.0, -2.35), (0.55, -1.7), (0.62, -0.7), (0.0, -0.35)]);
                crown.map(Xf::ID.scaled(s, s).leaned(lean).moved(x, base)).fill(c, k.land[1 + row as usize]);
                c.line((x, base), (x, base - s * 0.8), 2.4 * u, k.land[1 + row as usize]);
            }
            c.fill_round(Rect::new(self.r.x, base - 1.0, self.r.w, self.r.bottom() - base + 2.0), 0.0, k.land[1 + row as usize]);
        }
        for i in 0..15 {
            let (p, ph, a) = self.fall(i, 15.0, 0.035);
            let s = (5.0 + 3.4 * rnd(i, 6)) * u;
            let x = Xf::ID.scaled(s, s * (0.5 + 0.5 * (ph + 1.0).cos().abs())).turned(rnd(i, 7) * 360.0 + ph.sin() * 70.0).moved(p.0, p.1);
            let col = k.mote[i as usize % 3].alpha(a);
            Shape::leaf((-1.0, 0.1), (0.0, -0.3), (1.0, 0.1), 1.0).map(x).fill(c, col);
            c.line(x.at((-1.0, 0.1)), x.at((-1.5, 0.3)), 0.9 * u, col);
        }
    }

    fn winter(&self) {
        let (c, k, u) = (self.c, self.k, self.unit());
        c.glow(self.at(0.20, 0.10), self.r.w * 0.34, k.light.alpha(0.45));
        self.hills(0.80, 0.07, 3.1, k.land[0], k.land[0]);
        let pine = |x: f32, y: f32, s: f32, col: Color| {
            for (w, top, bot) in [(0.60, -1.30, -0.10), (0.48, -1.85, -0.75), (0.34, -2.35, -1.40)] {
                Shape::faceted(&[(0.0, top), (w, bot), (-w, bot)], 0.12).map(Xf::ID.scaled(s, s).moved(x, y)).fill(c, col);
            }
            c.line((x, y), (x, y - s * 0.3), s * 0.16, col);
        };
        for i in 0..11 {
            let x = (i as f32 + 0.7 * rnd(i, 1)) / 11.0;
            // Un claro en medio, donde suele ir el texto.
            if (0.34..0.62).contains(&x) {
                continue;
            }
            let p = self.at(x, 0.90 + 0.05 * rnd(i, 2));
            pine(p.0, p.1, (17.0 + 12.0 * rnd(i, 3)) * u, k.sky.mix(k.land[0], 0.35));
        }
        self.hills(0.92, 0.035, 5.0, k.land[1], k.land[1]);
        self.hills(1.0, 0.04, 1.2, k.land[2], k.land[2]);
        for i in 0..44 {
            let far = rnd(i, 6);
            let (p, _, a) = self.fall(i, 11.0 + 14.0 * far, 0.012);
            c.circle(p, (2.3 - 1.4 * far) * u, k.mote[i as usize % 3].alpha(a * (0.95 - 0.5 * far)));
        }
    }

    fn night(&self) {
        let (c, k, u) = (self.c, self.k, self.unit());
        for i in 0..52 {
            let p = self.at(rnd(i, 1), rnd(i, 2) * 0.78);
            let bright = rnd(i, 3);
            let tw = 0.62 + 0.38 * self.wave(3.0 + 5.0 * rnd(i, 4), rnd(i, 5));
            let col = k.mote[i as usize % 3].alpha((0.35 + 0.65 * bright) * tw);
            if bright > 0.9 {
                Shape::spark(p, 5.0 * u).fill(c, col);
            } else {
                c.circle(p, (0.6 + 0.8 * bright) * u, col);
            }
        }
        let moon = self.at(0.84, 0.30);
        let m = 24.0 * u;
        c.glow(moon, m * 3.4, k.light.alpha(0.40));
        // Cuarto creciente: dos arcos que comparten las puntas.
        let arc = |r: f32, x: f32, from: f32, to: f32| (0..=14).map(move |i| { let a = (from + (to - from) * i as f32 / 14.0).to_radians(); (x + r * a.cos(), r * a.sin()) });
        let outer = arc(1.0, 0.0, 60.0, 300.0);
        let inner = arc(1.0, 1.0, 240.0, 120.0);
        Shape(outer.chain(inner).collect()).map(Xf::ID.scaled(m, m).turned(-28.0).moved(moon.0, moon.1)).fill(c, k.light);
        // Una estrella fugaz cada tanto.
        let q = self.turn(17.0, 0.35) * 17.0 / 0.9;
        if q < 1.0 {
            let n = (self.t / 17.0 + 0.35).floor() as u32;
            let from = self.at(0.12 + 0.4 * rnd(n, 8), 0.06 + 0.12 * rnd(n, 9));
            let p = |d: f32| (from.0 + 190.0 * u * d, from.1 + 62.0 * u * d);
            let fade = (q * std::f32::consts::PI).sin();
            for i in 0..8 {
                let (a, b) = (q - i as f32 * 0.035, q - (i + 1) as f32 * 0.035);
                c.line(p(a), p(b), (1.8 - 0.2 * i as f32) * u, k.mote[0].alpha(fade * (1.0 - i as f32 / 8.0)));
            }
        }
        self.hills(0.86, 0.06, 2.0, k.land[0], k.land[1]);
        self.hills(0.97, 0.06, 5.5, k.land[2], k.land[2]);
    }

    fn sea(&self) {
        let (c, k, u, r) = (self.c, self.k, self.unit(), self.r);
        c.glow(self.at(0.72, 0.36), r.w * 0.30, k.light.alpha(0.45));
        let wave = |n: usize, x: f32| {
            let n = n as f32;
            let y = r.y + r.h * (0.56 + 0.125 * n);
            let a = (3.2 + 1.3 * n) * u;
            y + a * ((x / ((66.0 + 12.0 * n) * u) + n * 1.7 + self.turn(15.0 - 2.0 * n, 0.0) * TAU).sin() + 0.5 * (x / ((29.0 + 5.0 * n) * u) - self.turn(9.0 - n, n * 0.2) * TAU).sin())
        };
        // Velero lejano, entre la primera ola y la segunda.
        let bx = r.w * (0.30 + 0.05 * self.wave(60.0, 0.0));
        let tilt = (wave(0, bx + 6.0) - wave(0, bx - 6.0)) * 3.0;
        let boat = Xf::ID.scaled(u, u).turned(tilt).moved(r.x + bx, wave(0, bx) + 2.0 * u);
        Shape::faceted(&[(-13.0, -3.0), (13.0, -3.0), (8.0, 4.0), (-8.0, 4.0)], 2.0).map(boat).fill(c, k.land[2]);
        Shape::faceted(&[(-1.0, -31.0), (-1.0, -5.0), (-13.0, -5.0)], 1.4).map(boat).fill(c, k.mote[2]);
        Shape::faceted(&[(1.5, -26.0), (11.0, -5.0), (1.5, -5.0)], 1.4).map(boat).fill(c, k.mote[1]);
        for n in 0..4 {
            let body = k.land[0].mix(k.land[2], n as f32 / 3.0);
            ridge(c, r, 7.0 * u, |x| wave(n, x), body, body.mix(k.land[2], 0.5));
            let step = 6.0 * u;
            let crest: Vec<Pt> = (0..=(r.w / step) as i32 + 1).map(|i| { let x = i as f32 * step; (r.x + x, wave(n, x) + 0.6 * u) }).collect();
            c.polyline(&crest, 1.4 * u, k.light.alpha(0.55 - 0.1 * n as f32));
        }
        // Reflejos cortos sobre el agua.
        for i in 0..18 {
            let n = i as usize % 4;
            let x = r.w * (rnd(i, 1) + self.turn(70.0, 0.0)).rem_euclid(1.0);
            let glint = self.wave(3.0 + 3.0 * rnd(i, 2), rnd(i, 3)).max(0.0);
            let w = (6.0 + 12.0 * rnd(i, 4)) * u * (0.6 + 0.4 * glint);
            c.fill_round(Rect::centered_at(r.x + x, wave(n, x) + (8.0 + 12.0 * rnd(i, 5)) * u, w, 1.6 * u), 0.8 * u, k.mote[0].alpha(0.6 * glint));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use islet_gfx::Gfx;

    /// Con píxeles de verdad: ningún punto de ninguna escena deja un texto por debajo de AA.
    #[test]
    fn texto_legible_en_cada_pixel() {
        let g = Gfx::new_warp().unwrap();
        for s in Scene::ALL {
            for bg in [s.colors().0, Rgb::hex(0xFAF6F0)] {
                let p = Theme { scene: Some(s), ..Theme::new("x", bg, s.colors().1) }.palette();
                let mut stage = Stage::new(s);
                for at in [0.0, 7.3, 11.4] {
                    stage.t = 40.0 + at;
                    let px = g.render_to_pixels(280, 160, 1.0, |c| stage.draw_in(c, c.bounds(), &p)).unwrap();
                    for q in px.data.as_chunks::<4>().0 {
                        let back = Color::from(Rgb(q[2], q[1], q[0]));
                        for (n, t) in [("text", p.text), ("text2", p.text2), ("text3", p.text3), ("accent", p.accent), ("warn", p.warn), ("danger", p.danger), ("good", p.good)] {
                            assert!(t.contrast(back) >= 4.5, "{s:?} oscura={} {n} {:.2}", p.dark, t.contrast(back));
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn ritmo_y_pausa() {
        let mut s = Stage::new(Scene::Sea);
        assert!(s.next_frame().unwrap() >= Duration::from_micros(66_666));
        s.pause(true);
        let t = s.t;
        s.step(5.0);
        assert!(s.t == t && s.next_frame().is_none());
        s.pause(false);
        s.step(3600.0);
        assert!(s.t - t < 0.3, "tras dormir no salta");
    }
    #[test]
    fn meses() {
        assert_eq!((Scene::of_month(1, false), Scene::of_month(12, false), Scene::of_month(4, false)), (Scene::Winter, Scene::Winter, Scene::Spring));
        assert_eq!((Scene::of_month(1, true), Scene::of_month(7, true), Scene::of_month(10, true)), (Scene::Summer, Scene::Winter, Scene::Spring));
    }
}
