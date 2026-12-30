//! Portapapeles: tarjetas con lo copiado. Un clic lo vuelve a copiar.
use crate::{state::State, activity::kind_name, fmt, hub::HubCmd, views::text_tools, ui::{id, Cmd, Cx, FieldId, Look, RADIUS}};
use islet_core::{Action, ClipContent, ClipItem, Config};
use islet_gfx::{Icon, Rect, Weight};

const CARD: f32 = 92.0;
const GAP: f32 = 8.0;

pub fn height(s: &State) -> f32 {
    match s.clips.len() {
        _ if s.hub.tools.is_some() => text_tools::HEIGHT,
        0 => 176.0,
        1..=3 => 40.0 + CARD,
        4..=6 => 40.0 + 2.0 * CARD + GAP,
        _ => super::LIST_BODY,
    }
}

pub fn matches(c: &ClipItem, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    q.is_empty()
        || match &c.content {
            ClipContent::Text(t) | ClipContent::Link(t) => t.to_lowercase().contains(&q),
            ClipContent::Files(f) => f.iter().any(|p| p.to_string_lossy().to_lowercase().contains(&q)),
            ClipContent::Image(_) => "imagen".contains(&q),
        }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    if let Some(t) = &cx.s.hub.tools {
        return text_tools::draw(cx, r, t);
    }
    if !cx.s.config.clipboard_history {
        cx.empty(Rect { h: r.h - 40.0, ..r }, Icon::Clipboard, "El historial está apagado", "Actívalo para recuperar lo que copias. Vive solo en memoria y se borra al cerrar Islet.");
        let on = Config { clipboard_history: true, ..cx.s.config.clone() };
        let b = r.cut_bottom(36.0).centered(cx.button_width("Activar historial", None), 32.0);
        cx.button(id("c-activar", 0), b, "Activar historial", None, Look::Primary, Cmd::Act(Action::SetConfig(Box::new(on))));
        return;
    }
    if cx.s.clips.is_empty() {
        cx.empty(r, Icon::Clipboard, "Todavía no hay nada", "Lo que copies aparecerá aquí. Vive solo en memoria y se ignoran las contraseñas de tu gestor.");
        return;
    }
    let mut bar = r.cut_top(32.0);
    r.cut_top(8.0);
    cx.wipe_button(id("c-vaciar", 0), &mut bar, Cmd::Act(Action::ClearClips));
    bar.cut_right(2.0);
    let w = cx.button_width("Recorte", Some(Icon::Snip));
    cx.button(id("c-recorte", 0), bar.cut_right(w), "Recorte", Some(Icon::Snip), Look::Ghost, Cmd::Act(Action::Snip));
    bar.cut_right(8.0);
    cx.field(FieldId::Search, bar, Icon::Search, "Buscar en lo copiado");

    let q = cx.ui.text(FieldId::Search);
    // Los fijados van primero.
    let mut list: Vec<&ClipItem> = cx.s.clips.iter().filter(|c| matches(c, &q)).collect();
    list.sort_by_key(|c| !c.pinned);
    if list.is_empty() {
        cx.c.text("Nada coincide con la búsqueda", r, &cx.t(13.0, p.text2).center());
        return;
    }
    let rows = list.len().div_ceil(3);
    let content = rows as f32 * (CARD + GAP) - GAP;
    cx.scroll(id("clips", 0), r, content, false, |cx, body| {
        for (line, row) in list.chunks(3).zip(body.rows(rows, GAP)) {
            for (c, cell) in line.iter().zip(row.columns(3, GAP)) {
                card(cx, c, cell);
            }
        }
    });
}

