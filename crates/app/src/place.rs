//! Dónde va la isla en su pantalla. Geometría pura en píxeles lógicos, con el origen en la esquina del área útil.
use crate::shell::{CANVAS, COMPACT_H, HEADROOM, MAX_H, WIDTH};

/// Área útil de un monitor. `mid`: el centro del monitor entero, que con la barra de tareas a un lado no es el del área.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub w: f32,
    pub h: f32,
    pub mid: f32,
}
impl Default for Area {
    fn default() -> Self {
        Self { w: 1920.0, h: 1040.0, mid: 960.0 }
    }
}
/// Centro horizontal y borde de arriba de la compacta.
pub type Anchor = (f32, f32);

/// Aire con los bordes de la pantalla.
const AIR: f32 = 8.0;
/// Media isla compacta, la más angosta: ese centro nunca queda más cerca de un lado.
const HALF: f32 = 62.0 + AIR;
/// A esta distancia del centro de arriba, se pega a él.
const SNAP: f32 = 26.0;
/// Como muesca: soltarla más arriba que esto la pega al borde.
const STICK: f32 = 28.0;
/// Cuánto se puede correr el borde al abrirse para que quepa, sin dejar fuera a la compacta que estaba debajo del puntero.
const SHIFT: f32 = 150.0;
/// Lo que queda del lienzo bajo la isla cuando crece hacia arriba: su sombra.
const FOOT: f32 = 70.0;

/// Cómo se acomoda la isla dentro de su lienzo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Centro de la compacta, y entre qué límites debe caber.
    pub x: f32,
    pub lo: f32,
    pub hi: f32,
    /// Borde que no se mueve: el de arriba o, si crece hacia arriba, el de abajo. Compacta y abierta.
    pub pill: f32,
    pub edge: f32,
    pub up: bool,
    /// Pegada al borde de la pantalla, con orejas.
    pub notch: bool,
    /// Lo más alta que puede ser abierta.
    pub room: f32,
}
impl Frame {
    /// Borde de arriba de la compacta.
    pub fn top(&self) -> f32 {
        if self.up { self.pill - COMPACT_H } else { self.pill }
    }
}
impl Default for Frame {
    fn default() -> Self {
        let a = Area::default();
        frame(&a, 8.0, anchor(&a, 8.0, None), false).1
    }
}

/// (izquierda, derecha, arriba, abajo) de lo que puede recorrer el ancla.
fn range(a: &Area, margin: f32) -> (f32, f32, f32, f32) {
    let (x, y) = (HALF.min(a.w / 2.0), margin.min(AIR));
    (x, a.w - x, y, (a.h - COMPACT_H - AIR).max(y))
}
/// `saved`: fracción de lo que puede moverse. None = centrada arriba, a `margin` del borde.
pub fn anchor(a: &Area, margin: f32, saved: Option<(f32, f32)>) -> Anchor {
    let (l, r, t, b) = range(a, margin);
    match saved {
        Some((x, y)) => (l + (r - l) * x.clamp(0.0, 1.0), t + (b - t) * y.clamp(0.0, 1.0)),
        None => (a.mid.clamp(l, r), margin.min(b)),
    }
}
/// ¿El imán la llevaría al centro de arriba?
pub fn pulls(a: &Area, margin: f32, at: Anchor) -> bool {
    (at.0 - a.mid).abs() < SNAP && at.1 < margin + SNAP
}
/// Lo que hay que recordar al soltarla ahí. None = su sitio de siempre.
pub fn settle(a: &Area, margin: f32, at: Anchor) -> Option<(f32, f32)> {
    if pulls(a, margin, at) {
        return None;
    }
    let (l, r, t, b) = range(a, margin);
    let y = if margin < 1.0 && at.1 < STICK { 0.0 } else { at.1 };
    let part = |v: f32, lo: f32, hi: f32| if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
    Some((part(at.0, l, r), part(y, t, b)))
}
/// Esquina del lienzo en la pantalla y cómo se acomoda la isla en él. Abierta crece hacia donde hay sitio.
pub fn frame(a: &Area, margin: f32, at: Anchor, tucked: bool) -> ((f32, f32), Frame) {
    let (cx, y) = if tucked { (at.0, 0.0) } else { at };
    let half = WIDTH / 2.0 + AIR;
    let mid = if a.w < 2.0 * half { a.w / 2.0 } else { cx.clamp(half, a.w - half) };
    let ox = mid - CANVAS.0 / 2.0;
    let foot = y + COMPACT_H;
    let (below, above) = (a.h - AIR - y, foot - AIR);
    let up = !tucked && below < MAX_H && above > below;
    let (space, spare) = if up { (above, a.h - AIR - foot) } else { (below, y - AIR) };
    let shift = (MAX_H - space).clamp(0.0, spare.clamp(0.0, SHIFT));
    let (oy, pill, edge) = if up {
        let edge = CANVAS.1 - FOOT;
        (foot + shift - edge, edge - shift, edge)
    } else {
        let edge = HEADROOM.min(y - shift);
        (y - shift - edge, edge + shift, edge)
    };
    let notch = margin < 1.0 && y < 1.0 && !tucked;
    ((ox, oy), Frame { x: cx - ox, lo: AIR / 2.0 - ox, hi: a.w - AIR / 2.0 - ox, pill, edge, up, notch, room: (space + shift).min(MAX_H) })
}

