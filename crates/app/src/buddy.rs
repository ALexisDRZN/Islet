//! El personaje dentro de la app: su reloj, su ánimo según lo que ya se sabe y dónde se dibujó. No pregunta nada a Windows.
use crate::{activity::Notice, activity_b::Told, hub::activity::HubNotice, state::{End, State}, state_b::Ear};
use islet_core::{AgentStatus, Pal};
use islet_gfx::{Canvas, Rect};
use islet_look::{Buddy, Kind, Mood};
use islet_plan::Phase;

/// Un ánimo que se repite (pensar) se anima este rato y luego se queda quieto: un agente puede tardar horas.
const LOOP: f64 = 6.0;
const LOOP_OPEN: f64 = 30.0;
const LOOP_SAD: f64 = 8.0;
/// Sin que pase nada en este rato, se duerme.
pub const SLEEPY: f64 = 300.0;

pub fn kind(p: Pal) -> Kind {
    match p {
        Pal::Dune => Kind::Dune,
        Pal::Cone => Kind::Cone,
        Pal::Berg => Kind::Berg,
    }
}

pub struct Companion {
    who: Buddy,
    /// Hasta dónde vivió, y desde cuándo tiene este ánimo.
    at: f64,
    since: f64,
    /// Última vez que pasó algo.
    busy: f64,
    /// Dónde quedó en el último cuadro. None: no se ve.
    pub seen: Option<Rect>,
}
impl Default for Companion {
    fn default() -> Self {
        Self { who: Buddy::default(), at: 0.0, since: 0.0, busy: 0.0, seen: None }
    }
}

/// Lo que cuenta para el ánimo de fondo. `typing`: el usuario está escribiendo en la isla.
pub fn mood(s: &State, typing: bool, idle: f64) -> Mood {
    let low = s.battery.is_some_and(|b| b.percent <= 20 && !b.charging);
    match s.extra.voice.ear {
        Ear::Opening | Ear::Listening => Mood::Listening,
        Ear::Thinking => Mood::Thinking,
        _ if typing => Mood::Typing,
        _ if !s.hub.ringing.is_empty() => Mood::Surprised,
        _ if s.media.as_ref().is_some_and(|m| m.playing) => Mood::Dancing,
        _ if s.agents.iter().any(|a| a.status == AgentStatus::Working) || s.convert.active().next().is_some() => Mood::Thinking,
        _ if low => Mood::Sad,
        _ if idle >= SLEEPY => Mood::Asleep,
        _ => Mood::Calm,
    }
}

/// Cómo le cae un aviso, y por cuántos segundos.
pub fn reaction(n: &Notice, s: &State) -> Option<(Mood, f32)> {
    Some(match n {
        Notice::Converted(id) => match s.convert.job(*id).and_then(|j| j.end()) {
            Some(End::Good) => (Mood::Happy, 6.0),
            _ => (Mood::Sad, 6.0),
        },
        Notice::LowBattery | Notice::NoBrowser | Notice::Unsaved | Notice::Widgets(_) => (Mood::Sad, 5.0),
        Notice::Charging(true) => (Mood::Happy, 3.0),
        // Más que su aviso: al volver al reposo todavía se le nota.
        Notice::Extra(Told::Saved(_) | Told::Copied(_)) => (Mood::Happy, 8.0),
        Notice::Extra(Told::Trouble(..)) => (Mood::Sad, 6.0),
        Notice::Hub(n) => match n {
            HubNotice::Downloaded(_) => (Mood::Happy, 6.0),
            // Acabó de trabajar; volver a ello le espabila.
            HubNotice::Phase(to, _) => (if *to == Phase::Work { Mood::Surprised } else { Mood::Happy }, 6.0),
            HubNotice::JobDone(_) => (Mood::Happy, 4.0),
            HubNotice::Trouble(_) | HubNotice::LowDevice(_) | HubNotice::Missed { .. } => (Mood::Sad, 5.0),
            _ => return None,
        },
        _ => return None,
    })
}

