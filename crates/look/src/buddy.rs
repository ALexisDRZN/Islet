//! El personaje: un islote con cara, su marea y algo que crece encima. Hecho de curvas, sin imágenes.
//!
//! Se dibuja en un lienzo de 100x100 con el agua en y = 86. En reposo solo pide el cuadro del próximo parpadeo.
use crate::shape::*;
use islet_core::Spring;
use islet_gfx::{Canvas, Color, Rect, Text, Weight};
use serde::{Deserialize, Serialize};
use std::{f32::consts::{PI, TAU}, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Arena y una palmera.
    #[default]
    Dune,
    /// Volcán que echa nubecitas.
    Cone,
    /// Témpano con un pino nevado.
    Berg,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Dune, Self::Cone, Self::Berg];
    pub fn name(self) -> &'static str {
        match self {
            Self::Dune => "Duna",
            Self::Cone => "Fumarola",
            Self::Berg => "Témpano",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mood {
    #[default]
    Calm,
    Happy,
    Dancing,
    Thinking,
    Typing,
    Surprised,
    Sad,
    Angry,
    Dizzy,
    InLove,
    Laughing,
    Asleep,
    /// Atento a quien le habla.
    Listening,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Eye {
    Open,
    /// Arco hacia arriba: contento.
    Joy,
    Shut,
    Heart,
    Spiral,
}

const STRETCH: usize = 0;
const LIFT: usize = 1;
const DROOP: usize = 2;
const PERK: usize = 3;
const BROW: usize = 4;
const BROW_ON: usize = 5;
const MOUTH_W: usize = 6;
const MOUTH_C: usize = 7;
const MOUTH_O: usize = 8;
const BLUSH: usize = 9;
const EYE: usize = 10;
const HEAT: usize = 11;
const N: usize = 12;

impl Mood {
    pub const ALL: [Self; 13] = [Self::Calm, Self::Happy, Self::Dancing, Self::Thinking, Self::Typing, Self::Surprised, Self::Sad, Self::Angry, Self::Dizzy, Self::InLove, Self::Laughing, Self::Asleep, Self::Listening];
    pub fn name(self) -> &'static str {
        match self {
            Self::Calm => "Tranquilo",
            Self::Happy => "Contento",
            Self::Dancing => "Bailando",
            Self::Thinking => "Pensando",
            Self::Typing => "Escribiendo",
            Self::Surprised => "Sorprendido",
            Self::Sad => "Triste",
            Self::Angry => "Enojado",
            Self::Dizzy => "Mareado",
            Self::InLove => "Enamorado",
            Self::Laughing => "Riendo",
            Self::Asleep => "Dormido",
            Self::Listening => "Escuchando",
        }
    }
    /// Estirón, salto, caída y alzada de lo de arriba, ceja (positivo = enojo), ceja visible, boca: ancho, curva y
    /// apertura; rubor, tamaño de ojos, acaloramiento.
    fn pose(self) -> [f32; N] {
        match self {
            Self::Calm => [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.5, 2.6, 0.0, 0.45, 1.0, 0.0],
            Self::Happy => [1.03, 1.0, 0.0, 0.6, 0.0, 0.0, 7.5, 3.4, 0.75, 0.9, 1.0, 0.0],
            Self::Dancing => [1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 7.0, 4.2, 0.35, 0.8, 1.0, 0.0],
            Self::Thinking => [1.02, 0.0, 0.0, 0.2, -0.35, 0.9, 3.6, -0.4, 0.0, 0.3, 1.0, 0.0],
            Self::Typing => [0.98, 0.0, 0.1, 0.0, 0.25, 0.6, 3.8, 0.8, 0.0, 0.35, 0.95, 0.0],
            Self::Surprised => [1.09, 3.0, 0.0, 1.0, -0.2, 0.85, 3.0, 0.0, 1.0, 0.4, 1.22, 0.0],
            Self::Sad => [0.95, 0.0, 1.0, 0.0, -0.9, 1.0, 5.6, -3.0, 0.0, 0.2, 1.02, 0.0],
            Self::Angry => [0.96, 0.0, 0.0, 0.7, 1.0, 1.0, 5.6, -2.4, 0.0, 0.5, 0.95, 1.0],
            Self::Dizzy => [0.98, 0.0, 0.5, 0.0, 0.0, 0.0, 6.0, 0.0, 0.0, 0.2, 1.1, 0.0],
            Self::InLove => [1.03, 1.0, 0.0, 0.7, 0.0, 0.0, 6.6, 3.6, 0.55, 1.0, 1.1, 0.0],
            Self::Laughing => [1.0, 0.0, 0.0, 0.6, 0.0, 0.0, 9.0, 3.0, 1.35, 1.0, 1.05, 0.0],
            Self::Asleep => [0.94, 0.0, 0.6, 0.0, 0.0, 0.0, 2.4, 0.0, 0.45, 0.6, 1.0, 0.0],
            Self::Listening => [1.05, 1.0, 0.0, 1.0, -0.2, 0.55, 4.0, 1.8, 0.2, 0.6, 1.14, 0.0],
        }
    }
    fn eye(self) -> Eye {
        match self {
            Self::Happy | Self::Dancing | Self::Laughing => Eye::Joy,
            Self::Asleep => Eye::Shut,
            Self::InLove => Eye::Heart,
            Self::Dizzy => Eye::Spiral,
            _ => Eye::Open,
        }
    }
    /// Se mueve mientras dura, no solo al llegar.
    fn loops(self) -> bool {
        !matches!(self, Self::Calm | Self::Happy | Self::Surprised | Self::Asleep | Self::Listening)
    }
    /// A dónde mira por su cuenta.
    fn gaze(self, t: f32) -> Option<Pt> {
        match self {
            Self::Thinking => Some((0.75, -0.95)),
            Self::Typing => Some((0.55 * (t * 2.6).sin(), 0.9)),
            Self::Sad => Some((-0.1, 0.8)),
            _ => None,
        }
    }
}

/// Meneo continuo: lado, salto, ladeo, estirón.
fn motion(m: Mood, t: f32) -> [f32; 4] {
    match m {
        Mood::Dancing => {
            // 116 golpes por minuto: cae en cada golpe y se ladea uno sí y uno no.
            let b = t * 116.0 / 60.0;
            let hop = (b * PI).sin().abs();
            [2.6 * (b * PI).sin(), 5.5 * hop, 0.15 * (b * PI).sin(), -0.055 + 0.10 * hop]
        }
        Mood::Thinking => [0.0, 0.0, 0.035 * (t * 1.7).sin(), 0.0],
        Mood::Typing => [0.0, 0.0, 0.015 * (t * 2.6).sin(), 0.012 * (t * 13.0).sin()],
        Mood::Sad => [0.0, 0.0, 0.02 * (t * 1.3).sin(), 0.008 * (t * 2.0).sin()],
        Mood::Angry => [0.9 * (t * 34.0).sin(), 0.0, 0.0, 0.02 * (t * 5.0).sin()],
        Mood::Dizzy => [2.4 * (t * 2.6).sin(), 0.0, 0.11 * (t * 2.6).cos(), 0.0],
        Mood::InLove => [0.0, 1.2 * (t * 3.2).sin().max(0.0), 0.06 * (t * 1.6).sin(), 0.018 * (t * 6.4).sin()],
        Mood::Laughing => [0.0, 2.6 * (t * 15.0).sin().abs(), 0.03 * (t * 4.0).sin(), 0.04 * (t * 15.0).sin()],
        _ => [0.0; 4],
    }
}

#[derive(Clone, Debug)]
pub struct Buddy {
    pub kind: Kind,
    mood: Mood,
    old: Mood,
    /// 0 = todavía el ánimo anterior, 1 = el nuevo. A la mitad los ojos están cerrados y se cambian.
    swap: Spring,
    pose: [Spring; N],
    gaze: [Spring; 2],
    looking: Option<Pt>,
    /// Lo de arriba llega tarde a los movimientos: se mece.
    tail: Spring,
    t: f32,
    blink_in: f32,
    blink: Option<f32>,
    blinks: u32,
    /// Ánimo pasajero: a cuál vuelve y cuánto falta.
    back: Option<(Mood, f32)>,
    pokes: u32,
    poked: f32,
    hour: f32,
    lively: bool,
    still: bool,
}

impl Default for Buddy {
    fn default() -> Self {
        Self::new(Kind::Dune)
    }
}

const BLINK: f32 = 0.19;

impl Buddy {
    pub fn new(kind: Kind) -> Self {
        let p = Mood::Calm.pose();
        Self {
            kind,
            mood: Mood::Calm,
            old: Mood::Calm,
            swap: Spring::new(1.0, 0.30, 1.0),
            pose: std::array::from_fn(|i| Spring::new(p[i], if i < 4 { 0.42 } else { 0.30 }, if i < 4 { 0.55 } else { 0.9 })),
            gaze: [Spring::new(0.0, 0.24, 0.9), Spring::new(0.0, 0.24, 0.9)],
            looking: None,
            tail: Spring::new(0.0, 0.62, 0.35),
            t: 0.0,
            blink_in: 3.0,
            blink: None,
            blinks: 0,
            back: None,
            pokes: 0,
            poked: 0.0,
            hour: 12.0,
            lively: false,
            still: false,
        }
    }
    pub fn mood(&self) -> Mood {
        self.mood
    }
    /// Ánimo que dura hasta que se pida otro. Si hay uno pasajero, se verá al terminar.
    pub fn set(&mut self, m: Mood) {
        match &mut self.back {
            Some((to, _)) => *to = m,
            None => self.go(m),
        }
    }
    /// Reacción de unos segundos; luego vuelve al de antes.
    pub fn flash(&mut self, m: Mood, secs: f32) {
        let to = self.back.map_or(self.mood, |b| b.0);
        self.back = Some((to, secs));
        self.go(m);
    }
    /// Clic sobre el personaje. Insistir tiene consecuencias.
    pub fn poke(&mut self) {
        self.pokes = if self.poked > 0.0 { self.pokes + 1 } else { 1 };
        self.poked = 2.5;
        self.tail.velocity += 90.0;
        self.pose[STRETCH].velocity -= 1.6;
        let (m, s) = match self.pokes {
            1 => (Mood::Surprised, 1.1),
            2 | 3 => (Mood::Laughing, 1.8),
            4 => (Mood::InLove, 2.4),
            5 | 6 => (Mood::Dizzy, 3.0),
            _ => (Mood::Angry, 2.6),
        };
        self.flash(m, s);
    }
    /// Hacia dónde mirar, en las mismas coordenadas que el `Rect` de `draw`; `None` = al frente. Los ojos solo giran
    /// si el punto está cerca: lejos ya no hay nada que seguir ni cuadros que gastar.
    pub fn look(&mut self, at: Option<Pt>, me: Rect) {
        let me = me.contain(1.0, 1.0);
        let (cx, cy) = (me.x + me.w * 0.5, me.y + me.h * 0.66);
        self.looking = at.map(|p| {
            let (dx, dy) = (p.0 - cx, p.1 - cy);
            let d = dx.hypot(dy).max(1e-3);
            let k = (d / (me.w * 1.2)).min(1.0) / d;
            // En pasos: un temblor del puntero no cuesta un cuadro.
            let q = |v: f32| (v * 12.0).round() / 12.0;
            (q(dx * k), q(dy * k))
        });
        self.aim();
    }
    /// Hora local con decimales. Cambia la luz: al amanecer florece, de noche se enciende una lucecita.
    pub fn set_hour(&mut self, h: f32) {
        self.hour = h.rem_euclid(24.0);
    }
    /// Respira de continuo (a 15 cuadros por segundo). Solo con la isla abierta.
    pub fn set_lively(&mut self, on: bool) {
        self.lively = on;
    }
    /// Sin animaciones: cada ánimo es una postura fija.
    pub fn set_still(&mut self, on: bool) {
        self.still = on;
    }

    fn go(&mut self, m: Mood) {
        if m == self.mood {
            return;
        }
        self.old = if self.swap.value > 0.5 { self.mood } else { self.old };
        self.mood = m;
        self.swap.snap(0.0);
        self.swap.to(1.0);
        self.blink = None;
        for (s, v) in self.pose.iter_mut().zip(m.pose()) {
            s.to(v);
        }
        // El sobresalto hace vibrar lo de arriba.
        self.tail.velocity += if m == Mood::Surprised { 120.0 } else { 40.0 };
    }
    /// `dt`: segundos reales desde la llamada anterior, aunque hayan pasado varios sin dibujar.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        self.poked = (self.poked - dt).max(0.0);
        if let Some((to, left)) = &mut self.back {
            *left -= dt;
            if *left <= 0.0 {
                let to = *to;
                self.back = None;
                self.go(to);
            }
        }
        if self.still {
            self.blink = None;
            self.t = 1.15;
            let gaze = self.mood.gaze(0.0).unwrap_or_default();
            for s in self.pose.iter_mut().chain([&mut self.swap, &mut self.tail]) {
                s.snap(s.target);
            }
            self.gaze[0].snap(gaze.0);
            self.gaze[1].snap(gaze.1);
            return;
        }
        let small = dt.min(0.1);
        self.t += small;
        self.blink = match self.blink {
            Some(b) if b + dt < BLINK => Some(b + dt),
            Some(_) => {
                self.blinks += 1;
                // De vez en cuando parpadea dos veces.
                self.blink_in = if self.blinks % 5 == 3 { 0.16 } else { 3.2 + 3.6 * rnd(self.blinks, 7) };
                None
            }
            None => {
                self.blink_in -= dt;
                (self.blink_in <= 0.0 && self.blinks_now()).then_some(0.0)
            }
        };
        self.aim();
        let [dx, _, lean, _] = self.sway();
        self.tail.to(-(lean * 90.0 + dx * 2.0));
        for s in self.pose.iter_mut().chain(&mut self.gaze).chain([&mut self.swap, &mut self.tail]) {
            s.step(small);
        }
    }
    fn aim(&mut self) {
        // Quieto no sigue a nadie.
        let seen = self.looking.filter(|_| !self.still);
        let to = self.mood.gaze(self.t).or(seen).unwrap_or_default();
        self.gaze[0].to(to.0);
        self.gaze[1].to(to.1);
    }
    fn blinks_now(&self) -> bool {
        self.mood.eye() == Eye::Open && self.swap.at_rest()
    }
    fn moving(&self) -> bool {
        // La cola se mide en grados: menos de un décimo no se ve.
        let tail = (self.tail.value - self.tail.target).abs() > 0.1 || self.tail.velocity.abs() > 1.0;
        tail || self.pose.iter().chain(&self.gaze).chain([&self.swap]).any(|s| !s.at_rest())
    }
    /// Cuánto se puede esperar para el próximo `step` y cuadro. `None`: hasta que algo cambie.
    pub fn next_frame(&self) -> Option<Duration> {
        if self.still {
            return self.back.map(|b| Duration::from_secs_f32(b.1.max(0.001)));
        }
        if self.blink.is_some() || (!self.mood.loops() && self.moving()) || !self.swap.at_rest() {
            return Some(Duration::from_millis(16));
        }
        let mut wait = f32::INFINITY;
        if self.mood.loops() {
            wait = if self.lively { 1.0 / 30.0 } else { 1.0 / 15.0 };
        } else if self.lively {
            wait = 1.0 / 15.0;
        }
        if self.mood.eye() == Eye::Open {
            wait = wait.min(self.blink_in);
        }
        if let Some(b) = self.back {
            wait = wait.min(b.1);
        }
        wait.is_finite().then(|| Duration::from_secs_f32(wait.max(0.001)))
    }

    /// Meneo de ahora, pasando del ánimo viejo al nuevo.
    fn sway(&self) -> [f32; 4] {
        let k = ease(self.swap.value);
        let (a, b) = (motion(self.old, self.t), motion(self.mood, self.t));
        let mut m: [f32; 4] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
        if self.lively && !self.still {
            let (deep, every) = if self.mood == Mood::Asleep { (0.030, 4.2) } else { (0.012, 3.6) };
            m[3] += deep * (self.t / every * TAU).sin();
        }
        m
    }

    /// Dibuja dentro de `r`, centrado y sin deformar.
    pub fn draw(&self, c: &Canvas, r: Rect) {
        let r = r.contain(1.0, 1.0);
        if r.w < 4.0 {
            return;
        }
        let k = r.w / 100.0;
        let base = Xf::ID.scaled(k, k).moved(r.x, r.y);
        Look { b: self, c, k, base, small: r.w * c.scale() < 40.0, inks: Inks::of(self.kind, self.hour, self.pose[HEAT].value.clamp(0.0, 1.0)) }.draw();
    }
}

