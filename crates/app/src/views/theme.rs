//! Apariencia: galería de temas, editor de los propios y personaje. La vista previa es la isla misma, que lo lleva puesto.
use crate::{app::copied_id, buddy, style::{seasons, Order, Own, Part}, theme::{self, Palette}, ui::{id, Cmd, Cx, FieldId, Kind, Look, Slide, RADIUS}};
use islet_core::{Pal, Theme, Wear};
use islet_gfx::{Color, Icon, Island, Rect, Weight};
use islet_look::{Material, Mood, Scene, Stage};

const TILE: f32 = 68.0;
const COLS: usize = 4;

/// Los de siempre, los de estación y los del usuario.
pub fn gallery(cx: &mut Cx, k: &mut Rect) {
    let style = cx.s.config.style.clone();
    let classic = cx.s.looks.worn(&style).is_none();
    for (t, b) in Theme::ALL.into_iter().zip(k.cut_top(TILE).columns(5, 6.0)) {
        let set = cx.set(|c| (c.theme, c.style.wear) = (t, Wear::Classic));
        let q = theme::palette(t);
        swatch(cx, id("tema", t as u64), b, theme::name(t), classic && cx.s.config.theme == t, set, &q, None);
    }
    k.cut_top(6.0);
    cx.title(k, "De estación");
    let all: Vec<Tile> = seasons().iter().map(|(name, o)| (id("estacion", o.id), o, style.wear == Wear::Season(name.clone()), Wear::Season(name.clone()))).collect();
    tiles(cx, k, 3, all);
    cx.title(k, "Tuyos");
    let own: Vec<_> = cx.s.looks.list().to_vec();
    if own.is_empty() {
        cx.note(k, "Elige dos colores y lo demás se ajusta para que todo se lea. «Nuevo» parte del tema que llevas puesto.");
    } else {
        tiles(cx, k, COLS, own.iter().map(|o| (id("mio", o.id), &**o, style.wear == Wear::Own(o.id), Wear::Own(o.id))).collect());
    }
    let mut row = vec![("Nuevo", Some(Icon::Plus), Look::Soft, Cmd::Style(Order::New)), ("Pegar tema", Some(Icon::Clipboard), Look::Ghost, Cmd::Style(Order::Paste))];
    if let Wear::Own(n) = style.wear {
        if cx.s.looks.own(n).is_some() {
            row.insert(0, ("Editar", Some(Icon::Palette), Look::Soft, Cmd::Style(Order::Edit(n))));
        }
    }
    cx.buttons(k, "temas", row);
    if let Some(e) = cx.s.looks.refused.or(cx.s.looks.lost()) {
        warning(cx, k, e);
    }
    blocked(cx, k);
}
fn warning(cx: &mut Cx, k: &mut Rect, s: &str) {
    let r = k.cut_top(18.0);
    k.cut_top(6.0);
    cx.c.text(s, r.inset_xy(2.0, 0.0), &cx.t(11.5, cx.p.warn));
}
/// Por qué el vidrio elegido no se ve.
fn blocked(cx: &mut Cx, k: &mut Rect) {
    let glass = cx.s.looks.worn(&cx.s.config.style).is_some_and(|o| o.theme.material != Material::Solid);
    if let Some(b) = cx.s.looks.blocked.filter(|_| glass) {
        warning(cx, k, b.text());
    }
}

