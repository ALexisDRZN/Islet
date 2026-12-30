//! El aviso de lo que sale de la PC (o abre el micrófono) antes de encenderlo, y piezas comunes de las vistas nuevas.
use crate::{app::Do, state_b::Module, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_gfx::{Icon, Rect, Weight};
use std::path::Path;

const LINES: u32 = 7;

fn text_height(cx: &Cx, w: f32, m: Module) -> f32 {
    cx.c.measure(m.privacy(), w, &cx.t(12.0, cx.p.text).lines(LINES).top()).1.ceil()
}
/// Alto del aviso en un ancho `w`.
fn height(cx: &Cx, w: f32, m: Module) -> f32 {
    12.0 + 22.0 + 6.0 + text_height(cx, w - 28.0, m) + 12.0 + 32.0 + 12.0
}
/// Qué es, con quién habla y qué recibe; abajo, «Encender». `leave`: también «Ahora no».
fn card(cx: &mut Cx, r: Rect, m: Module, leave: bool) {
    let p = cx.p;
    cx.c.fill_round(r, RADIUS, p.accent.alpha(0.08));
    let mut q = r.inset_xy(14.0, 12.0);
    let mut head = q.cut_top(22.0);
    cx.c.icon(m.icon(), head.cut_left(18.0), p.accent);
    head.cut_left(9.0);
    cx.c.text(m.title(), head, &cx.t(14.0, p.text).weight(Weight::Semibold));
    q.cut_top(6.0);
    let h = text_height(cx, q.w, m);
    cx.c.text(m.privacy(), q.cut_top(h), &cx.t(12.0, p.text).lines(LINES).top());
    let mut row = q.cut_bottom(32.0);
    let w = cx.button_width("Encender", None) + 10.0;
    cx.button(id("si", m as u64), row.cut_right(w), "Encender", None, Look::Primary, Cmd::Extra(Do::Allow(m)));
    if leave {
        row.cut_right(6.0);
        let w = cx.button_width("Ahora no", None);
        cx.button(id("no", m as u64), row.cut_right(w), "Ahora no", None, Look::Ghost, Cmd::Extra(Do::NotNow));
    }
    row.cut_right(10.0);
    // Cortado diría otra cosa; el texto de arriba ya lo dice entero.
    let t = cx.t(11.5, p.text3);
    if cx.c.measure(m.who(), 400.0, &t).0 <= row.w {
        cx.c.text(m.who(), row, &t);
    }
}
/// El aviso centrado, en una vista cuya función está apagada.
pub fn page(cx: &mut Cx, r: Rect, m: Module, leave: bool) {
    let h = height(cx, r.w, m).min(r.h);
    card(cx, r.centered(r.w, h), m, leave);
}
/// En Ajustes ocupa el lugar de la lista: así «Encender» nunca queda fuera de la vista.
pub fn ask(cx: &mut Cx, k: &mut Rect, m: Module) {
    let r = k.cut_top(height(cx, k.w, m));
    k.cut_top(6.0);
    card(cx, r, m, true);
}
/// Fila de Ajustes: apagarlo es inmediato; encenderlo enseña antes el aviso.
pub fn row(cx: &mut Cx, k: &mut Rect, m: Module) {
    let on = m.on(&cx.s.config.tools);
    cx.switch(k, id("modulo", m as u64), m.title(), m.who(), on, Cmd::Extra(if on { Do::TurnOff(m) } else { Do::Consent(m) }));
}

/// Botón grande con icono y nombre.
pub fn big_tile(cx: &mut Cx, key: u64, r: Rect, icon: Icon, label: &str, cmd: Cmd) {
    let p = cx.p;
    cx.button_hit(key, r, cmd);
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key);
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let mut q = r.centered(r.w, 40.0);
    cx.c.icon(icon, q.cut_top(20.0).centered(19.0, 19.0), p.accent.mix(p.text, h * 0.4));
    q.cut_top(4.0);
    cx.c.text(label, q, &cx.t(12.0, p.text).weight(Weight::Medium).center());
}
/// "Videos\Islet": lo que cabe y se reconoce de una ruta.
pub fn path_text(p: &Path) -> String {
    let v: Vec<_> = p.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().trim_matches('\\').to_owned()).filter(|s| !s.is_empty()).collect();
    v.into_iter().rev().collect::<Vec<_>>().join("\\")
}
