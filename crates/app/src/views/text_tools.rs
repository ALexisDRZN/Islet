//! Herramientas de texto sobre algo copiado: se elige una, se ve cómo queda y se copia.
use crate::{app::Do, fmt, hub::{state::Tools, HubCmd}, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_gfx::{Icon, Rect};
use islet_watch::TextTool;

pub const HEIGHT: f32 = 336.0;
/// Lo que se dibuja de un texto largo; al copiar va entero.
const SHOWN: usize = 4000;

pub fn draw(cx: &mut Cx, mut r: Rect, t: &Tools) {
    let p = cx.p;
    let mut bar = r.cut_top(32.0);
    r.cut_top(8.0);
    let w = cx.button_width("Portapapeles", Some(Icon::Left));
    cx.button(id("texto-atras", 0), bar.cut_left(w).offset(-6.0, 0.0), "Portapapeles", Some(Icon::Left), Look::Ghost, HubCmd::Tools(None).into());
    if t.result.is_ok() {
        let label = if t.tool.is_some() { "Copiar resultado" } else { "Copiar" };
        let w = cx.button_width(label, Some(Icon::Check));
        cx.button(id("texto-copiar", 0), bar.cut_right(w), label, Some(Icon::Check), if t.tool.is_some() { Look::Primary } else { Look::Soft }, HubCmd::CopyResult.into());
        bar.cut_right(12.0);
        let n = &t.counts;
        let text = [fmt::count(n.characters, "carácter", "caracteres"), fmt::count(n.words, "palabra", "palabras"), fmt::count(n.lines, "renglón", "renglones")].join(" · ");
        cx.c.text(&text, bar, &cx.t(11.0, p.text2).tabular().end());
    }
    let mut list: Vec<_> = TextTool::ALL.map(|q| (q.name(), None, t.tool == Some(q), HubCmd::Tool(q).into())).into();
    // Se lleva lo que se ve; Traducir dice ahí mismo a quién se envía, o pide encenderse.
    if let Some(s) = t.result.as_ref().ok().filter(|s| !s.trim().is_empty()) {
        list.push(("Traducir", Some(Icon::Translate), false, Cmd::Extra(Do::Translate(s.clone()))));
    }
    cx.chips(&mut r, "texto", list);
    r.cut_top(2.0);
    cx.c.fill_round(r, RADIUS, p.fill);
    let text = match &t.result {
        Ok(s) if s.is_empty() => return cx.c.text("No queda nada de texto", r, &cx.t(12.5, p.text2).center()),
        Ok(s) => s,
        Err(m) => return cx.c.text(m, r.inset(16.0), &cx.t(12.5, p.warn).lines(3).center()),
    };
    let cut = text.char_indices().nth(SHOWN).map(|c| c.0);
    let shown = cut.map_or_else(|| text.clone(), |n| format!("{}…", &text[..n]));
    let Some(page) = cx.c.page(&shown, r.w - 30.0, &cx.t(12.5, p.text)) else { return };
    let color = p.text;
    cx.scroll(id("texto-resultado", t.tool.map_or(99, |t| t as u64)), r.inset_xy(4.0, 6.0), page.height() + 10.0, true, |cx, body| cx.c.draw_page(&page, (body.x + 11.0, body.y + 5.0), color));
}
