//! Estante: accesos a archivos. Se sueltan aquí y se arrastran de aquí a cualquier ventana.
use crate::{state::State, fmt, ui::{id, Cmd, Cx, Kind, RADIUS}};
use islet_core::{Action, ShelfItem};
use islet_gfx::{Icon, Rect, Weight};

const COLS: usize = 5;
const GAP: f32 = 8.0;

/// Con más de dos filas se aprietan un poco para que la tercera asome.
fn tile_h(n: usize) -> f32 {
    if n > 2 * COLS { 95.0 } else { 100.0 }
}
pub fn height(s: &State) -> f32 {
    let t = tile_h(s.shelf.len());
    match s.shelf.len() {
        0 => 176.0,
        1..=COLS => 36.0 + t,
        n if n <= 2 * COLS => 36.0 + 2.0 * t + GAP,
        _ => super::LIST_BODY,
    }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let list = &cx.s.shelf;
    if list.is_empty() {
        cx.c.stroke_round(r, 18.0, 1.25, p.line);
        cx.empty(r, Icon::Shelf, "Tu estante está vacío", "Arrastra archivos hasta la isla para tenerlos a la mano y sácalos arrastrando a cualquier ventana.");
        return;
    }
    let mut bar = r.cut_top(28.0);
    r.cut_top(8.0);
    cx.wipe_button(id("e-vaciar", 0), &mut bar, Cmd::Act(Action::ClearShelf));
    bar.cut_left(2.0);
    let n = fmt::count(list.len(), "elemento", "elementos");
    let nt = cx.t(13.0, p.text).weight(Weight::Semibold);
    let nw = cx.c.measure(&n, 200.0, &nt).0;
    cx.c.text(&n, bar.cut_left(nw), &nt);
    bar.cut_left(8.0);
    cx.c.text("Clic para abrir, arrastra para sacar", bar, &cx.t(12.0, p.text3));

    let rows = list.len().div_ceil(COLS);
    cx.scroll(id("estante", 0), r, rows as f32 * (tile_h(list.len()) + GAP) - GAP, false, |cx, body| {
        for (line, row) in list.chunks(COLS).zip(body.rows(rows, GAP)) {
            for (item, cell) in line.iter().zip(row.columns(COLS, GAP)) {
                tile(cx, item, cell);
            }
        }
    });
}

/// Deja cortar el nombre antes de la extensión y tras los separadores: "Presentación.pptx" usa dos renglones.
fn breakable(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 8);
    let dot = name.rfind('.').unwrap_or(name.len());
    for (i, c) in name.char_indices() {
        if i == dot && i > 0 {
            s.push('\u{200B}');
        }
        s.push(c);
        if matches!(c, '_' | '-') {
            s.push('\u{200B}');
        }
    }
    s
}

fn tile(cx: &mut Cx, item: &ShelfItem, r: Rect) {
    let p = cx.p;
    let key = id("archivo", item.id);
    let (del, show, conv) = (key ^ 1, key ^ 2, key ^ 3);
    cx.hit(key, r, Kind::Drag(vec![item.path.clone()], Cmd::Act(Action::OpenShelf(item.id))));
    cx.removable(key, Cmd::Act(Action::RemoveShelf(item.id)));
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key).max(cx.heat(del)).max(cx.heat(show)).max(cx.heat(conv));
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.8));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let icon = Rect::new(r.x, r.y + 12.0, r.w, 42.0).centered(42.0, 42.0);
    match &item.icon {
        Some(i) => cx.c.image(i, icon, 0.0),
        None => cx.c.icon(if item.is_dir { Icon::Folder } else { Icon::File }, icon.inset(3.0), p.text2),
    }
    let t = cx.t(11.5, p.text).center().lines(2).top();
    cx.c.text(&breakable(&item.name), Rect::new(r.x + 7.0, r.y + 60.0, r.w - 14.0, 34.0), &t);
    if h > 0.02 {
        let b = Rect::new(r.right() - 28.0, r.y, 28.0, 28.0);
        cx.owner = Some(key);
        cx.icon_button(del, b, Icon::Close, 12.0, p.text2.alpha(h), Cmd::Act(Action::RemoveShelf(item.id)));
        cx.icon_button(show, Rect { x: r.x, ..b }, Icon::Reveal, 14.0, p.text2.alpha(h), Cmd::Act(Action::RevealShelf(item.id)));
        let c = Rect { x: r.x, y: r.y + 28.0, ..b };
        if !item.is_dir {
            cx.icon_button(conv, c, Icon::Convert, 14.0, p.text2.alpha(h), Cmd::Offer(vec![item.path.clone()]));
        }
        cx.owner = None;
        if !item.is_dir {
            cx.tip(conv, c, "Convertir");
        }
        cx.tip(del, b, "Quitar del estante");
        cx.tip(show, Rect { x: r.x, ..b }, "Mostrar en su carpeta");
    }
}
