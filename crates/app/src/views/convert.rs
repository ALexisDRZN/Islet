//! Convertidor: soltar o elegir archivos, un clic en el formato y listo.
use crate::{fmt, state::{ext, files_name, End, Job, Offer, State}, ui::{id, Cmd, Cx, Kind, Look, RADIUS}};
use islet_convert::Target;
use islet_gfx::{Icon, Rect, Weight};
use std::path::PathBuf;

/// Formatos con botón grande; los demás van en una fila más discreta.
const BIG: usize = 4;
const TILE: f32 = 66.0;
const CHIP: f32 = 32.0;
const HEAD: f32 = 28.0 + 8.0;
const GAP: f32 = 6.0;

fn row_h(j: &Job) -> f32 {
    // Un error o una nota larga necesita dos renglones; con resultado hay menos ancho, por sus botones.
    let room = if j.outcome.as_ref().is_some_and(|o| !o.outputs.is_empty()) { 56 } else { 74 };
    if j.outcome.is_some() && j.detail().chars().count() > room { 70.0 } else { 54.0 }
}
pub fn height(s: &State) -> f32 {
    match (&s.convert.choice, s.convert.jobs.is_empty()) {
        (Some(o), _) => match &o.targets {
            Some(t) if t.is_empty() => 196.0,
            t => 44.0 + 12.0 + TILE + if t.as_ref().is_some_and(|t| t.len() > BIG) { 10.0 + CHIP } else { 0.0 },
        },
        (_, true) => 196.0,
        _ => (HEAD + s.convert.jobs.iter().map(|j| row_h(j) + GAP).sum::<f32>() - GAP).min(super::LIST_BODY),
    }
}

pub fn draw(cx: &mut Cx, r: Rect) {
    match (cx.s.convert.choice.clone(), cx.s.convert.jobs.is_empty()) {
        (Some(o), _) => choose(cx, r, &o),
        (_, true) => cx.empty_with(
            r,
            Icon::Convert,
            "Arrastra aquí lo que quieras convertir",
            "Imágenes, PDF, documentos, video y audio. El original no se toca y todo se hace en tu PC.",
            vec![("Elegir archivos", Some(Icon::Folder), Look::Primary, Cmd::PickFiles)],
        ),
        _ => jobs(cx, r),
    }
}

// --- Elegir formato ---

fn kind_icon(f: &[PathBuf]) -> Icon {
    let is = |list: &[&str]| f.iter().all(|p| list.contains(&ext(p).as_str()));
    if is(&["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "ico", "heic", "heif", "avif", "jxr", "dds", "jfif"]) {
        Icon::Image
    } else if is(&["mp3", "wav", "m4a", "flac", "ogg", "opus", "aac", "wma"]) {
        Icon::Music
    } else if is(&["mp4", "mov", "mkv", "webm", "avi", "wmv", "m4v"]) {
        Icon::Play
    } else {
        Icon::File
    }
}
fn about(t: Target) -> &'static str {
    match t {
        Target::Png => "Sin pérdida",
        Target::Jpg => "Pesa menos",
        Target::Webp => "Para la web",
        Target::Bmp => "Sin comprimir",
        Target::Tiff => "Para imprenta",
        Target::Gif => "Animación",
        Target::Ico => "De Windows",
        Target::Pdf => "Uno por archivo",
        Target::MergePdf => "Todo junto",
        Target::SplitPdf => "Un PDF por hoja",
        Target::Txt => "Solo el texto",
        Target::Docx => "Para editarlo",
        Target::Mp4 => "Se abre en todo",
        Target::Mov => "Para Apple",
        Target::Mkv => "Sin recodificar",
        Target::Webm => "Para la web",
        Target::Mp3 => "Solo el audio",
        Target::Wav => "Sin comprimir",
        Target::M4a => "Audio liviano",
        Target::Flac => "Sin pérdida",
    }
}

