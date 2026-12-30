//! "Más": todas las secciones, cuáles tienen icono en la barra y el campo para buscar en internet.
use crate::{state::State, ui::{id, Cmd, Cx, FieldId, Look, RADIUS}, views::{View, SECTIONS}};
use islet_core::{config::BAR_MAX, Action};
use islet_gfx::{Icon, Rect, Weight};

const TILE: f32 = 52.0;
const GAP: f32 = 6.0;
const COLS: usize = 5;

/// Las secciones, la barra de comandos y Ajustes. Cada fila es de lo mismo: archivos, internet, el día y la PC.
fn tiles() -> Vec<View> {
    let mut v = SECTIONS.to_vec();
    v.insert(COLS * 3 - 1, View::Command);
    v.push(View::Settings);
    v
}
fn rows() -> usize {
    (SECTIONS.len() + 2).div_ceil(COLS)
}
pub fn height(_: &State) -> f32 {
    let n = rows() as f32;
    36.0 + 8.0 + n * TILE + (n - 1.0) * GAP + 6.0 + 18.0
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let mut line = r.cut_top(36.0);
    r.cut_top(8.0);
    if cx.s.config.offline {
        cx.c.fill_round(line, 11.0, p.fill);
        let on = cx.set(|c| c.offline = false);
        let w = cx.button_width("Permitir internet", None);
        line.cut_right(4.0);
        cx.button(id("mas-red", 0), line.cut_right(w).centered(w, 28.0), "Permitir internet", None, Look::Soft, on);
        line.cut_left(10.0);
        cx.c.icon(Icon::Offline, line.cut_left(16.0), p.text3);
        line.cut_left(8.0);
        cx.c.text("«Sin internet» está encendido: nada se conecta", line, &cx.t(12.5, p.text2));
    } else {
        let w = cx.button_width("Buscar", None) + 6.0;
        let go = line.cut_right(w);
        line.cut_right(8.0);
        cx.field(FieldId::Web, line, Icon::Globe, "Busca en internet o escribe una dirección");
        cx.button(id("mas-buscar", 0), go, "Buscar", None, Look::Soft, Cmd::Submit(FieldId::Web));
    }
    let foot = r.cut_bottom(18.0);
    r.cut_bottom(6.0);
    let all = tiles();
    for (line, row) in all.chunks(COLS).zip(r.rows(rows(), GAP)) {
        for (v, b) in line.iter().zip(row.columns(COLS, GAP)) {
            tile(cx, *v, b);
        }
    }
    let full = cx.ui.full.is_some();
    let n = cx.s.config.bar.len();
    let text = if full { format!("Ya hay {BAR_MAX} en la barra: quita una para poner otra.") } else { format!("El alfiler pone la sección en la barra · {n} de {BAR_MAX}") };
    cx.c.text(&text, foot, &cx.t(11.0, if full { p.warn } else { p.text3 }).center());
}

fn tile(cx: &mut Cx, v: View, r: Rect) {
    let p = cx.p;
    let page = v.page();
    let (key, pin) = (id("mas", v as u64), id("fijar", v as u64));
    let h = cx.heat(key);
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    cx.button_hit(key, r, if v == View::Command { Action::CommandBar.into() } else { Cmd::Go(v) });
    cx.c.icon(page.icon, Rect::new(r.x + 12.0, r.y + 9.0, 18.0, 18.0), p.text2.mix(p.text, h));
    if let Some(c) = super::super::shell::alert(cx, v) {
        cx.c.circle((r.x + 34.0, r.y + 12.0), 3.2, c);
    }
    // «Notificaciones» no cabe al tamaño de los demás.
    let (b, t) = (Rect::new(r.x + 12.0, r.y + 30.0, r.w - 18.0, 17.0), |n| cx.t(n, p.text).weight(Weight::Medium));
    let size = if cx.c.measure(page.label, 200.0, &t(12.5)).0 <= b.w { 12.5 } else { 11.5 };
    cx.c.text(page.label, b, &t(size));
    if v.tab().is_none() || v == View::Settings {
        return;
    }
    let on = v.tab().is_some_and(|t| cx.s.config.bar.contains(&t));
    let b = Rect::new(r.right() - 30.0, r.y + 2.0, 28.0, 28.0);
    cx.icon_button(pin, b, if on { Icon::Pinned } else { Icon::Pin }, 14.0, if on { p.accent } else { p.text3 }, Cmd::PinTab(v));
    cx.tip(pin, b, if on { "Quitar de la barra" } else { "Poner en la barra" });
}