/// Colores del momento.
struct Inks {
    body: [Color; 2],
    shade: Color,
    ink: Color,
    crest: [Color; 2],
    trunk: Color,
    sea: [Color; 2],
    deep: Color,
    foam: Color,
    cheek: Color,
    /// 0 de día, 1 de noche; y la hora de las flores.
    night: f32,
    dawn: f32,
}
impl Inks {
    fn of(kind: Kind, hour: f32, heat: f32) -> Self {
        let h = Color::hex;
        let (body, shade, ink, crest, trunk, sea, deep, foam, cheek) = match kind {
            Kind::Dune => ([h(0xFFE9B8), h(0xF3BE7A)], h(0xDB9A5A), h(0x3B2433), [h(0x6FDB8F), h(0x2FA36F)], h(0xA8683F), [h(0x55D6DC), h(0x2A9BC4)], h(0x1F7FA8), h(0xDDFBFA), h(0xFF8D7A)),
            Kind::Cone => ([h(0xF0987C), h(0xC25A62)], h(0x9A3F58), h(0x33142B), [h(0xF6EDF2), h(0xCFC3D6)], h(0xFFC65C), [h(0x7E9BFF), h(0x4C63DA)], h(0x3A4BB4), h(0xE4E9FF), h(0xFFB08A)),
            Kind::Berg => ([h(0xF4FCFF), h(0x9FD3F2)], h(0x72B1DE), h(0x1D2E4F), [h(0x4FB79A), h(0x237A75)], h(0x7A5A4C), [h(0x4FA3E8), h(0x2A6CC4)], h(0x2158A4), h(0xEAF7FF), h(0xFF9DB4)),
        };
        // Cercanía a una hora, en horas de reloj.
        let near = |at: f32, wide: f32| { let d = (hour - at).abs(); ease(1.0 - d.min(24.0 - d) / wide) };
        let night = near(0.5, 6.0).max(near(2.5, 4.0));
        let (dawn, dusk) = (near(7.0, 2.5), near(19.0, 2.4));
        let lit = |c: Color| c.mix(h(0xFF9C8A), 0.12 * dawn).mix(h(0xFF8A4C), 0.20 * dusk).mix(h(0x5A66C8), 0.24 * night);
        let hot = |c: Color| c.mix(h(0xF0503C), 0.34 * heat);
        Self {
            body: body.map(|c| hot(lit(c))),
            shade: hot(lit(shade)),
            ink,
            crest: crest.map(lit),
            trunk: lit(trunk),
            sea: sea.map(lit),
            deep: lit(deep),
            foam: lit(foam),
            cheek,
            night,
            dawn,
        }
    }
}