fn choose(cx: &mut Cx, mut r: Rect, o: &Offer) {
    let p = cx.p;
    if o.hopeless() {
        return cx.empty_with(
            r,
            Icon::File,
            "No hay a qué convertir esto",
            &format!("{}: no hay un formato que sirva para todo lo que elegiste. Prueba con archivos del mismo tipo.", files_name(&o.files)),
            vec![("Elegir otros", Some(Icon::Folder), Look::Soft, Cmd::PickFiles), super::quiet_button("Guardar en el estante", Cmd::ShelveOffer), super::quiet_button("Cerrar", Cmd::DropOffer)],
        );
    }
    let mut head = r.cut_top(44.0);
    r.cut_top(12.0);
    let b = head.cut_left(44.0);
    cx.c.fill_round(b, 14.0, p.accent.alpha(0.13));
    cx.c.icon(kind_icon(&o.files), b.centered(22.0, 22.0), p.accent);
    head.cut_left(12.0);
    let x = head.cut_right(28.0).centered(28.0, 28.0);
    cx.icon_button(id("c-olvidar", 0), x, Icon::Close, 14.0, p.text3, Cmd::DropOffer);
    cx.tip(id("c-olvidar", 0), x, "Cancelar");
    head.cut_right(8.0);
    let mut two = head.centered(head.w, 40.0);
    cx.c.text(&files_name(&o.files), two.cut_top(21.0), &cx.t(15.0, p.text).weight(Weight::Semibold));
    let wait = o.targets.is_none();
    let office = o.files.iter().any(|f| ["doc", "docx", "rtf", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp"].contains(&ext(f).as_str()));
    let sub = match (wait, office) {
        (true, _) => "Preparando el convertidor…",
        // Son programas de Microsoft: lo que ellos conecten por su cuenta no lo decide Islet.
        (_, true) => "Lo hace tu Office, que puede conectarse por su cuenta. Queda junto al original.",
        _ => "¿A qué formato? Se guarda junto al original.",
    };
    cx.c.text(sub, two, &cx.t(12.0, p.text2));

    let mut row = r.cut_top(TILE);
    let Some(list) = &o.targets else {
        cx.card(row);
        return cx.spinner(row.center(), 12.0);
    };
    let (big, rest) = list.split_at(list.len().min(BIG));
    // Con pocos formatos los botones no se estiran por toda la isla.
    let n = big.len().max(3);
    row.w = row.w.min(n as f32 * 170.0);
    for (i, (t, b)) in big.iter().zip(row.columns(n, 8.0)).enumerate() {
        tile(cx, *t, b, i == 0, o.files.len());
    }
    if rest.is_empty() {
        return;
    }
    r.cut_top(10.0);
    let mut row = r.cut_top(CHIP);
    let t = cx.t(12.0, p.text3);
    let w = cx.c.measure("También", 100.0, &t).0;
    row.cut_left(2.0);
    cx.c.text("También", row.cut_left(w + 2.0), &t);
    row.cut_left(8.0);
    for t in rest {
        let w = cx.button_width(t.label(), None).max(52.0);
        cx.button(id("c-formato", *t as u64), row.cut_left(w), t.label(), None, Look::Soft, Cmd::To(*t));
        row.cut_left(6.0);
    }
}
fn tile(cx: &mut Cx, t: Target, r: Rect, first: bool, files: usize) {
    let p = cx.p;
    let key = id("c-formato", t as u64);
    let h = cx.heat(key);
    let lift = if p.dark { islet_gfx::Color::WHITE } else { islet_gfx::Color::BLACK };
    let (bg, fg, sub) = if first { (p.accent.mix(lift, 0.12 * h), p.on_accent, p.on_accent.alpha(0.78)) } else { (p.fill2.alpha(0.8 + 0.6 * h), p.text, p.text2) };
    cx.c.fill_round(r, RADIUS, bg);
    cx.focus_ring(key, r, RADIUS);
    cx.button_hit(key, r, Cmd::To(t));
    let mut two = r.centered(r.w - 12.0, 42.0);
    let long = matches!(t, Target::MergePdf | Target::SplitPdf);
    cx.c.text(t.label(), two.cut_top(24.0), &cx.t(if long { 14.0 } else { 18.0 }, fg).weight(Weight::Semibold).center());
    let about = if t == Target::Pdf && files == 1 { "Para compartir" } else { about(t) };
    cx.c.text(about, two, &cx.t(12.0, sub).center());
}

// --- Trabajos ---

fn jobs(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let list = &cx.s.convert.jobs;
    let mut bar = r.cut_top(28.0);
    r.cut_top(HEAD - 28.0);
    let w = cx.button_width("Elegir archivos", Some(Icon::Plus));
    cx.button(id("c-elegir", 0), bar.cut_right(w), "Elegir archivos", Some(Icon::Plus), Look::Soft, Cmd::PickFiles);
    bar.cut_right(4.0);
    let (busy, done) = (cx.s.convert.active().count(), list.iter().filter(|j| j.outcome.is_some()).count());
    if done > 0 {
        let w = cx.button_width("Limpiar", None);
        cx.button(id("c-limpiar", 0), bar.cut_right(w), "Limpiar", None, Look::Ghost, Cmd::ForgetJobs);
    }
    bar.cut_left(2.0);
    let made = list.iter().any(|j| j.outcome.as_ref().is_some_and(|o| !o.outputs.is_empty()));
    let title = if !made && busy == 0 {
        "No se pudo convertir".into()
    } else if busy > 0 { fmt::count(busy, "conversión en curso", "conversiones en curso") } else { "Listo".into() };
    let t = cx.t(13.0, p.text).weight(Weight::Semibold);
    let w = cx.c.measure(&title, 220.0, &t).0;
    cx.c.text(&title, bar.cut_left(w), &t);
    bar.cut_left(8.0);
    if made && busy == 0 {
        cx.c.text("Arrastra el resultado a donde quieras", bar, &cx.t(12.0, p.text3));
    }
    let total = list.iter().map(|j| row_h(j) + GAP).sum::<f32>() - GAP;
    cx.scroll(id("conversiones", 0), r, total, false, |cx, mut body| {
        for j in list {
            let b = body.cut_top(row_h(j));
            body.cut_top(GAP);
            row(cx, j, b);
        }
    });
}

fn row(cx: &mut Cx, j: &Job, r: Rect) {
    let p = cx.p;
    let key = id("trabajo", j.id.0);
    let (x, show, open) = (key ^ 1, key ^ 2, key ^ 3);
    let end = j.end();
    let outs = j.outcome.as_ref().map(|o| o.outputs.clone()).unwrap_or_default();
    let quit = if end.is_none() { Cmd::CancelJob(j.id) } else { Cmd::ForgetJob(j.id) };
    let mut heat = 0.0;
    if let Some(first) = outs.first() {
        cx.hit(key, r, Kind::Drag(outs.clone(), Cmd::OpenFile(first.clone())));
        cx.removable(key, quit.clone());
        heat = cx.heat(key);
    }
    let owned = !outs.is_empty();
    if !cx.unseen(r) {
        cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, heat * 0.6));
        cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    }
    let mut k = r.inset_xy(12.0, 0.0);
    let lead = k.cut_left(32.0);
    match end {
        None => {
            let v = cx.ui.anim(key ^ 4, j.fraction, 0.3);
            cx.c.arc(lead.center(), 13.0, 0.0, 360.0, 3.0, p.accent.alpha(0.20));
            cx.c.arc(lead.center(), 13.0, -90.0, (360.0 * v).max(2.0), 3.0, p.accent);
        }
        Some(e) => {
            let (i, c) = match e {
                End::Good => (Icon::Check, p.good),
                End::Partial => (Icon::Convert, p.warn),
                End::Bad => (Icon::Close, p.danger),
            };
            cx.c.circle(lead.center(), 16.0, c.alpha(0.15));
            cx.c.icon(i, lead.centered(17.0, 17.0), c);
        }
    }
    k.cut_left(12.0);
    cx.owner = owned.then_some(key);
    let del = k.cut_right(28.0).centered(28.0, 28.0).offset(4.0, 0.0);
    cx.icon_button(x, del, Icon::Close, 13.0, p.text3, quit.clone());
    cx.tip(x, del, if end.is_none() { "Cancelar" } else { "Quitar de la lista" });
    if !owned {
        cx.removable(x, quit);
    }
    if let Some(first) = outs.first() {
        let b = k.cut_right(28.0).centered(28.0, 28.0);
        cx.icon_button(show, b, Icon::Reveal, 16.0, p.text2, Cmd::RevealFile(first.clone()));
        cx.tip(show, b, "Mostrar en carpeta");
        k.cut_right(6.0);
        if outs.len() == 1 {
            let w = cx.button_width("Abrir", None);
            cx.button(open, k.cut_right(w).centered(w, 30.0), "Abrir", None, if end == Some(End::Good) { Look::Primary } else { Look::Soft }, Cmd::OpenFile(first.clone()));
        }
    }
    cx.owner = None;
    k.cut_right(12.0);
    let tall = r.h > 60.0;
    let mut two = k.centered(k.w, if tall { 52.0 } else { 36.0 });
    cx.c.text(&j.title(), two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Semibold));
    let c = match end {
        Some(End::Bad) => p.danger,
        Some(End::Partial) => p.warn,
        _ => p.text2,
    };
    let t = cx.t(12.0, c);
    cx.c.text(&j.detail(), two, &if tall { t.lines(2).top() } else { t.tabular() });
}
