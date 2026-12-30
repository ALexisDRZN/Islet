//! El tema del usuario ya en marcha: paleta, escena y vidrio, y cuándo toca redibujar. `app` solo tiene que llamarlo.
use crate::{glass::paint, Blocked, Glass, Material, Palette, Permit, Presence, Stage, Theme};
use islet_gfx::{Canvas, Island};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

/// Cómo está la isla en esta vuelta.
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub open: bool,
    /// Moviéndose, o con el puntero encima.
    pub busy: bool,
    pub visible: bool,
    /// Sin animaciones.
    pub still: bool,
    /// Ahorrando batería: la escena se detiene. El vidrio lo decide `Permit`.
    pub saving: bool,
}

pub struct Look {
    palette: Palette,
    material: Material,
    stage: Option<Stage>,
    /// Desde el último cuadro de la escena.
    due: f32,
    now: Status,
    presence: Presence,
    glass: Option<Glass>,
    retry: Retry,
    blocked: Arc<Mutex<Option<Blocked>>>,
    permit: Option<Permit>,
    visual: HWND,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Look {
    /// `visual`: la ventana en la que dibuja `WindowTarget`. `wake`: despierta su hilo; puede llegar desde otro.
    /// Sin vidrio (o si Windows no lo admite) no crea nada del sistema.
    pub fn new(t: &Theme, visual: HWND, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let mut l = Self {
            palette: t.palette(),
            material: t.material,
            stage: None,
            due: 0.0,
            now: Status::default(),
            presence: Presence::default(),
            glass: None,
            retry: Retry::default(),
            blocked: Arc::default(),
            permit: None,
            visual,
            wake: Arc::new(wake),
        };
        l.equip(t);
        l
    }
    /// Otro tema sin soltar lo que siga sirviendo: ni la escena salta ni el vidrio parpadea mientras se arrastra un color.
    pub fn restyle(&mut self, t: &Theme) {
        (self.palette, self.material) = (t.palette(), t.material);
        self.equip(t);
    }
    fn equip(&mut self, t: &Theme) {
        if self.stage.as_ref().map(|s| s.scene) != t.scene {
            (self.stage, self.due) = (t.scene.map(Stage::new), 0.0);
        }
        self.retry = Retry::default();
        if self.palette.density >= 1.0 {
            (self.glass, self.permit, self.presence) = (None, None, Presence::default());
            self.blocked = Arc::default();
            return;
        }
        if self.glass.is_some() {
            return;
        }
        if !self.glaze() {
            self.unsupported();
        }
    }
    fn unsupported(&self) {
        *self.blocked.lock().unwrap_or_else(PoisonError::into_inner) = Some(Blocked::Unsupported);
    }
    /// Pone el vidrio desde cero. False: Windows no lo da.
    fn glaze(&mut self) -> bool {
        self.presence = Presence::default();
        self.permit = None;
        // Uno nuevo: el aviso del permiso anterior podría venir todavía en camino.
        self.blocked = Arc::default();
        self.glass = Glass::new(self.visual).ok();
        if self.glass.is_none() {
            return false;
        }
        let (last, wake) = (self.blocked.clone(), self.wake.clone());
        self.permit = Permit::start(move |b| {
            *last.lock().unwrap_or_else(PoisonError::into_inner) = b;
            wake();
        }).ok();
        true
    }
    pub fn palette(&self) -> &Palette {
        &self.palette
    }
    /// Para Ajustes: por qué el vidrio no se ve.
    pub fn blocked(&self) -> Option<Blocked> {
        *self.blocked.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// ¿Hay vidrio debajo? Entonces la sombra no debe quedar dentro de la silueta (`Canvas::erase_island`).
    pub fn glassy(&self) -> bool {
        self.presence.amount() > 0.0
    }
    /// En cada vuelta, con el tiempo **real** desde la anterior aunque se haya dormido. `true`: hay que redibujar.
    pub fn step(&mut self, dt: f32, now: Status) -> bool {
        if self.retry.step(dt, self.glass.is_some()) && !self.glaze() && !self.retry.lost() {
            self.unsupported();
        }
        let was = self.presence.amount();
        let allowed = self.glass.is_some() && now.visible && self.blocked().is_none();
        self.presence.step(dt, now.open || now.busy, allowed, now.still);
        self.now = now;
        self.due += dt;
        let mut redraw = self.presence.amount() != was || self.trailing();
        if self.scene_runs() {
            if let Some(s) = self.stage.as_mut().filter(|s| s.next_frame().is_some_and(|n| self.due + 0.002 >= n.as_secs_f32())) {
                s.step(self.due);
                redraw = true;
                self.due = 0.0;
            }
        } else {
            self.due = 0.0;
        }
        redraw
    }
    fn trailing(&self) -> bool {
        self.glass.as_ref().is_some_and(|g| !g.settled())
    }
    fn scene_runs(&self) -> bool {
        self.now.open && self.now.visible && !self.now.still && !self.now.saving
    }
    /// El fondo de la isla. `open`: 0 compacta, 1 abierta; la escena aparece con ella.
    pub fn fill(&self, c: &Canvas, i: &Island, open: f32) {
        paint(c, i, &self.palette, self.material, self.presence.amount());
        if let Some(s) = &self.stage {
            c.layer(open, |c| s.draw(c, i, &self.palette));
        }
    }
    /// Tras cada cuadro: lleva el vidrio a las siluetas dibujadas. `fade`: opacidad de toda la isla.
    pub fn follow(&mut self, shapes: &[Island], scale: f32, fade: f32) {
        let amount = self.presence.amount() * fade;
        if let Some(g) = &mut self.glass {
            // Si la tarjeta de video se reinició no se puede seguir: queda el tinte solo hasta poder ponerlo de nuevo.
            if g.update(shapes, scale, self.material, amount).is_err() {
                self.glass = None;
                if !self.retry.lost() {
                    self.unsupported();
                }
            }
        }
    }
    /// Cuánto se puede dormir. `None`: hasta que algo cambie.
    pub fn next(&self) -> Option<Duration> {
        let scene = self.stage.as_ref().filter(|_| self.scene_runs()).and_then(Stage::next_frame);
        let scene = scene.map(|n| n.saturating_sub(Duration::from_secs_f32(self.due)).max(Duration::from_millis(1)));
        let glass = self.trailing().then_some(Duration::from_millis(16));
        scene.into_iter().chain(self.presence.next()).chain(glass).chain(self.retry.next()).min()
    }
}

/// Cuándo volver a poner un vidrio que se perdió. Cada vez espera más y al final se rinde: otro tema empieza de cero.
#[derive(Default)]
struct Retry {
    tries: usize,
    left: Option<f32>,
    /// Segundos que lleva puesto el de ahora.
    good: f32,
}
impl Retry {
    const PAUSES: [f32; 5] = [0.5, 2.0, 5.0, 15.0, 60.0];
    /// Tras tanto sin fallar, el siguiente fallo es otra historia.
    const STEADY: f32 = 120.0;
    /// False: ya no se intenta más.
    fn lost(&mut self) -> bool {
        self.left = Self::PAUSES.get(self.tries).copied();
        (self.tries, self.good) = (self.tries + 1, 0.0);
        self.left.is_some()
    }
    /// true, una vez: toca intentarlo.
    fn step(&mut self, dt: f32, on: bool) -> bool {
        if on {
            self.good += dt;
            if self.good > Self::STEADY {
                self.tries = 0;
            }
        }
        if let Some(l) = &mut self.left {
            *l -= dt;
        }
        self.left.take_if(|l| *l <= 0.0).is_some()
    }
    fn next(&self) -> Option<Duration> {
        self.left.map(|l| Duration::from_secs_f32(l.max(0.001)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rgb, Scene};

    #[test]
    fn la_escena_solo_corre_abierta_y_a_15() {
        let t = Theme { scene: Some(Scene::Sea), ..Theme::new("x", Rgb::hex(0x0B1D2A), Rgb::hex(0x5BC8D8)) };
        let mut l = Look::new(&t, HWND::default(), || {});
        assert!(l.next().is_none() && !l.step(10.0, Status { visible: true, ..Status::default() }));
        let open = Status { open: true, visible: true, ..Status::default() };
        let n = (0..120).filter(|_| l.step(1.0 / 120.0, open)).count();
        assert!((13..=15).contains(&n), "{n}");
        assert!(l.next().is_some());
        for now in [Status { visible: false, ..open }, Status { still: true, ..open }, Status { saving: true, ..open }, Status { open: false, ..open }] {
            assert!(!l.step(1.0, now) && l.next().is_none(), "{now:?}");
        }
    }
    #[test]
    fn cambiar_de_color_no_reinicia_la_escena() {
        let t = Theme { scene: Some(Scene::Sea), ..Theme::new("x", Rgb::hex(0x0B1D2A), Rgb::hex(0x5BC8D8)) };
        let mut l = Look::new(&t, HWND::default(), || {});
        let open = Status { open: true, visible: true, ..Status::default() };
        l.step(1.0, open);
        l.step(0.03, open);
        let due = l.due;
        l.restyle(&Theme { accent: Rgb::hex(0xFF8040), ..t.clone() });
        assert!(l.due == due && l.stage.is_some());
        l.restyle(&Theme { scene: None, ..t });
        assert!(l.stage.is_none() && l.next().is_none() && l.blocked().is_none());
    }
    #[test]
    fn el_vidrio_perdido_se_vuelve_a_intentar_sin_insistir_siempre() {
        let mut r = Retry::default();
        assert!(r.next().is_none() && !r.step(100.0, false));
        for p in Retry::PAUSES {
            assert!(r.lost());
            assert_eq!(r.next(), Some(Duration::from_secs_f32(p)));
            assert!(!r.step(p * 0.5, false) && r.step(p * 0.6, false) && !r.step(p, false));
        }
        assert!(!r.lost() && r.next().is_none(), "se rinde");
        // Uno que aguantó un buen rato vuelve a empezar por la pausa corta.
        let mut r = Retry::default();
        r.lost();
        r.lost();
        r.step(5.0, false);
        r.step(Retry::STEADY + 1.0, true);
        r.lost();
        assert_eq!(r.next(), Some(Duration::from_secs_f32(Retry::PAUSES[0])));
    }
}
