//! Lo que esta parte dibuja en la isla misma: avisos sobre la abierta, puntos de cámara y micrófono y su burbuja.
use super::activity::HubLive;
use crate::{activity::{self, Lead, Live}, shell::{compact_content, pill_size}, ui::{id, Cmd, Cx}, views::View};
use islet_gfx::{Color, Icon, Rect, Weight};

/// Aviso que flota junto al borde libre de la isla abierta, sin tocar la vista. Una alarma que suena va siempre.
pub fn toast(cx: &mut Cx, frame: Rect, up: bool, view: View) {
    let ringing = cx.s.hub.ringing.first().filter(|_| view != View::Timers).map(|a| Live::Hub(HubLive::Alarm(a.id)));
    let Some(live) = ringing.or_else(|| cx.ui.hub.toast.as_ref().map(|t| Live::Notice(t.0.clone()))) else { return };
    let (p, c) = (cx.p, cx.c);
    let q = activity::pill(&live, cx.s, cx.now, p);
    // Lo que avisaba ya no existe.
    if q.key == "reloj" {
        return;
    }
    let (w, h) = pill_size(c, &q, cx.s.config.extra_width);
    let y = if up { frame.y + 12.0 } else { frame.bottom() - 12.0 - h };
    let r = c.snap_rect(Rect::new(frame.x + (frame.w - w) / 2.0, y, w, h));
    c.shadow(r.offset(0.0, 3.0), h / 2.0, 16.0, Color::BLACK.alpha(if p.dark { 0.55 } else { 0.22 }));
    c.fill_round(r, h / 2.0, p.bg.mix(p.text, 0.09).alpha(1.0));
    c.stroke_round(r.inset(0.5), h / 2.0 - 0.5, 1.0, p.line);
    cx.button_hit(id("flotante", 0), r, q.go.clone().unwrap_or(Cmd::Go(q.view)));
    compact_content(cx, &q, r, f32::INFINITY, false);
}

/// Alguien usa la cámara (verde) o el micrófono (naranja). Cabe en el margen derecho de la compacta.
pub fn in_use(cx: &Cx, r: Rect) {
    let u = &cx.s.hub.using;
    let dots: Vec<Color> = [(!u.camera.is_empty(), cx.p.good), (!u.microphone.is_empty(), cx.p.warn)].into_iter().filter(|d| d.0).map(|d| d.1).collect();
    let top = r.center().1 - 3.5 * (dots.len().max(1) - 1) as f32;
    for (i, c) in dots.into_iter().enumerate() {
        cx.c.circle((r.right() - 7.5, top + 7.0 * i as f32), 2.3, c);
    }
}

pub fn bubble(cx: &Cx, l: &Lead, r: Rect) {
    let c = cx.c;
    match l {
        Lead::Dial(f, icon, col) => {
            c.arc(r.center(), 11.5, 0.0, 360.0, 2.6, col.alpha(0.22));
            c.arc(r.center(), 11.5, -90.0, (360.0 * f).max(1.0), 2.6, *col);
            c.icon(*icon, r.centered(14.0, 14.0), *col);
        }
        Lead::Call(time, col) => {
            c.icon(Icon::Phone, Rect::new(r.x, r.y + 5.5, r.w, 13.0).centered(13.0, 13.0), *col);
            c.text(time, Rect::new(r.x, r.y + 18.5, r.w, 11.0), &cx.t(9.0, *col).weight(Weight::Semibold).tabular().center());
        }
        _ => {}
    }
}
