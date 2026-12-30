//! Traducción de un texto: lo escrito aquí, o lo que llegó de una captura o del portapapeles. Cada texto es un envío.
use super::{capture::copied, consent};
use crate::{app::Do, state::State, state_b::Module, ui::{id, Cmd, Cx, FieldId, Look, RADIUS}};
use islet_gfx::{Icon, Rect, Weight};
use islet_online::translate::{language_name, size, LANGUAGES, LIMIT};

pub fn height(s: &State) -> f32 {
    let x = &s.extra.translation;
    match (s.config.tools.translate, s.config.offline) {
        (false, _) => 236.0,
        (_, true) => 190.0,
        _ if x.source.is_empty() && x.result.is_none() && x.waiting.is_none() => 210.0,
        _ => super::MAX_BODY,
    }
}

pub fn draw(cx: &mut Cx, r: Rect) {
    let t = &cx.s.config.tools;
    if !t.translate {
        return consent::page(cx, r, Module::Translate, false);
    }
    if cx.s.config.offline {
        return super::no_internet(cx, r, "Traducir envía el texto a un servicio: hay que permitirlo.");
    }
    cx.stack(id("traducir", 0), r, body);
}
fn body(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    let x = &cx.s.extra.translation;
    let text = if x.source.is_empty() { cx.ui.text(FieldId::Translate).trim().to_owned() } else { x.source.clone() };
    if x.source.is_empty() {
        cx.field(FieldId::Translate, k.cut_top(36.0), Icon::Translate, "Escribe o pega lo que quieras traducir");
    } else {
        let t = cx.t(12.5, p.text).lines(6).top();
        let h = cx.c.measure(&x.source, k.w - 26.0, &t).1.ceil();
        let r = k.cut_top(h + 20.0);
        cx.card(r);
        cx.c.text(&x.source, r.inset_xy(13.0, 9.0), &t);
    }
    k.cut_top(8.0);

    let n = size(&text);
    let much = n > LIMIT;
    let mut row = k.cut_top(32.0);
    k.cut_top(6.0);
    let w = cx.button_width("Traducir", None) + 12.0;
    if much {
        let w = cx.button_width("Usar solo el comienzo", None);
        cx.button(id("tr-cabe", 0), row.cut_right(w), "Usar solo el comienzo", None, Look::Primary, Cmd::Extra(Do::Fit));
    } else {
        cx.button(id("tr-si", 0), row.cut_right(w), "Traducir", None, if text.is_empty() { Look::Soft } else { Look::Primary }, Cmd::Submit(FieldId::Translate));
    }
    if !x.source.is_empty() {
        row.cut_right(6.0);
        let w = cx.button_width("Escribir otro", None);
        cx.button(id("tr-otro", 0), row.cut_right(w), "Escribir otro", None, Look::Ghost, Cmd::Extra(Do::ClearText));
    }
    row.cut_right(10.0);
    row.cut_left(2.0);
    let count = if much { format!("{n} de {LIMIT}: no cabe en un envío") } else { format!("{n} de {LIMIT}") };
    cx.c.text(&count, row, &cx.t(12.0, if much { p.warn } else { p.text3 }).tabular());

    result(cx, k);
    let now = cx.s.config.tools.translate_to.clone();
    cx.title(k, "Traducir al");
    let list = LANGUAGES.iter().map(|(code, name)| (*name, None, *code == now, cx.set(|c| c.tools.translate_to = (*code).into()))).collect();
    cx.chips(k, "idioma", list);
    cx.note(k, "Va a MyMemory, que guarda lo que recibe: no traduzcas nada privado. Un texto, un solo envío.");
}
fn result(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    let x = &cx.s.extra.translation;
    if x.waiting.is_some() {
        let r = k.cut_top(44.0);
        k.cut_top(8.0);
        cx.card(r);
        return cx.spinner(r.center(), 9.0);
    }
    match &x.result {
        None => {}
        Some(Err(e)) => {
            let r = k.cut_top(40.0);
            k.cut_top(8.0);
            cx.c.fill_round(r, RADIUS, p.warn.alpha(0.10));
            cx.c.text(e.message(), r.inset_xy(13.0, 0.0), &cx.t(12.5, p.warn).weight(Weight::Medium));
        }
        Some(Ok(d)) => {
            let t = cx.t(14.0, p.text).lines(14).top();
            let h = cx.c.measure(&d.text, k.w - 26.0, &t).1.ceil();
            let r = k.cut_top(h + 9.0 + 6.0 + 30.0 + 8.0);
            k.cut_top(8.0);
            cx.c.fill_round(r, RADIUS, p.accent.alpha(0.09));
            let mut q = r.inset_xy(13.0, 9.0);
            cx.c.text(&d.text, q.cut_top(h), &t);
            q.cut_top(6.0);
            let mut row = Rect { h: 30.0, ..q };
            let w = cx.button_width("Copiado", None);
            let label = if copied(cx, &d.text) { "Copiado" } else { "Copiar" };
            cx.button(id("tr-copiar", 0), row.cut_right(w).offset(5.0, 0.0), label, None, Look::Soft, Cmd::Extra(Do::Copy(d.text.clone())));
            cx.c.text(&format!("Del {} al {}", language_name(&d.from), language_name(&d.to)), row, &cx.t(11.5, p.text2));
        }
    }
}