fn card(cx: &mut Cx, item: &ClipItem, r: Rect) {
    let p = cx.p;
    let key = id("clip", item.id);
    let (pin, del, wand) = (key ^ 1, key ^ 2, key ^ 3);
    cx.hit(key, r, crate::ui::Kind::Button(Cmd::Act(Action::CopyClip(item.id))));
    cx.removable(key, Cmd::Act(Action::RemoveClip(item.id)));
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key).max(cx.heat(pin)).max(cx.heat(del)).max(cx.heat(wand));
    let c = cx.c;
    c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.8));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let mut k = r.inset(11.0);
    let mut foot = k.cut_bottom(15.0);
    let copied = cx.ui.copied.is_some_and(|(i, _)| i == item.id);
    let icon = match &item.content {
        ClipContent::Text(_) => Icon::Text,
        ClipContent::Link(_) => Icon::Link,
        ClipContent::Files(_) => Icon::File,
        ClipContent::Image(_) => Icon::Image,
    };
    let body = cx.t(12.0, p.text).lines(3).top();
    match &item.content {
        ClipContent::Text(t) => {
            // Sin sangrías ni renglones vacíos: en tres líneas cuentan más las palabras.
            let t = t.lines().map(str::trim).filter(|l| !l.is_empty()).take(8).collect::<Vec<_>>().join("\n");
            c.text(&t, k.offset(0.0, -2.0), &body);
        }
        ClipContent::Link(t) => {
            let clean = t.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
            let (host, path) = clean.split_once('/').unwrap_or((clean, ""));
            let mut k = k.offset(0.0, -2.0);
            c.text(host, k.cut_top(17.0), &cx.t(12.0, p.text).weight(Weight::Semibold));
            c.text(path.trim_end_matches('/'), k, &cx.t(11.5, p.text2).lines(2).top());
        }
        ClipContent::Files(f) => {
            let name = |i: usize| f.get(i).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut k = k.offset(0.0, -2.0);
            for i in 0..f.len().min(3) {
                let more = i == 2 && f.len() > 3;
                let s = if more { format!("y {} más", f.len() - 2) } else { name(i) };
                c.text(&s, k.cut_top(17.0), &cx.t(12.0, if more { p.text2 } else { p.text }));
            }
        }
        ClipContent::Image(i) => {
            let area = Rect::new(r.x + 5.0, r.y + 5.0, r.w - 10.0, k.h + 3.0);
            c.image(i, area, RADIUS - 5.0);
        }
    }
    let (fi, fc, ft) = if copied {
        (Icon::Check, p.accent, "Copiado".to_owned())
    } else {
        let age = cx.now.secs().saturating_sub(item.at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
        let what = if h > 0.5 { "Copiar".to_owned() } else { format!("{} · {}", kind_name(&item.content), fmt::ago(age)) };
        (icon, p.text3.mix(p.text2, h), what)
    };
    c.icon(fi, foot.cut_left(13.0), fc);
    foot.cut_left(6.0);
    c.text(&ft, foot, &cx.t(11.0, fc));
    // Herramientas, fijar y quitar, solo bajo el puntero (o si ya está fijado).
    let b = Rect::new(r.right() - 32.0, r.bottom() - 32.0, 28.0, 28.0);
    if h > 0.02 {
        cx.owner = Some(key);
        cx.icon_button(del, b, Icon::Trash, 14.0, p.text2.alpha(h), Cmd::Act(Action::RemoveClip(item.id)));
        cx.icon_button(pin, b.offset(-28.0, 0.0), if item.pinned { Icon::Pinned } else { Icon::Pin }, 14.0, if item.pinned { p.accent } else { p.text2 }.alpha(h), Cmd::Act(Action::PinClip(item.id)));
        if matches!(item.content, ClipContent::Text(_) | ClipContent::Link(_)) {
            cx.icon_button(wand, b.offset(-56.0, 0.0), Icon::Wand, 14.0, p.text2.alpha(h), HubCmd::Tools(Some(item.id)).into());
            cx.tip(wand, b.offset(-56.0, 0.0), "Herramientas y traducir");
        }
        cx.owner = None;
        cx.tip(del, b, "Borrar");
        cx.tip(pin, b.offset(-28.0, 0.0), if item.pinned { "Dejar de fijar" } else { "Fijar" });
    } else if item.pinned {
        c.icon(Icon::Pinned, b.centered(13.0, 13.0), p.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busqueda() {
        let (s, _) = crate::demo::state();
        let n = |q: &str| s.clips.iter().filter(|c| matches(c, q)).count();
        assert_eq!((n(""), n("FRESNOS"), n("presupuesto"), n("zzz")), (s.clips.len(), 1, 1, 0));
    }
}
