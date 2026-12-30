//! Widgets del escritorio: cuáles hay, agregar, acomodarlos, pausarlos y quitarlos.
use crate::{desk::Order, state::State, ui::{id, Cmd, Cx, Look}, widget_data::offered};
use islet_gfx::{Rect, Weight};
use islet_widgets::Kind;

const TILE: f32 = 38.0;
const GAP: f32 = 6.0;
const COLS: usize = 4;
const HEAD: f32 = 42.0;

pub fn height(s: &State) -> f32 {
    let rows = offered(s).len().div_ceil(COLS) as f32;
    HEAD + 12.0 + rows * (TILE + GAP) - GAP + 8.0 + 30.0
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let (d, on) = (&cx.s.desk, cx.s.config.style.widgets);
    let any = !d.placed.is_empty();
    let mut head = r.cut_top(HEAD);
    r.cut_top(12.0);
    let (label, look) = if d.editing { ("Listo", Look::Primary) } else { ("Editar", if any { Look::Primary } else { Look::Soft }) };
    let w = cx.button_width("Editar", None) + 8.0;
    cx.button(id("w-editar", 0), head.cut_right(w).centered(w, 32.0), label, None, look, Cmd::Desk(Order::Edit(!d.editing)));
    head.cut_right(8.0);
    if any {
        let (label, set) = (if on { "Pausar" } else { "Reanudar" }, cx.set(|c| c.style.widgets = !on));
        let w = cx.button_width("Reanudar", None);
        cx.button(id("w-pausa", 0), head.cut_right(w).centered(w, 32.0), label, None, if on { Look::Ghost } else { Look::Soft }, set);
        head.cut_right(8.0);
    }
    let names = d.placed.iter().map(|k| k.name()).collect::<Vec<_>>().join(", ");
    let (title, sub, color) = match (&d.failed, any, on) {
        (Some(e), ..) => ("Algo no salió bien", e.as_str(), p.warn),
        (_, false, _) => ("Tu escritorio, con lo tuyo a la vista", "Elige el primero: se coloca y luego lo arrastras", p.text2),
        (_, _, false) => ("En pausa: no se ven ni gastan nada", names.as_str(), p.text2),
        _ => ("En tu escritorio", names.as_str(), p.text2),
    };
    let mut two = head.centered(head.w, 36.0);
    cx.c.text(title, two.cut_top(19.0), &cx.t(13.5, p.text).weight(Weight::Semibold));
    cx.c.text(sub, two, &cx.t(12.0, color));

    let mut foot = r.cut_bottom(30.0);
    r.cut_bottom(8.0);
    if any {
        cx.confirm(id("w-quitar", 0), &mut foot, ("Quitar todos", "¿Quitar todos?"), None, Cmd::Desk(Order::Clear));
        foot.cut_right(8.0);
    }
    cx.c.text("Clic derecho en uno también abre la edición.", foot, &cx.t(11.0, p.text3));
    let kinds = offered(cx.s);
    for (line, row) in kinds.chunks(COLS).zip(r.rows(kinds.len().div_ceil(COLS), GAP)) {
        for (kind, b) in line.iter().zip(row.columns(COLS, GAP)) {
            tile(cx, *kind, b);
        }
    }
}

fn tile(cx: &mut Cx, kind: Kind, r: Rect) {
    let p = cx.p;
    let key = id("w-agregar", kind as u64);
    let h = cx.heat(key);
    let there = cx.s.desk.placed.contains(&kind);
    cx.c.fill_round(r, 12.0, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r.inset(2.5), 9.5);
    cx.button_hit(key, r, Cmd::Desk(Order::Add(kind)));
    let mut k = r.inset_xy(10.0, 0.0);
    cx.c.icon(kind.icon(), k.cut_left(17.0).centered(17.0, 17.0), if there { p.accent } else { p.text2.mix(p.text, h) });
    k.cut_left(8.0);
    cx.c.text(kind.name(), k, &cx.t(12.5, p.text).weight(Weight::Medium));
}
