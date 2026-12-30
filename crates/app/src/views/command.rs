//! Barra de comandos: se escribe, se elige con las flechas y se hace con Intro.
use crate::{hub::{state::Row, HubCmd}, state::State, ui::{id, Cmd, Cx, FieldId, RADIUS}};
use islet_gfx::{Icon, Rect, Weight};

/// Cuántas respuestas caben.
pub const ROWS: usize = 6;
const ROW: f32 = 42.0;
const GAP: f32 = 2.0;
const FIELD: f32 = 40.0;
const FOOT: f32 = 18.0;

/// Siempre lo mismo: que la isla no cambie de tamaño con cada letra.
pub fn height(_: &State) -> f32 {
    FIELD + 8.0 + ROWS as f32 * (ROW + GAP) - GAP + 6.0 + FOOT
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    cx.field(FieldId::Command, r.cut_top(FIELD), Icon::Search, "Programas, cuentas, «10 km a millas», «20 min té»…");
    r.cut_top(8.0);
    let foot = r.cut_bottom(FOOT);
    r.cut_bottom(6.0);
    let bar = &cx.s.hub.bar;
    let typed = cx.ui.text(FieldId::Command);
    if bar.rows.is_empty() {
        let (title, hint) = match (typed.trim(), bar.asked.is_some()) {
            ("", true) | (_, false) => ("Un momento…", "Leyendo los programas de esta PC."),
            (">", _) => ("Órdenes de consola", "Escribe la orden después de «>» y pulsa Intro. Se abre en una ventana aparte, sin permisos de administrador."),
            _ => ("Nada con ese nombre", "Prueba con menos letras, o con «>» para una orden de consola."),
        };
        cx.empty(r, if typed.trim() == ">" { Icon::Terminal } else { Icon::Search }, title, hint);
    }
    let at = cx.ui.anim(id("orden-elegida", 0), bar.at as f32, 0.12);
    if let Some(row) = bar.rows.get(bar.at) {
        let b = Rect::new(r.x, r.y + at * (ROW + GAP), r.w, ROW);
        cx.c.fill_round(b, 11.0, if row.shell { p.warn.alpha(0.12) } else { p.fill2.alpha(0.95) });
    }
    for (i, (row, b)) in bar.rows.iter().zip(r.rows(ROWS, GAP)).enumerate() {
        answer(cx, row, i, Rect { h: ROW, ..b });
    }
    let asks = cx.ui.asking.is_some();
    let text = if asks { "Pulsa Intro otra vez para confirmar" } else { "↑ ↓ elegir  ·  Intro abrir  ·  Esc cerrar  ·  > consola" };
    cx.c.text(text, foot, &cx.t(11.0, if asks { p.danger } else { p.text3 }).center());
}

fn answer(cx: &mut Cx, row: &Row, i: usize, r: Rect) {
    let p = cx.p;
    let key = id("orden-fila", i as u64);
    let on = cx.s.hub.bar.at == i;
    let asking = on && matches!(&row.cmd, Cmd::Ask(k, _) if cx.ui.asking.is_some_and(|a| a.0 == *k));
    // Una orden de consola no se lanza con un clic: solo con Intro.
    let h = if row.shell { 0.0 } else { cx.heat(key) };
    if !row.shell {
        cx.c.fill_round(r, 11.0, p.fill2.alpha(0.5 * h * !on as u32 as f32));
        cx.focus_ring(key, r.inset(2.5), RADIUS - 5.5);
        cx.button_hit(key, r, HubCmd::Pick(i).into());
    }
    let mut k = r.inset_xy(12.0, 0.0);
    let icon = k.cut_left(22.0).centered(22.0, 22.0);
    let color = if row.shell { p.warn } else if asking { p.danger } else { p.text2.mix(p.accent, on as u32 as f32) };
    match &row.image {
        Some(i) => cx.c.image(i, icon, 4.0),
        None => cx.c.icon(row.icon, icon.centered(17.0, 17.0), color),
    }
    k.cut_left(12.0);
    if on {
        let label = if asking { "Confirmar" } else { "Intro" };
        let w = cx.c.measure(label, 100.0, &cx.t(11.0, color).weight(Weight::Semibold)).0 + 14.0;
        let mut tag = k.cut_right(w);
        cx.tag(&mut tag, label, if row.shell { p.warn } else if asking { p.danger } else { p.text2 });
        k.cut_right(10.0);
    }
    let mut title = cx.t(13.0, p.text).weight(Weight::Medium);
    if row.shell || matches!(row.icon, Icon::Calculator) {
        title = title.tabular();
    }
    if row.detail.is_empty() {
        cx.c.text(&row.title, k, &title);
        return;
    }
    let mut two = k.centered(k.w, 33.0);
    cx.c.text(&row.title, two.cut_top(17.5), &title);
    cx.c.text(&row.detail, two, &cx.t(11.0, if row.shell { p.warn } else { p.text2 }));
}
