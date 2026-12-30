//! Notas: la lista con su buscador, y la hoja donde se escribe. Todo se guarda solo.
use crate::{fmt, hub::HubCmd, state::State, ui::{id, Cmd, Cx, FieldId, Kind, Look, RADIUS}};
use islet_gfx::{Icon, Rect, Text, Weight};
use islet_plan::Note;

const ROW: f32 = 50.0;
const GAP: f32 = 6.0;
const EDITOR: f32 = 288.0;

pub fn height(s: &State) -> f32 {
    match s.hub.notes.len() {
        _ if s.hub.writing => EDITOR,
        0 => 196.0,
        n => (40.0 + n as f32 * (ROW + GAP) - GAP).clamp(150.0, super::LIST_BODY),
    }
}

pub fn draw(cx: &mut Cx, r: Rect) {
    if cx.s.hub.writing { write(cx, r) } else { list(cx, r) }
}

fn list(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let all = cx.s.hub.notes.clone();
    if all.is_empty() {
        let new = vec![("Escribir una nota", Some(Icon::Plus), Look::Primary, HubCmd::Write(None).into())];
        return cx.empty_with(r, Icon::Note, "Apunta algo antes de que se te vaya", "Se guarda solo mientras escribes y no sale de esta PC.", new);
    }
    let mut bar = r.cut_top(32.0);
    r.cut_top(8.0);
    let w = cx.button_width("Nueva", Some(Icon::Plus));
    cx.button(id("nota-nueva", 0), bar.cut_right(w), "Nueva", Some(Icon::Plus), Look::Primary, HubCmd::Write(None).into());
    bar.cut_right(8.0);
    cx.field(FieldId::Notes, bar, Icon::Search, "Buscar en las notas");
    let q = cx.ui.text(FieldId::Notes);
    let found = if q.trim().is_empty() { all.to_vec() } else { islet_plan::search(&all, &q) };
    if found.is_empty() {
        cx.c.text("Ninguna nota dice eso", r, &cx.t(13.0, p.text2).center());
        return;
    }
    cx.scroll(id("notas", 0), r, found.len() as f32 * (ROW + GAP) - GAP, false, |cx, body| {
        for (n, k) in found.iter().zip(body.rows(found.len(), GAP)) {
            row(cx, n, k);
        }
    });
}

/// Lo que sigue al título, en un renglón.
fn rest(n: &Note) -> String {
    let lines: Vec<&str> = n.text.lines().map(str::trim).filter(|l| !l.is_empty()).skip(1).take(4).collect();
    lines.join(" · ")
}
fn row(cx: &mut Cx, n: &Note, r: Rect) {
    let p = cx.p;
    let (key, del) = (id("nota", n.id), id("nota-borrar", n.id));
    let delete = Cmd::from(HubCmd::DeleteNote(n.id));
    cx.button_hit(key, r, HubCmd::Write(Some(n.id)).into());
    cx.removable(key, delete.clone());
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key).max(cx.heat(del));
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.7));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let mut k = r.inset_xy(13.0, 0.0);
    let end = k.cut_right(72.0);
    if h > 0.02 {
        let b = Rect::new(r.right() - 38.0, r.y, 30.0, r.h).centered(30.0, 30.0);
        cx.owner = Some(key);
        cx.icon_button(del, b, Icon::Trash, 14.0, p.text2.alpha(h), delete);
        cx.owner = None;
        cx.tip(del, b, "Borrar");
    }
    let mut line = k.centered(k.w, 34.0);
    if n.pinned {
        cx.c.icon(Icon::Pinned, end.offset(0.0, -8.5).centered(13.0, 13.0).offset(29.0, 0.0), p.accent.alpha(1.0 - h));
    }
    let age = cx.now.secs().saturating_sub(n.edited);
    cx.c.text(&fmt::ago(age), end.offset(0.0, if n.pinned { 9.0 } else { 0.0 }), &cx.t(11.0, p.text3.alpha(1.0 - h)).end());
    let title = n.title();
    cx.c.text(if title.is_empty() { "Nota sin texto" } else { title }, line.cut_top(17.5), &cx.t(13.0, p.text).weight(Weight::Medium));
    let rest = rest(n);
    cx.c.text(if rest.is_empty() { "Sin más texto" } else { &rest }, line, &cx.t(11.5, if rest.is_empty() { p.text3 } else { p.text2 }));
}

