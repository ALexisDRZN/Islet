//! Nota y pendientes.
use crate::{model::{Action, Kind, Size}, ui::{Cmd, Cx, Field}};
use islet_gfx::{Canvas, Icon, Rect, Text, Weight};

pub fn note(c: &Canvas, x: &mut Cx, mut r: Rect) {
    let notes = &x.d.notes;
    let at = x.o.note.and_then(|id| notes.iter().position(|n| n.id == id)).unwrap_or(0);
    let writing = x.live.edit.as_ref().is_some_and(|e| e.field == Field::Note);
    let new = x.live.edit.as_ref().is_some_and(|e| e.field == Field::Note && e.note.is_none());
    if x.size != Size::S {
        let head = Rect::new(r.x, r.y - 4.0, r.w, 24.0);
        let y = head.center().1;
        let count = notes.len();
        let title = if new { "Nota nueva".into() } else if count > 1 { format!("Nota {} de {count}", at + 1) } else { "Nota".into() };
        c.text(&title, Rect::new(head.x, head.y, 140.0, head.h), &x.label().color(x.p.accent));
        x.button(c, (r.right() - 12.0, y), 26.0, Icon::Plus, Cmd::NewNote, None);
        if count > 1 {
            x.button(c, (r.right() - 42.0, y), 26.0, Icon::Right, Cmd::Note(1), None);
            x.button(c, (r.right() - 70.0, y), 26.0, Icon::Left, Cmd::Note(-1), None);
        }
        r.cut_top(26.0);
    }
    let text = x.live.draft.as_ref().map(|d| d.1.clone()).unwrap_or_else(|| notes.get(at).map_or(String::new(), |n| n.text.clone()));
    let size = if x.size == Size::L { 14.0 } else { 13.0 };
    let r = Rect::new(r.x, r.y - 2.0, r.w, r.h + 6.0);
    let hint = if writing { "Escribe…" } else { "Haz clic para escribir una nota" };
    x.field(c, r, Field::Note, &text, hint, &Text::new(size, x.p.text));
}

pub fn todo(c: &Canvas, x: &mut Cx, r: Rect) {
    let list = &x.d.todos;
    let left = list.iter().filter(|t| !t.done).count();
    let adding = x.live.edit.as_ref().is_some_and(|e| e.field == Field::Todo);
    let head = Rect::new(r.x, r.y - 4.0, r.w, 24.0);
    c.text("Pendientes", Rect::new(head.x, head.y, 100.0, head.h), &x.label().color(x.p.accent));
    let small = x.size != Size::L;
    if small {
        x.button(c, (r.right() - 11.0, head.center().1), 26.0, Icon::Plus, Cmd::Edit(Field::Todo), None);
    }
    if x.size != Size::S {
        let t = match left {
            0 if list.is_empty() => String::new(),
            0 => "Todo hecho".into(),
            1 => "Falta 1".into(),
            n => format!("Faltan {n}"),
        };
        c.text(&t, Rect::new(head.x, head.y, head.w - if small { 34.0 } else { 0.0 }, head.h), &Text::new(12.0, x.p.text2).end());
    }
    let mut body = Rect::new(r.x, r.y + if small { 28.0 } else { 24.0 }, r.w, r.h - if small { 26.0 } else { 22.0 });
    let field = !small || adding;
    if field {
        let f = body.cut_bottom(30.0).offset(0.0, 2.0);
        body.cut_bottom(2.0);
        c.fill_round(f, 10.0, x.p.fill);
        if adding {
            c.stroke_round(f, 10.0, 1.0, x.p.accent);
        } else {
            c.icon(Icon::Plus, Rect::new(f.x + 8.0, f.center().1 - 8.0, 16.0, 16.0), x.p.text3);
        }
        let inset = if adding { 10.0 } else { 30.0 };
        x.field(c, Rect::new(f.x + inset, f.y, f.w - inset - 10.0, f.h), Field::Todo, "", if adding { "Nuevo pendiente" } else { "Agregar" }, &Text::new(12.0, x.p.text));
    }
    if list.is_empty() {
        if x.size == Size::L {
            return x.empty(c, body, Icon::Check, "Nada pendiente. Escribe abajo lo próximo.");
        }
        let text = if x.size == Size::S { "Nada pendiente" } else { "Nada pendiente. Agrega lo próximo con +." };
        return c.text(text, body, &Text::new(12.0, x.p.text2).center().lines(2));
    }
    let high = 28.0;
    let fit = (body.h / high).floor() as usize;
    // Lo hecho baja al final; con más de los que caben, la última fila dice cuántos faltan.
    let mut order: Vec<_> = list.iter().filter(|t| !t.done).chain(list.iter().filter(|t| t.done)).collect();
    let more = order.len().saturating_sub(fit);
    if more > 0 && x.size == Size::L {
        order.truncate(fit - 1);
    } else {
        order.truncate(fit);
    }
    let shown = order.len();
    for (i, t) in order.into_iter().enumerate() {
        let b = Rect::new(body.x, body.y + i as f32 * high, body.w, high);
        let o = (b.x + 9.0, b.center().1);
        let hot = x.hot(b);
        x.hit(b, Cmd::Act(Action::ToggleTodo(t.id)));
        if t.done {
            c.circle(o, 8.0, x.p.accent.alpha(0.75));
            c.icon(Icon::Check, Rect::centered_at(o.0, o.1, 12.0, 12.0), x.p.on_accent);
        } else {
            c.stroke_round(Rect::centered_at(o.0, o.1, 16.0, 16.0), 8.0, 1.6, if hot { x.p.accent } else { x.p.text3 });
        }
        let end = if hot { 26.0 } else { 0.0 };
        let s = Text::new(12.5, if t.done { x.p.text3 } else { x.p.text }).weight(if t.done { Weight::Regular } else { Weight::Medium });
        let line = Rect::new(b.x + 26.0, b.y, b.w - 26.0 - end, b.h);
        c.text(&t.text, line, &s);
        if t.done {
            let w = c.measure(&t.text, line.w, &s).0.min(line.w);
            c.fill_round(Rect::new(line.x, c.snap(b.center().1 + 1.0), w, 1.0), 0.0, x.p.text3);
        }
        if hot {
            x.button(c, (b.right() - 12.0, b.center().1), 22.0, Icon::Close, Cmd::Act(Action::RemoveTodo(t.id)), None);
        }
    }
    if more > 0 && x.size == Size::L {
        let b = Rect::new(body.x + 26.0, body.y + shown as f32 * high, body.w - 26.0, high);
        c.text(&format!("y {} más", more + 1), b, &Text::new(12.0, x.p.text2));
        x.hit(b, Cmd::Act(Action::Open(Kind::Todo)));
    }
}