#[cfg(test)]
mod tests {
    use super::*;
    const FULL: Area = Area { w: 1920.0, h: 1040.0, mid: 960.0 };

    #[test]
    fn por_defecto_sigue_donde_siempre() {
        for (margin, oy, edge) in [(8.0, 0.0, 8.0), (0.0, 0.0, 0.0), (40.0, 24.0, 16.0)] {
            let (o, f) = frame(&FULL, margin, anchor(&FULL, margin, None), false);
            assert_eq!((o, f.x, f.pill, f.edge, f.up, f.room), ((610.0, oy), 350.0, edge, edge, false, MAX_H));
            assert_eq!(f.notch, margin < 1.0);
        }
    }
    /// En cualquier sitio y en cualquier pantalla: la compacta y la abierta caben, y abrirse no la quita de debajo del puntero.
    #[test]
    fn siempre_cabe_y_se_alcanza() {
        for a in [FULL, Area { w: 1366.0, h: 728.0, mid: 683.0 }, Area { w: 840.0, h: 448.0, mid: 420.0 }, Area { w: 1080.0, h: 1880.0, mid: 540.0 }, Area { w: 1858.0, h: 1080.0, mid: 898.0 }, Area { w: 500.0, h: 320.0, mid: 250.0 }] {
            for i in 0..=20 {
                for j in 0..=20 {
                    for margin in [0.0, 8.0] {
                        let at = anchor(&a, margin, Some((i as f32 / 20.0, j as f32 / 20.0)));
                        let ((ox, oy), f) = frame(&a, margin, at, false);
                        let (x, top) = (ox + f.x, oy + f.top());
                        assert!((x - at.0).abs() < 0.01 && (top - at.1).abs() < 0.01, "{a:?} {at:?} {f:?}");
                        assert!(x >= 62.0 && x <= a.w - 62.0 && top >= 0.0 && top + COMPACT_H <= a.h, "{at:?}");
                        let (t, b) = if f.up { (oy + f.edge - f.room, oy + f.edge) } else { (oy + f.edge, oy + f.edge + f.room) };
                        assert!(t >= -0.01 && b <= a.h + 0.01, "{a:?} {at:?}: abierta de {t} a {b}");
                        assert!(f.edge >= 0.0 && f.edge + if f.up { 0.0 } else { f.room } <= CANVAS.1 && (!f.up || f.edge >= f.room));
                        // La vista más baja mide 188 con la barra.
                        let reach = if f.up { oy + f.edge - 188.0 <= at.1 } else { oy + f.edge + 188.0 >= at.1 + COMPACT_H };
                        assert!(reach || a.h < 400.0, "{a:?} {at:?} {f:?}");
                        assert!(f.room >= 370.0 || a.h < 420.0, "{a:?} {at:?}: {}", f.room);
                    }
                }
            }
        }
    }
    #[test]
    fn el_sitio_aguanta_otra_resolucion() {
        let at = (1700.0, 900.0);
        let saved = settle(&FULL, 8.0, at);
        let back = anchor(&FULL, 8.0, saved);
        assert!((back.0 - at.0).abs() < 0.01 && (back.1 - at.1).abs() < 0.01);
        let small = Area { w: 1024.0, h: 560.0, mid: 512.0 };
        let there = anchor(&small, 8.0, saved);
        assert!(there.0 < 1024.0 - 62.0 && there.1 < 560.0 - 36.0 && there.0 > 800.0);
        // Una esquina sigue siendo la misma esquina.
        let corner = settle(&FULL, 8.0, (5000.0, 5000.0));
        assert_eq!((corner, anchor(&small, 8.0, corner)), (Some((1.0, 1.0)), (1024.0 - 70.0, 560.0 - 44.0)));
    }
    #[test]
    fn iman_y_muesca() {
        assert_eq!(settle(&FULL, 8.0, (975.0, 20.0)), None);
        assert!(settle(&FULL, 8.0, (990.0, 20.0)).is_some() && settle(&FULL, 8.0, (960.0, 60.0)).is_some());
        // Como muesca, cerca del borde se pega a él; lejos, flota.
        let stuck = anchor(&FULL, 0.0, settle(&FULL, 0.0, (300.0, 20.0)));
        assert!((stuck.0 - 300.0).abs() < 0.01 && stuck.1 == 0.0 && frame(&FULL, 0.0, stuck, false).1.notch);
        let free = anchor(&FULL, 0.0, settle(&FULL, 0.0, (300.0, 200.0)));
        assert!(!frame(&FULL, 0.0, free, false).1.notch);
    }
    #[test]
    fn la_tira_va_pegada_arriba() {
        let (o, f) = frame(&FULL, 8.0, (1500.0, 700.0), true);
        assert_eq!((o.1, f.pill, f.up, f.notch, o.0 + f.x), (0.0, 0.0, false, false, 1500.0));
    }
}
