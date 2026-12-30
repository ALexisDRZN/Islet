//! La primera vez: tres gestos y qué pasa con los datos.
use crate::{state::State, ui::{id, Cmd, Cx, Look, RADIUS}, views::{View, PRIVACY, PRIVACY_NET}};
use islet_gfx::{Icon, Rect, Weight};

const CARD: f32 = 76.0;
const PRIVATE: f32 = 146.0;

pub fn height(_: &State) -> f32 {
    34.0 + 10.0 + CARD + 8.0 + PRIVATE
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let mut head = r.cut_top(34.0);
    r.cut_top(10.0);
    let w = cx.button_width("Entendido", None) + 8.0;
    cx.button(id("hola-si", 0), head.cut_right(w).centered(w, 32.0), "Entendido", None, Look::Primary, Cmd::Welcomed(View::Home));
    head.cut_right(4.0);
    let w = cx.button_width("Ver ajustes", None);
    cx.button(id("hola-ajustes", 0), head.cut_right(w).centered(w, 32.0), "Ver ajustes", None, Look::Ghost, Cmd::Welcomed(View::Settings));
    head.cut_left(2.0);
    cx.c.text("Hola, soy Islet", head, &cx.t(20.0, p.text).weight(Weight::Semibold));
    let tips = [
        (Icon::Pointer, "Acerca el puntero", "Me abro sola, y al salir me cierro."),
        (Icon::Convert, "Arrástrame archivos", "Los convierto o los guardo a la mano."),
        (Icon::More, "Busca en «Más»", "Clima, sonido, tiempo y lo demás."),
    ];
    for ((icon, title, sub), b) in tips.into_iter().zip(r.cut_top(CARD).columns(3, 8.0)) {
        cx.card(b);
        let mut k = b.inset_xy(13.0, 10.0);
        let mut line = k.cut_top(20.0);
        cx.c.icon(icon, line.cut_left(17.0), p.accent);
        line.cut_left(8.0);
        cx.c.text(title, line, &cx.t(12.5, p.text).weight(Weight::Semibold));
        k.cut_top(3.0);
        cx.c.text(sub, k, &cx.t(12.0, p.text2).lines(2).top());
    }
    r.cut_top(8.0);
    privacy(cx, r.cut_top(PRIVATE));
}

/// La tarjeta de privacidad, también en Ajustes.
pub fn privacy(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    cx.c.fill_round(r, RADIUS, p.accent.alpha(0.08));
    let mut k = r.inset_xy(13.0, 11.0);
    let b = k.cut_left(30.0);
    cx.c.icon(Icon::Shield, Rect { h: 24.0, ..b }.offset(-2.0, 0.0), p.accent);
    k.cut_left(4.0);
    let t = cx.t(12.0, p.text).lines(5).top();
    let h = cx.c.measure(PRIVACY, k.w, &t).1;
    cx.c.text(PRIVACY, k.cut_top(h), &t);
    k.cut_top(5.0);
    cx.c.text(PRIVACY_NET, k, &cx.t(11.0, p.text2).lines(7).top());
}
