//! Zonas para soltar: aparecen en cuanto hay archivos suspendidos sobre la isla.
use crate::{state::{files_name, State}, ui::{id, Cx, Kind, Zone}};
use islet_convert::Target;
use islet_gfx::{Icon, Rect, Weight};

/// Formatos con zona propia: soltar ahí convierte sin preguntar.
const DIRECT: usize = 4;

pub fn height(_: &State) -> f32 {
    172.0
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let offer = cx.s.convert.drag.clone().unwrap_or_default();
    let shelf = r.cut_right(178.0);
    r.cut_right(8.0);
    let p = cx.p;
    let name = files_name(&offer.files);

    // Convertir.
    let direct: Vec<Target> = offer.targets.iter().flatten().take(DIRECT).copied().collect();
    let inside = matches!(cx.ui.zone, Some(Zone::Convert | Zone::To(_)));
    let h = zone(cx, "z-convertir", Zone::Convert, r, inside, offer.hopeless());
    let mut k = r.inset_xy(16.0, 14.0);
    let mut head = k.cut_top(44.0);
    let b = head.cut_left(44.0);
    cx.c.fill_round(b, 14.0, p.accent.alpha(if offer.hopeless() { 0.05 } else { 0.13 + 0.10 * h }));
    let c = if offer.hopeless() { p.text3 } else { p.accent };
    match offer.targets {
        None => cx.spinner(b.center(), 10.0),
        Some(_) => cx.c.icon(Icon::Convert, b.centered(22.0, 22.0), c),
    }
    head.cut_left(12.0);
    let mut two = head.centered(head.w, 40.0);
    cx.c.text("Convertir", two.cut_top(21.0), &cx.t(16.0, if offer.hopeless() { p.text3 } else { p.text }).weight(Weight::Semibold));
    let sub = match &offer.targets {
        None => format!("Buscando formatos para {name}"),
        Some(t) if t.is_empty() => "Esto no se puede convertir".into(),
        _ => name.clone(),
    };
    cx.c.text(&sub, two, &cx.t(12.0, p.text2));
    if offer.targets.is_none() {
        cx.c.text("Puedes soltarlo ya: el formato se elige después.", k.cut_bottom(18.0), &cx.t(12.0, p.text2));
    }
    if !direct.is_empty() {
        let row = k.cut_bottom(42.0);
        for (t, b) in direct.iter().zip(row.columns(direct.len().max(3), 8.0)) {
            let z = Zone::To(*t);
            let on = cx.ui.anim(id("z-formato", *t as u64), (cx.ui.zone == Some(z)) as u32 as f32, 0.16);
            cx.c.fill_round(b, 12.0, p.fill2.mix(p.accent, on));
            cx.hit(id("z-formato", *t as u64), b, Kind::Zone(z));
            let label = match t {
                Target::MergePdf => "Unir en PDF",
                Target::SplitPdf => "Por página",
                t => t.label(),
            };
            cx.c.text(label, b, &cx.t(if matches!(t, Target::MergePdf | Target::SplitPdf) { 11.5 } else { 13.0 }, p.text.mix(p.on_accent, on)).weight(Weight::Semibold).center());
        }
        k.cut_bottom(6.0);
        cx.c.text("Suelta en un formato, o aquí para ver todos", k.cut_bottom(18.0), &cx.t(12.0, p.text2));
    }

    // Estante.
    let h = zone(cx, "z-estante", Zone::Shelf, shelf, cx.ui.zone == Some(Zone::Shelf), false);
    let mut k = shelf.centered(shelf.w - 20.0, 44.0 + 12.0 + 20.0 + 34.0);
    let b = k.cut_top(44.0).centered(44.0, 44.0);
    cx.c.fill_round(b, 14.0, p.fill2.mix(p.accent.alpha(0.23), h));
    cx.c.icon(Icon::Shelf, b.centered(22.0, 22.0), p.text.mix(p.accent, h));
    k.cut_top(12.0);
    cx.c.text("Guardar en el estante", k.cut_top(20.0), &cx.t(13.5, p.text).weight(Weight::Semibold).center());
    cx.c.text("Para tenerlo a la mano.\nEl archivo no se mueve.", k, &cx.t(12.0, p.text2).center().lines(2).top());
}

/// Fondo de una zona; se enciende con el archivo encima.
fn zone(cx: &mut Cx, name: &str, z: Zone, r: Rect, over: bool, off: bool) -> f32 {
    let p = cx.p;
    let key = id(name, 0);
    let h = cx.ui.anim(key, (over && !off) as u32 as f32, 0.18);
    cx.c.fill_round(r, 18.0, p.fill.mix(p.accent.alpha(0.10), h));
    cx.c.stroke_round(r.inset(0.75), 17.25, 1.5, p.line.mix(p.accent, h));
    cx.hit(key, r, Kind::Zone(z));
    h
}