/// (identificador, tema, si se lleva puesto, y lo que se guarda al elegirlo)
type Tile<'a> = (u64, &'a Own, bool, Wear);
fn tiles(cx: &mut Cx, k: &mut Rect, cols: usize, list: Vec<Tile>) {
    for line in list.chunks(cols) {
        for ((key, o, on, wear), b) in line.iter().zip(k.cut_top(TILE).columns(cols, 6.0)) {
            let set = cx.set(|c| c.style.wear = wear.clone());
            swatch(cx, *key, b, &o.theme.name, *on, set, &(&o.palette).into(), Some(o));
        }
        k.cut_top(6.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn swatch(cx: &mut Cx, key: u64, r: Rect, name: &str, on: bool, cmd: Cmd, q: &Palette, own: Option<&Own>) {
    let p = cx.p;
    cx.button_hit(key, r, cmd);
    if cx.unseen(r) {
        return;
    }
    let on = cx.ui.anim(key ^ 1, on as u32 as f32, 0.25);
    let h = cx.heat(key);
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.8));
    cx.c.stroke_round(r.inset(0.8), RADIUS - 0.8, 1.6, p.accent.alpha(on));
    // Una isla en miniatura con los colores del tema.
    let w = (r.w - 20.0).clamp(54.0, 90.0);
    let i = cx.c.snap_rect(Rect::new(r.x + (r.w - w) / 2.0, r.y + 12.0, w, 24.0));
    let shape = Island::new(i, 12.0, 12.0, 0.0);
    cx.c.island_gradient(&shape, q.bg, q.bg2, 90.0);
    if q.aurora {
        cx.c.clip_island(&shape, |c| super::super::shell::aurora(c, i, 2.0, 0.9));
    }
    if let Some((s, o)) = own.and_then(|o| o.theme.scene.map(|s| (s, o))) {
        Stage::new(s).draw(cx.c, &shape, &o.palette);
    }
    cx.c.island_stroke(&shape, 1.0, if q.dark { Color::WHITE.alpha(0.16) } else { q.edge });
    cx.c.circle((i.x + 12.0, i.y + 12.0), 4.5, q.accent);
    cx.c.fill_round(Rect::new(i.x + 21.0, i.y + 10.0, i.w - 32.0, 4.0), 2.0, q.text.alpha(0.85));
    let label = Rect::new(r.x + 5.0, r.y + 43.0, r.w - 10.0, 18.0);
    cx.c.text(name, label, &cx.t(12.0, p.text2.mix(p.text, on.max(h))).weight(if on > 0.5 { Weight::Semibold } else { Weight::Regular }).center());
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
}

/// Editor del tema puesto. Todo se aplica y se guarda al momento.
pub fn editor(cx: &mut Cx, k: &mut Rect) {
    let Some((d, o)) = cx.s.looks.edited().map(|(d, o)| (d.clone(), o.clone())) else { return };
    let t = &o.theme;
    let style = |o| Cmd::Style(o);
    let mut top = k.cut_top(30.0);
    k.cut_top(8.0);
    let w = cx.button_width("Temas", Some(Icon::Left));
    cx.button(id("editor-listo", 0), top.cut_left(w), "Temas", Some(Icon::Left), Look::Soft, style(Order::Done));
    cx.confirm(id("editor-borrar", o.id), &mut top, ("Borrar", "¿Borrar?"), Some(Icon::Trash), style(Order::Remove(o.id)));
    let copied = cx.ui.copied.is_some_and(|c| c.0 == copied_id(o.id));
    let w = cx.button_width("Copiado", Some(Icon::Link));
    cx.button(id("editor-copiar", 0), top.cut_right(w), if copied { "Copiado" } else { "Copiar" }, Some(if copied { Icon::Check } else { Icon::Link }), Look::Ghost, style(Order::Copy(o.id)));
    if cx.s.looks.touched() {
        let w = cx.button_width("Deshacer", None);
        cx.button(id("editor-deshacer", 0), top.cut_right(w), "Deshacer", None, Look::Ghost, style(Order::Undo));
    }

    let mut line = k.cut_top(34.0);
    k.cut_top(8.0);
    let hex = line.cut_right(142.0);
    line.cut_right(8.0);
    cx.field(FieldId::ThemeName, line, Icon::Text, "Nombre del tema");
    cx.field(FieldId::ThemeColor, hex, Icon::Picker, "071821");

    let part = |p| (d.part == p, style(Order::Part(p)));
    let (a, b) = (part(Part::Back), part(Part::Accent));
    cx.segments("parte", k.cut_top(30.0), vec![("Fondo", a.0, a.1), ("Acento", b.0, b.1)]);
    k.cut_top(8.0);
    let area = k.cut_top(104.0);
    k.cut_top(8.0);
    let bar = k.cut_top(28.0);
    k.cut_top(4.0);
    let (key, hue) = (id("color", 0), id("tono", 0));
    cx.hit(key, area, Kind::Area(area));
    cx.hit(hue, bar, Kind::Slider(Slide::Hue, bar));
    if !cx.unseen(Rect { h: area.h + 40.0, ..area }) {
        d.picker.draw(cx.c, area, bar.centered(bar.w, 14.0));
        cx.focus_ring(key, area, 10.0);
        cx.focus_ring(hue, bar.centered(bar.w, 18.0), 9.0);
    }
    cx.note(k, "La isla ya lo lleva puesto. Si un texto no se leyera, su tono se ajusta solo.");

    cx.title(k, "Escena, con la isla abierta");
    let mut list = vec![("Ninguna", None, t.scene.is_none(), style(Order::Scene(None)))];
    list.extend(Scene::ALL.map(|s| (s.name(), None, t.scene == Some(s), style(Order::Scene(Some(s))))));
    cx.chips(k, "escena", list);
    cx.title(k, "Fondo");
    let r = k.cut_top(30.0);
    k.cut_top(6.0);
    cx.segments("vidrio", r, Material::ALL.map(|m| (m.name(), t.material == m, style(Order::Material(m)))).into());
    cx.note(k, match (t.material, t.scene) {
        (Material::Solid, _) => "Los otros dos dejan ver lo que hay detrás y gastan más; Líquido es el que más consume. Elegirlos quita la escena.",
        (Material::Frost, _) => "Gasta más que el sólido con la isla abierta; cerrada y quieta, se apaga. Líquido consume más todavía.",
        (Material::Liquid, _) => "Consume más: es para cuando la batería no te preocupa. Con la isla cerrada y quieta, se apaga.",
    });
    blocked(cx, k);
    cx.note(k, "«Copiar» deja en el portapapeles una línea con el nombre y los dos colores, nada más, para pegarla en otro Islet.");
}

pub fn companion(cx: &mut Cx, k: &mut Rect) {
    let style = cx.s.config.style.clone();
    let on = cx.set(|c| c.style.buddy ^= true);
    cx.switch(k, id("personaje", 0), "Personaje", if style.buddy { "Vive en la isla y reacciona a lo que pasa" } else { "Una islita con cara que te acompaña" }, style.buddy, on);
    if !style.buddy {
        return;
    }
    let p = cx.p;
    for (pal, r) in Pal::ALL.into_iter().zip(k.cut_top(TILE).columns(3, 6.0)) {
        let key = id("quien", pal as u64);
        cx.button_hit(key, r, cx.set(|c| c.style.pal = pal));
        if cx.unseen(r) {
            continue;
        }
        let (h, v) = (cx.heat(key), cx.ui.anim(key ^ 1, (style.pal == pal) as u32 as f32, 0.25));
        cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.8));
        cx.c.stroke_round(r.inset(0.8), RADIUS - 0.8, 1.6, p.accent.alpha(v));
        // Un retrato: el que se mueve es el de la isla.
        let mut who = islet_look::Buddy::new(buddy::kind(pal));
        who.set_still(true);
        who.set(if h > 0.5 { Mood::Happy } else { Mood::Calm });
        who.step(0.0);
        who.draw(cx.c, Rect::new(r.x, r.y + 4.0, r.w, 42.0));
        cx.c.text(buddy::kind(pal).name(), Rect::new(r.x, r.y + 46.0, r.w, 17.0), &cx.t(12.0, p.text2.mix(p.text, v.max(h))).weight(if v > 0.5 { Weight::Semibold } else { Weight::Regular }).center());
        cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    }
    k.cut_top(6.0);
}