fn write(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let mut bar = r.cut_top(30.0);
    r.cut_top(8.0);
    let note = cx.ui.hub.editor.note;
    let saved = note.and_then(|id| cx.s.hub.notes.iter().find(|n| n.id == id));
    let w = cx.button_width("Notas", Some(Icon::Left));
    cx.button(id("nota-atras", 0), bar.cut_left(w).offset(-6.0, 0.0), "Notas", Some(Icon::Left), Look::Ghost, HubCmd::CloseNote.into());
    if let Some(n) = saved {
        let del = bar.cut_right(30.0);
        cx.icon_button(id("nota-borrar", 0), del, Icon::Trash, 15.0, p.text2, HubCmd::DeleteNote(n.id).into());
        cx.tip(id("nota-borrar", 0), del, "Borrar");
        let pin = bar.cut_right(30.0);
        let (icon, c, tip) = if n.pinned { (Icon::Pinned, p.accent, "Dejar de fijar") } else { (Icon::Pin, p.text2, "Fijar arriba") };
        cx.icon_button(id("nota-fijar", 0), pin, icon, 15.0, c, HubCmd::PinNote.into());
        cx.tip(id("nota-fijar", 0), pin, tip);
        bar.cut_right(8.0);
    }
    let state = match (cx.ui.hub.editor.changed.is_some(), saved) {
        (true, _) => "Guardando…".to_owned(),
        (_, Some(n)) => format!("Guardada {}", fmt::ago(cx.now.secs().saturating_sub(n.edited)).replace("ahora", "hace un momento")),
        _ => String::new(),
    };
    cx.c.text(&state, bar, &cx.t(11.0, p.text3).end());
    sheet(cx, r);
}

/// La hoja. El editor vive en `Ui`; aquí se le da la maqueta con la que contesta a clics y flechas.
fn sheet(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    let on = cx.ui.focus == Some(FieldId::Note);
    let v = cx.ui.anim(id("hoja", 0), on as u32 as f32, 0.18);
    cx.c.fill_round(r, RADIUS, p.fill);
    if v > 0.01 {
        cx.c.stroke_round(r.inset(0.6), RADIUS - 0.6, 1.2, p.accent.alpha(0.45 * v));
    }
    let view = r.inset_xy(4.0, 6.0);
    cx.hit(id("campo", FieldId::Note as u64), r, Kind::Field(FieldId::Note, r));
    let style: Text = cx.t(13.5, p.text);
    let text = cx.ui.hub.editor.text();
    let Some(page) = cx.c.page(&text, view.w - 24.0, &style) else { return };
    let (caret, (a, b)) = (cx.ui.hub.editor.caret(), cx.ui.hub.editor.selection());
    let (x, y) = page.caret(caret);
    let list = id("hoja-renglones", 0);
    let content = page.height() + 8.0;
    if std::mem::take(&mut cx.ui.hub.editor.reveal) {
        let max = (content - view.h).max(0.0);
        let s = cx.ui.scrolls.entry(list).or_insert_with(|| islet_core::Spring::new(0.0, 0.22, 1.0));
        let to = s.target.clamp((y + page.line() + 8.0 - view.h).max(0.0), y.max(0.0)).clamp(0.0, max);
        if (to - s.target).abs() > 0.5 {
            s.target = to;
            cx.ui.again = true;
        }
    }
    let shown = on && a == b && cx.caret_visible();
    let mut origin = (0.0, 0.0);
    cx.scroll(list, view, content, true, |cx, body| {
        let c = cx.c;
        origin = (body.x + 10.0, body.y + 4.0);
        for m in page.marks(a, b) {
            c.fill_round(m.offset(origin.0, origin.1), 3.0, p.accent.alpha(0.32));
        }
        c.draw_page(&page, origin, p.text);
        if text.is_empty() {
            c.text("Escribe aquí. El primer renglón es el título.", Rect::new(origin.0, origin.1, body.w - 24.0, page.line()), &style.color(p.text3));
        }
        if shown {
            c.fill_round(Rect::new(c.snap(origin.0 + x), origin.1 + y + 1.0, 1.6, page.line() - 2.0), 0.8, p.accent);
        }
    });
    cx.ui.hub.editor.origin = origin;
    cx.ui.hub.editor.laid_out(page);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumen_de_una_nota() {
        let n = |t: &str| Note { id: 1, text: t.into(), created: 0, edited: 0, pinned: false };
        assert_eq!(rest(&n("Compras\n\n  pan \nleche")), "pan · leche");
        assert_eq!((rest(&n("Solo título")), rest(&n(""))), (String::new(), String::new()));
    }
}