impl Companion {
    /// Algo pasó: si dormía, despierta.
    pub fn stir(&mut self, t: f64) {
        self.busy = t;
    }
    pub fn idle(&self, t: f64) -> f64 {
        t - self.busy
    }
    #[cfg(test)]
    pub fn mood(&self) -> Mood {
        self.who.mood()
    }
    /// Lo pone al día antes de cambiarle algo: mientras nadie lo miraba no se le contó el tiempo.
    fn catch_up(&mut self, t: f64) {
        self.who.step((t - self.at).max(0.0) as f32);
        self.at = t;
    }
    pub fn flash(&mut self, m: Mood, secs: f32, t: f64) {
        self.catch_up(t);
        self.who.flash(m, secs);
        (self.since, self.busy) = (t, t);
    }
    pub fn poke(&mut self, t: f64) {
        self.catch_up(t);
        self.who.poke();
        (self.since, self.busy) = (t, t);
    }
    fn tired(&self, t: f64, open: bool) -> bool {
        // Bailar acompaña a la música, como las barras de siempre.
        let most = match self.who.mood() {
            Mood::Thinking if open => LOOP_OPEN,
            Mood::Thinking => LOOP,
            // Con poca batería sigue triste, pero no la gasta en moverse. Más que cualquier disgusto pasajero.
            Mood::Sad => LOOP_SAD,
            _ => return false,
        };
        t - self.since > most
    }
    /// En cada vuelta. true: hay que redibujar.
    pub fn live(&mut self, t: f64, now: Life) -> bool {
        self.who.kind = kind(now.pal);
        self.who.set_still(now.still);
        self.who.set_hour(now.hour);
        let was = self.who.mood();
        self.who.set(now.mood);
        if let Some(r) = self.seen {
            self.who.look(now.pointer, r);
        }
        if self.who.mood() != was {
            // El cambio se cuenta desde ahora, no desde la última vez que se le vio.
            (self.at, self.since) = (t, t);
        }
        if self.seen.is_none() || self.wait(t, now.open).is_none_or(|w| w > 0.002) {
            return false;
        }
        self.catch_up(t);
        true
    }
    /// Segundos hasta que toque dibujarlo otra vez. None: hasta que algo cambie, o no se ve.
    pub fn wait(&self, t: f64, open: bool) -> Option<f32> {
        self.seen?;
        if self.tired(t, open) {
            return None;
        }
        self.who.next_frame().map(|d| (d.as_secs_f64() - (t - self.at)).max(0.0) as f32)
    }
    pub fn draw(&mut self, c: &Canvas, r: Rect) {
        self.seen = Some(r);
        self.who.draw(c, r);
    }
    /// Solo imágenes: ya con ese ánimo.
    pub fn pose(&mut self, m: Mood, pal: Pal, hour: f32) {
        self.who = Buddy::new(kind(pal));
        self.who.set_still(true);
        self.who.set_hour(hour);
        self.who.set(m);
        self.who.step(0.0);
    }
}
/// Cómo está todo a su alrededor en esta vuelta.
pub struct Life {
    pub pal: Pal,
    pub mood: Mood,
    pub pointer: Option<(f32, f32)>,
    pub hour: f32,
    pub still: bool,
    pub open: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn life(mood: Mood) -> Life {
        Life { pal: Pal::Dune, mood, pointer: None, hour: 12.0, still: false, open: false }
    }
    /// Cuadros pedidos entre `from` y `to` si se despierta justo cuando lo pide.
    fn frames(b: &mut Companion, mood: Mood, from: f64, to: f64) -> usize {
        let (mut t, mut n) = (from, 0);
        while t < to {
            n += b.live(t, life(mood)) as usize;
            t += b.wait(t, false).map_or(to, |w| w.max(0.001) as f64);
        }
        n
    }
    #[test]
    fn quieto_solo_parpadea_y_dormido_nada() {
        let mut b = Companion::default();
        assert_eq!(b.wait(0.0, false), None, "sin verse no pide nada");
        b.seen = Some(Rect::new(0.0, 0.0, 24.0, 24.0));
        frames(&mut b, Mood::Calm, 0.0, 3.0);
        let n = frames(&mut b, Mood::Calm, 3.0, 63.0);
        // Unos quince parpadeos de una docena de cuadros.
        assert!((60..330).contains(&n), "{n}");
        frames(&mut b, Mood::Asleep, 63.0, 80.0);
        assert_eq!(frames(&mut b, Mood::Asleep, 80.0, 400.0), 0);
        let still = Life { still: true, ..life(Mood::Dancing) };
        b.live(400.0, still);
        assert_eq!(b.wait(400.0, false), None);
    }
    #[test]
    fn pensar_se_cansa_y_bailar_no() {
        let mut b = Companion { seen: Some(Rect::new(0.0, 0.0, 24.0, 24.0)), ..Default::default() };
        frames(&mut b, Mood::Thinking, 0.0, 8.0);
        assert_eq!(frames(&mut b, Mood::Thinking, 8.0, 600.0), 0);
        frames(&mut b, Mood::Sad, 600.0, 609.0);
        assert_eq!(frames(&mut b, Mood::Sad, 609.0, 1200.0), 0, "con poca batería");
        let n = frames(&mut b, Mood::Dancing, 1200.0, 1220.0);
        assert!((250..420).contains(&n), "{n}");
    }
    #[test]
    fn animo_segun_lo_que_pasa() {
        let (mut s, _) = demo::state();
        assert_eq!(mood(&s, false, 0.0), Mood::Dancing);
        assert_eq!(mood(&s, true, 0.0), Mood::Typing);
        s.extra.voice.ear = Ear::Listening;
        assert_eq!((mood(&s, true, 0.0), mood(&s, false, SLEEPY)), (Mood::Listening, Mood::Listening));
        s.extra.voice.ear = Ear::Idle;
        s.media = None;
        assert_eq!(mood(&s, false, 0.0), Mood::Thinking);
        s.agents.clear();
        assert_eq!((mood(&s, false, 0.0), mood(&s, false, SLEEPY)), (Mood::Calm, Mood::Asleep));
        if let Some(b) = &mut s.battery {
            b.percent = 12;
        }
        assert_eq!(mood(&s, false, SLEEPY), Mood::Sad);
        if let Some(b) = &mut s.battery {
            b.charging = true;
        }
        assert_eq!(mood(&s, false, 0.0), Mood::Calm);
    }
}