struct Look<'a> {
    b: &'a Buddy,
    c: &'a Canvas<'a>,
    k: f32,
    base: Xf,
    /// Tan chico que los detalles serían ruido: ojos más grandes y sin adornos.
    small: bool,
    inks: Inks,
}

impl Look<'_> {
    fn v(&self, i: usize) -> f32 {
        self.b.pose[i].value
    }
    fn draw(&self) {
        let b = self.b;
        let [dx, hop, lean, stretch] = b.sway();
        let sy = (self.v(STRETCH) + stretch).clamp(0.7, 1.3);
        let lift = (self.v(LIFT) + hop).max(-2.0);
        let body = Xf::about((50.0, 86.0), |x| x.scaled(1.0 + (1.0 - sy) * 0.8, sy).leaned(lean)).moved(dx, -lift);
        // Agua de detrás, isla, agua de delante.
        self.fill(&Shape::ellipse((50.0, 83.5), 42.0, 7.2), Xf::ID, self.inks.deep, self.inks.sea[1]);
        let tail = Xf::about(self.root(), |x| x.turned(b.tail.value.clamp(-28.0, 28.0)));
        self.crest(tail.then(body));
        self.body(body);
        self.face(body);
        self.tide(lift);
        let k = ease(b.swap.value * 2.0 - 1.0);
        self.extras(b.mood, k, body);
        self.extras(b.old, ease(1.0 - b.swap.value * 2.0), body);
    }
    fn fill(&self, s: &Shape, x: Xf, top: Color, bottom: Color) {
        s.clone().map(x.then(self.base)).shade(self.c, top, bottom);
    }
    fn dot(&self, p: Pt, r: f32, x: Xf, col: Color) {
        self.c.circle(x.then(self.base).at(p), r * x.zoom() * self.k, col);
    }
    fn stroke(&self, p: &[Pt], w: f32, x: Xf, col: Color) {
        let x = x.then(self.base);
        let p: Vec<Pt> = p.iter().map(|p| x.at(*p)).collect();
        self.c.polyline(&p, w * self.k, col);
    }
    /// De dónde nace lo de arriba.
    fn root(&self) -> Pt {
        match self.b.kind {
            Kind::Dune => (53.0, 48.0),
            Kind::Cone => (50.0, 44.0),
            Kind::Berg => (59.0, 44.0),
        }
    }

    fn body(&self, x: Xf) {
        let i = &self.inks;
        let shape = match self.b.kind {
            Kind::Dune => Shape::smooth(&[(17.5, 84.0), (21.0, 66.0), (33.0, 50.0), (51.0, 43.5), (68.0, 50.0), (79.0, 66.0), (82.5, 84.0), (50.0, 91.0)]),
            Kind::Cone => Shape::smooth(&[(18.0, 85.0), (26.0, 69.0), (33.0, 52.0), (37.5, 43.0), (50.0, 41.5), (62.5, 43.0), (67.0, 52.0), (74.0, 69.0), (82.0, 85.0), (50.0, 91.0)]),
            Kind::Berg => Shape::faceted(&[(17.0, 88.0), (21.0, 63.0), (34.0, 48.0), (44.0, 51.0), (57.0, 40.0), (74.0, 52.0), (83.0, 88.0), (50.0, 92.0)], 9.0),
        };
        self.fill(&shape, x, i.body[0], i.body[1]);
        if self.small {
            return;
        }
        match self.b.kind {
            Kind::Dune => {
                // Ondas que deja el viento en la arena.
                for (a, m, b) in [((26.5, 63.0), (30.5, 57.0), (37.0, 53.5)), ((65.0, 52.0), (70.0, 55.0), (73.5, 60.0))] {
                    self.stroke(&curve(a, m, b), 1.7, x, i.shade.alpha(0.42));
                }
                for (p, r) in [((29.0, 72.0), 1.0), ((72.5, 71.0), 1.1), ((75.5, 66.5), 0.8), ((25.8, 76.0), 0.8)] {
                    self.dot(p, r, x, i.shade.alpha(0.55));
                }
            }
            Kind::Cone => {
                // Boca encendida y dos regueros.
                self.fill(&Shape::ellipse((50.0, 43.6), 11.6, 3.0), x, i.ink.mix(i.shade, 0.35), i.ink.mix(i.shade, 0.35));
                let glow = i.trunk.mix(Color::hex(0xFF7A3C), 0.4);
                self.fill(&Shape::ellipse((50.0, 44.2), 9.0, 2.0), x, i.trunk, glow);
                for (p, w) in [([(42.6, 45.5), (41.8, 48.0), (42.6, 50.5)], 2.8), ([(57.4, 45.5), (58.2, 47.2), (57.8, 48.8)], 2.4)] {
                    self.stroke(&curve(p[0], p[1], p[2]), w, x, i.trunk);
                }
                self.stroke(&curve((26.5, 76.0), (27.5, 71.0), (30.5, 66.0)), 1.7, x, i.shade.alpha(0.6));
                self.stroke(&curve((73.8, 77.0), (73.0, 73.0), (71.0, 69.0)), 1.7, x, i.shade.alpha(0.6));
            }
            Kind::Berg => {
                // Caras del hielo.
                let snow = Color::WHITE.alpha(0.55);
                self.fill(&Shape::faceted(&[(23.5, 63.5), (34.4, 51.0), (33.0, 60.0), (26.0, 71.0)], 1.4), x, snow, snow);
                self.fill(&Shape::faceted(&[(61.0, 44.8), (72.0, 53.5), (76.8, 70.0), (68.5, 58.0)], 1.6), x, i.shade.alpha(0.42), i.shade.alpha(0.22));
                self.stroke(&[(24.5, 78.0), (28.5, 74.0)], 1.7, x, Color::WHITE.alpha(0.8));
            }
        }
        // Orilla mojada.
        self.stroke(&curve((21.0, 79.5), (50.0, 85.0), (79.0, 79.5)), 2.0, x, i.shade.alpha(0.25));
    }

    fn crest(&self, x: Xf) {
        let i = &self.inks;
        let (droop, perk) = (self.v(DROOP), self.v(PERK));
        let root = self.root();
        match self.b.kind {
            Kind::Dune => {
                let top = (56.5 + 1.5 * droop, 31.0 + 4.0 * droop - 1.5 * perk);
                self.stroke(&curve((root.0, root.1 + 2.0), (52.6, 38.0), top), if self.small { 6.0 } else { 5.0 }, x, i.trunk);
                let wide = if self.small { 11.0 } else { 8.6 };
                for (n, (a, l)) in [(-112.0f32, 25.0), (104.0, 23.5), (-62.0, 27.0), (62.0, 25.5), (-8.0, 23.0)].into_iter().enumerate() {
                    let a = (a * (1.0 - 0.16 * perk) + 6.0 * droop * a.signum()).to_radians();
                    let (s, k) = a.sin_cos();
                    let fall = 8.0 + 10.0 * droop - 5.0 * perk;
                    let end = (top.0 + s * l, top.1 - k * l * (1.0 - 0.35 * droop) + fall * (0.25 + s.abs()));
                    let mid = (top.0 + s * l * 0.52, top.1 - k * l * 0.66 - 5.0 + 6.0 * droop);
                    let c = i.crest[1].mix(i.crest[0], [0.25, 0.2, 0.7, 0.6, 1.0][n]);
                    self.fill(&Shape::leaf(top, mid, end, wide), x, c, c.mix(i.crest[1], 0.45));
                    if !self.small {
                        self.stroke(&curve(top, mid, ((end.0 + mid.0) / 2.0, (end.1 + mid.1) / 2.0)), 0.9, x, i.crest[1].alpha(0.55));
                    }
                }
                if !self.small {
                    for p in [(-2.6, 1.6), (2.4, 2.0)] {
                        self.dot((top.0 + p.0, top.1 + p.1), 2.5, x, i.trunk.mix(i.ink, 0.35));
                    }
                    if i.dawn > 0.05 {
                        let at = (top.0 - 7.0, top.1 - 3.0);
                        for n in 0..5 {
                            let (s, k) = (n as f32 / 5.0 * TAU).sin_cos();
                            self.dot((at.0 + 2.6 * s, at.1 - 2.6 * k), 2.3 * i.dawn, x, Color::hex(0xFF8FB4));
                        }
                        self.dot(at, 1.6 * i.dawn, x, Color::hex(0xFFE27A));
                    }
                }
                self.lamp((top.0 + 15.0, top.1 - 13.0), x);
            }
            Kind::Cone => {
                // Tres nubecitas que suben, se agrandan y se deshacen.
                let move_ = self.b.mood.loops() || self.b.lively;
                let t = if move_ && !self.b.still { self.b.t * (0.22 + 0.3 * self.v(HEAT)) } else { 0.0 };
                let big = 1.0 + 0.28 * perk - 0.35 * droop;
                for n in 0..3 {
                    let q = (0.24 + n as f32 / 3.0 + t).fract();
                    let a = ease(q * 5.0) * ease((1.0 - q) * 2.6);
                    let at = (50.0 + 7.0 * (q * 5.2 + n as f32).sin() + 5.0 * q, 40.0 - 32.0 * q);
                    let r = (4.6 + 6.0 * q) * big * if self.small { 1.25 } else { 1.0 };
                    let c = i.crest[1].mix(i.crest[0], 1.0 - q).alpha(a);
                    self.dot(at, r, x, c);
                    self.dot((at.0 - r * 0.75, at.1 + r * 0.3), r * 0.68, x, c);
                    self.dot((at.0 + r * 0.8, at.1 + r * 0.25), r * 0.6, x, c);
                }
                if i.night > 0.05 {
                    self.c.glow(x.then(self.base).at((50.0, 42.0)), 17.0 * self.k, i.trunk.alpha(0.6 * i.night));
                }
            }
            Kind::Berg => {
                let x = Xf::about(root, |x| x.turned(16.0 * droop).scaled(1.0 - 0.04 * perk, 1.0 + 0.10 * perk - 0.08 * droop)).then(x);
                let (cx, by) = root;
                self.stroke(&[(cx, by + 1.0), (cx, by - 6.0)], 4.0, x, i.trunk);
                for (w, top, bottom, c) in [(13.0, 24.0, 4.0, 0.0), (10.4, 31.0, 12.5, 0.45), (7.6, 37.0, 21.0, 0.9)] {
                    let tier = Shape::faceted(&[(cx, by - top), (cx + w, by - bottom), (cx, by - bottom + 2.0), (cx - w, by - bottom)], 3.0);
                    let c = i.crest[1].mix(i.crest[0], c);
                    self.fill(&tier, x, c.mix(i.crest[0], 0.4), c);
                    if !self.small {
                        let snow = Shape::faceted(&[(cx - 1.0, by - top + 1.5), (cx - 1.5, by - bottom - 5.0), (cx - w * 0.52, by - bottom - 3.2), (cx - w * 0.80, by - bottom - 1.6)], 1.5);
                        self.fill(&snow, x, Color::WHITE.alpha(0.92), i.body[1].mix(Color::WHITE, 0.6));
                    }
                }
                self.lamp((cx, by - 38.0), x);
            }
        }
    }
    /// Lucecita de la noche.
    fn lamp(&self, at: Pt, x: Xf) {
        let n = self.inks.night;
        if n > 0.05 {
            let c = Color::hex(0xFFE08A);
            self.c.glow(x.then(self.base).at(at), 12.0 * self.k, c.alpha(0.65 * n));
            self.dot(at, if self.small { 3.0 } else { 2.0 }, x, c.mix(Color::WHITE, 0.4).alpha(n));
        }
    }

    fn tide(&self, lift: f32) {
        let (i, t) = (&self.inks, self.b.t);
        let high = 1.3 + 0.12 * lift.abs().min(8.0);
        let top = |x: f32| 82.4 + high * ((x * 0.20) + t * 2.2).sin() + 0.5 * high * ((x * 0.43) - t * 1.6).sin();
        let n = 24;
        let mut p: Vec<Pt> = (0..=n).map(|i| {
            let q = i as f32 / n as f32;
            // En las puntas la ola se junta con el borde.
            let x = 8.0 + 84.0 * q;
            (x, 83.5 + (top(x) - 83.5) * (q * PI).sin().max(0.0).powf(0.4))
        }).collect();
        let edge = p.clone();
        p.extend((1..18).map(|i| { let a = i as f32 / 18.0 * PI; (50.0 + 42.0 * a.cos(), 83.5 + 11.5 * a.sin()) }));
        self.fill(&Shape(p), Xf::ID, i.sea[0], i.sea[1]);
        self.stroke(&edge[1..n], if self.small { 3.0 } else { 1.9 }, Xf::ID, i.foam);
        if !self.small {
            for (a, b, y) in [(24.0, 36.0, 88.0), (56.0, 74.0, 88.6), (42.0, 50.0, 91.4)] {
                let s = 1.6 * (t * 1.4 + y).sin();
                self.stroke(&[(a + s, y), (b + s, y)], 1.4, Xf::ID, i.foam.alpha(0.42));
            }
        }
    }

    fn face(&self, x: Xf) {
        let (b, i) = (self.b, &self.inks);
        let (gx, gy) = (b.gaze[0].value.clamp(-1.2, 1.2), b.gaze[1].value.clamp(-1.2, 1.2));
        let mid = match b.kind {
            Kind::Dune => (50.0, 64.5),
            Kind::Cone => (50.0, 68.0),
            Kind::Berg => (50.0, 65.0),
        };
        let x = Xf::ID.moved(mid.0 + gx * 4.6, mid.1 + gy * if gy > 0.0 { 2.6 } else { 4.2 }).then(x);
        let small = self.small;
        let size = self.v(EYE) * if small { 1.42 } else { 1.0 };
        let apart = if small { 12.5 } else { 11.8 };
        // Cerrados a mitad del cambio de ánimo y en cada parpadeo.
        let half = (b.swap.value * 2.0 - 1.0).abs().min(1.0);
        let wink = b.blink.map_or(1.0, |t| (t / BLINK * PI).cos().abs());
        let open = (half * wink).clamp(0.0, 1.0);
        let eye = if b.swap.value > 0.5 { b.mood.eye() } else { b.old.eye() };
        for side in [-1.0f32, 1.0] {
            // El ojo hacia el que mira se acerca al borde: da volumen.
            let at = (side * apart + gx * 0.6, 0.0);
            self.eye(eye, at, size, open, x, side);
            let on = self.v(BROW_ON);
            if on > 0.02 && !small {
                let a = self.v(BROW);
                // Al pensar, una más alta que la otra.
                let up = if b.mood == Mood::Thinking && side > 0.0 { 2.4 } else { 0.0 };
                let y = -10.4 * size.max(1.0) - up;
                let inner = (at.0 - side * 4.6, y + 2.6 * a);
                let outer = (at.0 + side * 4.6, y - 2.6 * a);
                self.stroke(&curve(inner, ((inner.0 + outer.0) / 2.0, (inner.1 + outer.1) / 2.0 - 0.9), outer), 2.3, x, i.ink.alpha(on.min(1.0)));
            }
            let blush = self.v(BLUSH).clamp(0.0, 1.0);
            if !small || blush > 0.7 {
                self.fill(&Shape::ellipse((side * (apart + 6.2), 7.4), 4.3, 2.7), x, i.cheek.alpha(0.55 * blush), i.cheek.alpha(0.55 * blush));
            }
        }
        self.mouth(x);
    }
    fn eye(&self, kind: Eye, at: Pt, s: f32, open: f32, x: Xf, side: f32) {
        let ink = self.inks.ink;
        let w = if self.small { 4.2 } else { 2.7 };
        match kind {
            Eye::Open => {
                let (rx, ry) = (4.1 * s, 5.7 * s * open);
                if ry < 1.3 {
                    return self.stroke(&[(at.0 - rx, at.1 + 1.0), (at.0 + rx, at.1 + 1.0)], w, x, ink);
                }
                self.fill(&Shape::ellipse(at, rx, ry), x, ink, ink);
                if open > 0.6 {
                    let g = &self.b.gaze;
                    let p = (at.0 - 1.3 * s + g[0].value * 0.7, at.1 - 2.0 * s + g[1].value * 0.7);
                    self.dot(p, if self.small { 1.9 } else { 1.55 * s }, x, Color::WHITE.alpha(0.95));
                    if !self.small {
                        self.dot((at.0 + 1.5 * s, at.1 + 2.2 * s), 0.8 * s, x, Color::WHITE.alpha(0.65));
                    }
                }
                // Párpado de enojo: corta el ojo por arriba con el color de la piel.
                let angry = (self.v(BROW) * self.v(BROW_ON)).clamp(0.0, 1.0);
                if angry > 0.05 {
                    let lid = [(at.0 - side * (rx + 1.5), at.1 - ry * (1.35 - 0.95 * angry)), (at.0 + side * (rx + 1.5), at.1 - ry * (1.6 - 0.45 * angry)), (at.0 + side * (rx + 1.5), at.1 - ry - 3.5), (at.0 - side * (rx + 1.5), at.1 - ry - 3.5)];
                    let skin = self.inks.body[0].mix(self.inks.body[1], 0.34);
                    self.fill(&Shape(lid.to_vec()), x, skin, skin);
                }
            }
            Eye::Joy | Eye::Shut => {
                let up = if kind == Eye::Joy { -5.2 } else { 4.4 } * s * open;
                let y = at.1 + if kind == Eye::Joy { 1.8 } else { 0.0 };
                self.stroke(&curve((at.0 - 4.5 * s, y), (at.0, y + up * 1.5), (at.0 + 4.5 * s, y)), w, x, ink);
            }
            Eye::Heart => {
                let beat = 1.0 + 0.09 * (self.b.t * 6.4).sin();
                let c = Color::hex(0xF0365E);
                let h = Shape::heart((0.0, 0.0), 6.3 * s * beat).map(Xf::ID.scaled(1.0, open.max(0.1)).moved(at.0, at.1));
                // Filo claro: el corazón también se distingue sobre el volcán.
                let rim = Shape::heart((0.0, 0.0), 7.7 * s * beat).map(Xf::ID.scaled(1.0, open.max(0.1)).moved(at.0, at.1));
                self.fill(&rim, x, Color::WHITE.alpha(0.9), Color::WHITE.alpha(0.9));
                self.fill(&h, x, c.mix(Color::WHITE, 0.12), c);
                if !self.small && open > 0.6 {
                    self.dot((at.0 - 2.6 * s, at.1 - 2.4 * s), 1.3 * s, x, Color::WHITE.alpha(0.85));
                }
            }
            Eye::Spiral => {
                let turn = -self.b.t * 5.0 * side;
                let p: Vec<Pt> = (0..=26).map(|i| { let q = i as f32 / 26.0; let (sn, cs) = (turn + q * TAU * 2.1).sin_cos(); let r = 5.8 * s * q; (at.0 + r * cs, at.1 + r * sn * open) }).collect();
                self.stroke(&p, if self.small { 2.4 } else { 1.8 }, x, ink);
            }
        }
    }
    fn mouth(&self, x: Xf) {
        let ink = self.inks.ink;
        let k = if self.small { 1.35 } else { 1.0 };
        let (w, bow, open) = (self.v(MOUTH_W) * k, self.v(MOUTH_C) * k, self.v(MOUTH_O).max(0.0) * k);
        let y = 7.2 * k.sqrt();
        let line = if self.small { 3.4 } else { 2.3 };
        if self.b.mood == Mood::Dizzy && self.b.swap.value > 0.5 {
            let p: Vec<Pt> = (0..=16).map(|i| { let q = i as f32 / 16.0; (-w + 2.0 * w * q, y + 1.3 * (q * TAU * 1.5 + self.b.t * 4.0).sin()) }).collect();
            return self.stroke(&p, line, x, ink);
        }
        if open < 0.12 {
            return self.stroke(&curve((-w, y - bow * 0.35), (0.0, y + bow * 1.5), (w, y - bow * 0.35)), line, x, ink);
        }
        if bow.abs() < 1.0 {
            // Boca redonda: sorpresa o sueño.
            let o = Shape::ellipse((0.0, y + 1.6), w, 4.6 * open);
            return self.fill(&o, x, ink, ink);
        }
        // Boca abierta: labio de arriba casi recto y el de abajo cae.
        let deep = bow * 0.8 + 5.2 * open;
        let lip = curve((-w, y - 1.4), (0.0, y + bow * 0.25 - 0.6), (w, y - 1.4));
        let low = |d: f32, w: f32| (0..=14).map(move |i| { let a = i as f32 / 14.0 * PI; (w * a.cos(), y - 1.4 + d * a.sin()) });
        let mouth: Vec<Pt> = lip.iter().copied().chain(low(deep, w)).collect();
        self.fill(&Shape(mouth.clone()), x, ink, ink);
        self.stroke(&mouth, 1.4, x, ink);
        if !self.small {
            // Lengua: el mismo fondo de la boca, más angosto.
            let t: Vec<Pt> = (0..=12).map(|i| { let a = i as f32 / 12.0 * PI; (w * 0.62 * a.cos(), y - 1.0 + deep * (0.62 + 0.30 * a.sin())) }).collect();
            let c = Color::hex(0xFF7F86);
            self.fill(&Shape(t), x, c, c);
        }
    }

    /// Lo que acompaña a cada ánimo.
    fn extras(&self, m: Mood, a: f32, body: Xf) {
        if a < 0.01 {
            return;
        }
        let (c, t, small) = (self.c, self.b.t, self.small);
        let up = |n: usize, every: f32, of: usize| (t / every + n as f32 / of as f32).fract();
        let id = Xf::ID;
        // Sobre la isla oscura y sobre la clara se ve igual de bien.
        let bright = Color::hex(0xFFC65C);
        match m {
            Mood::Dancing => {
                for n in 0..2 {
                    let q = up(n, 1.9, 2);
                    let side = if n == 0 { 1.0 } else { -1.0 };
                    let fade = a * ease(q * 5.0) * ease((1.0 - q) * 3.0);
                    let at = (50.0 + side * (33.0 + 6.0 * q) + 2.0 * (q * 9.0).sin(), 54.0 - 34.0 * q);
                    let k = if small { 1.5 } else { 1.0 };
                    let col = [Color::hex(0xFF8FB4), Color::hex(0x8FD6FF)][n].alpha(fade);
                    let x = id.scaled(k, k).turned(14.0 * (t * 4.0 + n as f32).sin()).moved(at.0, at.1);
                    self.fill(&Shape::ellipse((-2.4, 4.5), 3.4, 2.6), x, col, col);
                    self.stroke(&[(0.4, 4.0), (0.4, -6.0), (4.6, -4.0)], 1.8 * k, x, col);
                }
            }
            Mood::Thinking => {
                for n in 0..3 {
                    let pop = 0.55 + 0.45 * ((t * 3.4 - n as f32 * 0.9).sin() * 0.5 + 0.5);
                    let (at, r) = [((76.0, 36.0), 2.4), ((83.0, 27.0), 3.5), ((92.0, 15.0), 5.0)][n];
                    self.dot(at, r * if small { 1.5 } else { 1.0 } * (0.8 + 0.2 * pop), id, Color::hex(0xBFD4F2).alpha(a * pop));
                }
            }
            Mood::Typing => {
                // Tecladito flotando en la orilla: se encienden teclas distintas.
                let x = id.moved(50.0, 87.0 + 0.6 * (t * 2.2).sin());
                let (w, h) = if small { (24.0, 9.0) } else { (21.0, 8.0) };
                let case = Shape::faceted(&[(-w, -h), (w, -h), (w + 3.0, h), (-w - 3.0, h)], 4.0);
                self.fill(&case, x, Color::hex(0xF2F0F7).alpha(a), Color::hex(0xB9B6CC).alpha(a));
                let (rows, cols) = if small { (1, 4) } else { (2, 6) };
                let hit = (t * 8.0) as u32;
                for r in 0..rows {
                    for k in 0..cols {
                        let n = (r * cols + k) as u32;
                        let on = (rnd(hit, 3) * (rows * cols) as f32) as u32 == n || (rnd(hit, 9) * (rows * cols) as f32) as u32 == n;
                        let step = w * 1.7 / cols as f32;
                        let at = ((k as f32 - (cols as f32 - 1.0) / 2.0) * step, if rows == 1 { 0.0 } else { -3.2 + 6.2 * r as f32 });
                        let s = step * 0.36;
                        let key = Shape::faceted(&[(at.0 - s, at.1 - 1.9), (at.0 + s, at.1 - 1.9), (at.0 + s, at.1 + 1.9), (at.0 - s, at.1 + 1.9)], 1.2);
                        let col = if on { Color::hex(0x2FB6C9) } else { Color::hex(0x7C7894) }.alpha(a);
                        self.fill(&key, x, col, col);
                    }
                }
            }
            Mood::Surprised => {
                for (n, d) in [-28.0f32, 0.0, 28.0].into_iter().enumerate() {
                    let x = id.turned(d).moved(87.0, 40.0);
                    let far = 4.0 * (1.0 - a);
                    self.stroke(&[(0.0, -9.0 + far), (0.0, -15.0 - n as f32 % 2.0 * 2.0 + far)], if small { 4.0 } else { 2.6 }, x.moved(2.0, 0.0), bright.alpha(a));
                }
            }
            Mood::Sad => {
                let q = (t / 2.6).fract();
                let s = ease(q * 4.0) * a;
                let at = (63.5, 71.0 + 13.0 * ease((q - 0.25) / 0.6));
                let drop = Shape::smooth(&[(0.0, -5.2), (2.5, -0.6), (2.7, 2.0), (0.0, 4.0), (-2.7, 2.0), (-2.5, -0.6)]);
                let k = if small { 1.6 } else { 1.0 } * s;
                let fade = ease((1.0 - q) * 6.0);
                self.fill(&drop, id.scaled(k, k).moved(at.0, at.1).then(body), Color::hex(0xD6F4FF).alpha(fade), Color::hex(0x4FB4F0).alpha(fade));
            }
            Mood::Angry => {
                for n in 0..4 {
                    let side = if n % 2 == 0 { -1.0 } else { 1.0 };
                    let q = up(n, 1.1, 4);
                    let fade = a * ease(q * 6.0) * (1.0 - q);
                    let at = (50.0 + side * (34.0 + 12.0 * q), 54.0 - 16.0 * q);
                    let col = Color::hex(0xFFD9D0).alpha(fade);
                    self.dot(at, 3.0 + 3.6 * q, id, col);
                    self.dot((at.0 + side * 4.0, at.1 + 2.0), 2.2 + 2.0 * q, id, col);
                }
            }
            Mood::Dizzy => {
                for n in 0..3 {
                    let r = t * 2.8 + n as f32 / 3.0 * TAU;
                    let (s, k) = r.sin_cos();
                    // Las que pasan por detrás, más chicas y tenues.
                    let near = 0.62 + 0.38 * s;
                    let at = (50.0 + 39.0 * k, 45.0 + 7.0 * s);
                    let star: Vec<Pt> = (0..10).map(|i| { let (s, k) = (i as f32 / 10.0 * TAU - PI / 2.0).sin_cos(); let q = if i % 2 == 0 { 5.4 } else { 2.5 }; (q * k, q * s) }).collect();
                    let x = id.scaled(near, near).turned(r.to_degrees() * 0.6).moved(at.0, at.1);
                    self.fill(&Shape::faceted(&star, 0.8), x, bright.alpha(a * (0.45 + 0.55 * near)), bright.alpha(a * (0.45 + 0.55 * near)));
                }
            }
            Mood::InLove => {
                for n in 0..3 {
                    let q = up(n, 2.7, 3);
                    let side = [1.0f32, -1.0, 0.75][n];
                    let fade = a * ease(q * 5.0) * ease((1.0 - q) * 2.4);
                    let at = (50.0 + side * (33.0 + 6.0 * q) + 2.4 * (q * 8.0).sin(), 50.0 - 38.0 * q);
                    let k = (3.0 + 2.6 * q) * if small { 1.5 } else { 1.0 };
                    let col = Color::hex(0xFF6E8E).alpha(fade);
                    self.fill(&Shape::heart((0.0, 0.0), k), id.turned(12.0 * side).moved(at.0, at.1), col, col);
                }
            }
            Mood::Laughing => {
                for side in [-1.0f32, 1.0] {
                    let q = (t * 1.6 + if side > 0.0 { 0.5 } else { 0.0 }).fract();
                    let at = (50.0 + side * (22.0 + 13.0 * q), 59.0 - 9.0 * (q * PI).sin() + 6.0 * q * q);
                    self.dot(at, (2.4 - 0.9 * q) * if small { 1.5 } else { 1.0 }, id, Color::hex(0x8FDCFF).alpha(a * (1.0 - q * q)));
                }
            }
            Mood::Listening => {
                // La voz que le llega.
                for n in 0..2 {
                    let r = (7.0 + 6.0 * n as f32) * (0.8 + 0.2 * a);
                    let arc: Vec<Pt> = (-4..=4).map(|i| { let (s, k) = (i as f32 * 0.2).sin_cos(); (96.0 - r * k, 40.0 + r * s) }).collect();
                    self.stroke(&arc, if small { 4.0 } else { 2.6 }, id, Color::hex(0x8FD6FF).alpha(a * (1.0 - 0.3 * n as f32)));
                }
            }
            Mood::Asleep => {
                let live = self.b.lively && !self.b.still;
                for n in 0..if small { 1 } else { 3 } {
                    let q = if live { up(n, 4.2, 3) } else { [0.42, 0.68, 0.92][n] - 0.02 };
                    let fade = if live { ease(q * 5.0) * ease((1.0 - q) * 3.0) } else { 0.9 };
                    let s = (9.0 + 9.0 * q) * if small { 1.9 } else { 1.0 };
                    let at = if small { (86.0, 24.0) } else { (72.0 + 18.0 * q, 46.0 - 34.0 * q) };
                    let p = self.base.at(at);
                    let side = s * 2.0 * self.k;
                    c.text("z", Rect::centered_at(p.0, p.1, side, side), &Text::new(s * self.k, Color::hex(0xBFD0FF).alpha(a * fade)).weight(Weight::Bold).center());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_gfx::Gfx;

    /// Hace correr el tiempo como la app: duerme lo que pide `next_frame`. Devuelve los cuadros dibujados.
    fn run(b: &mut Buddy, secs: f32) -> usize {
        let (mut t, mut n) = (0.0, 0);
        while t < secs {
            let Some(d) = b.next_frame() else { break };
            let d = d.as_secs_f32();
            t += d;
            b.step(d);
            n += 1;
        }
        n
    }
    #[test]
    fn en_reposo_solo_parpadea() {
        let mut b = Buddy::default();
        run(&mut b, 2.0);
        let n = run(&mut b, 60.0);
        assert!((60..320).contains(&n), "{n} cuadros en un minuto");
        // Entre parpadeos, un solo salto de varios segundos.
        while b.blink.is_some() || b.moving() {
            b.step(0.016);
        }
        b.blink_in = 4.0;
        assert_eq!(b.next_frame(), Some(Duration::from_secs(4)));
    }
    #[test]
    fn dormido_y_quieto_no_piden_nada() {
        let mut b = Buddy::default();
        b.set(Mood::Asleep);
        run(&mut b, 10.0);
        assert_eq!(b.next_frame(), None);
        let mut q = Buddy::default();
        q.set_still(true);
        for m in Mood::ALL {
            q.set(m);
            q.step(0.016);
            assert_eq!(q.next_frame(), None, "{m:?}");
        }
        q.flash(Mood::Happy, 2.0);
        assert!(q.next_frame().unwrap() <= Duration::from_secs(2));
    }
    #[test]
    fn ritmo_segun_donde_se_ve() {
        for m in Mood::ALL.into_iter().filter(|m| m.loops()) {
            let mut b = Buddy::default();
            b.set(m);
            run(&mut b, 3.0);
            let n = run(&mut b, 10.0) as f32 / 10.0;
            assert!((13.0..19.0).contains(&n), "{m:?}: {n} por segundo compacta");
            b.set_lively(true);
            let n = run(&mut b, 10.0) as f32 / 10.0;
            assert!((28.0..34.0).contains(&n), "{m:?}: {n} por segundo abierta");
        }
    }
    #[test]
    fn lo_pasajero_vuelve() {
        let mut b = Buddy::default();
        b.set(Mood::Thinking);
        b.flash(Mood::Surprised, 1.0);
        b.flash(Mood::Laughing, 1.0);
        b.set(Mood::Dancing);
        assert_eq!(b.mood(), Mood::Laughing);
        b.step(1.1);
        assert_eq!(b.mood(), Mood::Dancing);
        for _ in 0..8 {
            b.poke();
        }
        assert_eq!(b.mood(), Mood::Angry);
        b.step(3.0);
        b.step(0.1);
        b.poke();
        assert_eq!(b.mood(), Mood::Surprised, "tras un rato se le olvida");
    }
    #[test]
    fn mira_solo_a_lo_que_se_mueve_de_verdad() {
        let mut b = Buddy::default();
        let r = Rect::new(0.0, 0.0, 72.0, 72.0);
        b.look(Some((500.0, 40.0)), r);
        let a = b.looking;
        b.look(Some((500.6, 40.3)), r);
        assert_eq!(a, b.looking);
        assert!(a.unwrap().0 > 0.9);
        run(&mut b, 1.0);
        assert!(b.gaze[0].value > 0.8);
        b.look(None, r);
        run(&mut b, 1.0);
        assert!(b.gaze[0].value.abs() < 0.05);
    }
    /// Ni un cambio brusco ni un cuadro lento sacan algo raro.
    #[test]
    fn aguanta_cambios_a_medias() {
        let g = Gfx::new_warp().unwrap();
        let mut b = Buddy::default();
        for i in 0..240u32 {
            b.set(Mood::ALL[(rnd(i, 1) * Mood::ALL.len() as f32) as usize]);
            b.set_hour(i as f32 * 0.7);
            b.step([0.0, 0.016, 0.4, 9.0][i as usize % 4]);
            assert!(b.pose.iter().chain(&b.gaze).chain([&b.tail]).all(|s| s.value.is_finite() && s.value.abs() < 200.0));
            if i % 16 == 0 {
                b.kind = Kind::ALL[i as usize / 16 % 3];
                g.render_to_pixels(30, 30, 1.0, |c| b.draw(c, c.bounds())).unwrap();
            }
        }
    }
}
