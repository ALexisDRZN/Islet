//! Captura: regiones, pantalla, texto, códigos, colores y video. Lo que se elige aquí mismo vale desde la próxima.
use super::consent::{big_tile, path_text};
use crate::{activity_b::{recording_text, rgb}, app::Do, os::Choose, state::{file_name, State}, state_b::{color_format, Recording}, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_core::{tools::ColorText, Config};
use islet_gfx::{Icon, Rect, Weight};

pub fn height(_: &State) -> f32 {
    super::MAX_BODY
}

const TILE: f32 = 58.0;

pub fn draw(cx: &mut Cx, r: Rect) {
    cx.stack(id("captura", 0), r, |cx, k| {
        let x = &cx.s.extra;
        if x.recording.is_some() {
            recording(cx, k);
        }
        if let Some(why) = &x.trouble {
            trouble(cx, k, why);
        }
        if x.codes.is_some() {
            codes(cx, k);
        }
        let act = |d: Do| Cmd::Extra(d);
        let tiles = [
            (Icon::Snip, "Región", act(Do::Region)),
            (Icon::Screen, "Pantalla", act(Do::Screen)),
            (Icon::Text, "Leer texto", act(Do::ReadText)),
            (Icon::Qr, "Código QR", act(Do::ReadCode)),
            (Icon::Picker, "Cuentagotas", act(Do::PickColor)),
            (Icon::Record, "Grabar región", act(Do::RecordRegion)),
            (Icon::Record, "Grabar pantalla", act(Do::RecordScreen)),
        ];
        // Grabando, esos dos ya están arriba como Pausar y Detener.
        let n = if x.recording.is_some() { 5 } else { 7 };
        let first = if n == 5 { 5 } else { 4 };
        for (row, line) in tiles[..n].chunks(first).enumerate() {
            let b = k.cut_top(TILE);
            k.cut_top(8.0);
            for (i, ((icon, label, cmd), b)) in line.iter().zip(b.columns(if row == 0 { first } else { n - first }, 8.0)).enumerate() {
                big_tile(cx, id("cap", (row * first + i) as u64), b, *icon, label, cmd.clone());
            }
        }
        last(cx, k);
        colors(cx, k);
        options(cx, k);
    });
}

/// Sonido de la PC y micrófono: mientras se graba, lo que de verdad está abierto; si no, lo que se abrirá.
fn sources(s: &State) -> (bool, bool) {
    match s.extra.recording {
        Some(Recording::On(g)) => (g.system_sound, g.microphone),
        _ => (s.config.tools.record_sound, s.config.tools.record_mic),
    }
}
fn recording(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    let r = k.cut_top(50.0);
    k.cut_top(8.0);
    let (text, paused) = recording_text(cx.s);
    cx.c.fill_round(r, RADIUS, p.danger.alpha(0.10));
    let mut q = r.inset_xy(13.0, 0.0);
    let w = cx.button_width("Detener", None);
    cx.button(id("cap-alto", 0), q.cut_right(w).centered(w, 32.0), "Detener", None, Look::Danger, Cmd::Extra(Do::StopRecording));
    q.cut_right(6.0);
    if let Some(Recording::On(g)) = cx.s.extra.recording {
        let label = if g.paused { "Seguir" } else { "Pausar" };
        let w = cx.button_width("Pausar", None);
        cx.button(id("cap-pausa", 0), q.cut_right(w).centered(w, 32.0), label, None, Look::Soft, Cmd::Extra(Do::PauseRecording(!g.paused)));
        q.cut_right(8.0);
    }
    cx.c.icon(Icon::Record, q.cut_left(18.0), if paused { p.text3 } else { p.danger });
    q.cut_left(10.0);
    let mut two = q.centered(q.w, 34.0);
    let open = sources(cx.s);
    let heard = match open {
        (false, false) => "Sin sonido",
        (true, false) => "Con el sonido de la PC",
        (false, true) => "Con el micrófono",
        _ => "Con el sonido de la PC y el micrófono",
    };
    cx.c.text(&if paused && cx.s.extra.recording != Some(Recording::Starting) { format!("En pausa · {text}") } else { text }, two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Semibold).tabular());
    cx.c.text(heard, two, &cx.t(11.5, if open.1 { p.danger } else { p.text2 }));
}
fn trouble(cx: &mut Cx, k: &mut Rect, why: &str) {
    let t = cx.t(12.0, cx.p.text).lines(3).top();
    let h = cx.c.measure(why, k.w - 48.0, &t).1;
    let r = k.cut_top(h + 20.0);
    k.cut_top(8.0);
    cx.c.fill_round(r, RADIUS, cx.p.danger.alpha(0.10));
    let mut q = r.inset_xy(13.0, 10.0);
    cx.c.icon(Icon::Close, q.cut_left(14.0), cx.p.danger);
    q.cut_left(9.0);
    cx.c.text(why, q, &t);
}

/// Un código nunca se abre solo: se ve entera la dirección y a qué sitio lleva, y abrirla es un clic aparte.
fn codes(cx: &mut Cx, k: &mut Rect) {
    let Some(list) = &cx.s.extra.codes else { return };
    let p = cx.p;
    for (i, code) in list.iter().enumerate() {
        let i = i as u64;
        let text = code.text.trim();
        let host = islet_web::host_of(text).filter(|_| code.is_link());
        // Una dirección no tiene espacios y debe verse entera: se puede cortar en cualquier letra.
        let whole: String = text.chars().flat_map(|c| [c, '\u{200B}']).collect();
        let t = cx.t(12.5, p.text).lines(80).top();
        let h = cx.c.measure(&whole, k.w - 26.0, &t).1.ceil();
        let r = k.cut_top(h + 22.0 + 30.0 + 26.0);
        k.cut_top(8.0);
        cx.card(r);
        let mut q = r.inset_xy(13.0, 9.0);
        let mut line = q.cut_top(18.0);
        let what = match &host {
            Some(h) => format!("Lleva a {h}"),
            None if code.is_link() => "Enlace".into(),
            None => "Dice".into(),
        };
        cx.c.icon(if code.is_link() { Icon::Link } else { Icon::Qr }, line.cut_left(14.0), p.accent);
        line.cut_left(7.0);
        cx.c.text(&what, line, &cx.t(12.0, p.text2).weight(Weight::Semibold));
        q.cut_top(3.0);
        cx.c.text(&whole, q.cut_top(h), &t);
        let mut row = q.cut_bottom(30.0);
        if code.is_link() {
            let w = cx.button_width("Abrir", Some(Icon::Open));
            cx.button(id("cod-abrir", i), row.cut_right(w), "Abrir", Some(Icon::Open), Look::Primary, Cmd::Extra(Do::OpenLink(text.into())));
            row.cut_right(6.0);
        }
        let done = copied(cx, text);
        let w = cx.button_width("Copiado", None);
        cx.button(id("cod-copiar", i), row.cut_right(w), if done { "Copiado" } else { "Copiar" }, None, Look::Soft, Cmd::Extra(Do::Copy(text.into())));
        if i == 0 {
            row.cut_right(6.0);
            let w = cx.button_width("Quitar", None);
            cx.button(id("cod-quitar", 0), row.cut_right(w), "Quitar", None, Look::Ghost, Cmd::Extra(Do::ForgetCodes));
        }
    }
}
pub fn copied(cx: &Cx, text: &str) -> bool {
    cx.s.extra.copied.as_ref().is_some_and(|c| c.0 == text)
}

fn last(cx: &mut Cx, k: &mut Rect) {
    let Some(l) = &cx.s.extra.last else { return };
    let p = cx.p;
    let r = k.cut_top(56.0);
    k.cut_top(8.0);
    cx.card(r);
    let mut q = r.inset_xy(9.0, 0.0);
    let b = q.cut_left(62.0).centered(62.0, 38.0);
    match &l.thumb {
        Some(t) => cx.c.image(t, b, 7.0),
        None => {
            cx.c.fill_round(b, 7.0, p.accent.alpha(0.14));
            cx.c.icon(Icon::Play, b.centered(18.0, 18.0), p.accent);
        }
    }
    q.cut_left(11.0);
    let w = cx.button_width("Abrir", None);
    cx.button(id("cap-abrir", 0), q.cut_right(w).centered(w, 30.0), "Abrir", None, Look::Soft, Cmd::OpenFile(l.path.clone()));
    q.cut_right(6.0);
    let w = cx.button_width("Mostrar", None);
    cx.button(id("cap-mostrar", 0), q.cut_right(w).centered(w, 30.0), "Mostrar", None, Look::Ghost, Cmd::RevealFile(l.path.clone()));
    q.cut_right(8.0);
    let mut two = q.centered(q.w, 34.0);
    cx.c.text(&file_name(&l.path), two.cut_top(18.0), &cx.t(12.5, p.text).weight(Weight::Medium));
    cx.c.text(&l.detail, two, &cx.t(11.5, p.text2));
}

fn colors(cx: &mut Cx, k: &mut Rect) {
    if cx.s.extra.colors.is_empty() {
        return;
    }
    let (p, now) = (cx.p, cx.s.config.tools.color_text);
    let r = k.cut_top(76.0);
    k.cut_top(8.0);
    cx.card(r);
    let mut q = r.inset_xy(13.0, 8.0);
    let mut line = q.cut_top(27.0);
    let list = [("HEX", ColorText::Hex), ("RGB", ColorText::Rgb), ("HSL", ColorText::Hsl)].map(|(l, v)| (l, now == v, cx.set(|c| c.tools.color_text = v)));
    cx.segments("formato", line.cut_right(150.0).offset(5.0, 0.0), list.into());
    line.cut_right(10.0);
    let list = &cx.s.extra.colors;
    let over = list.iter().enumerate().find(|(i, _)| cx.ui.hover == Some(id("color", *i as u64)) || cx.ui.key_focus == Some(id("color", *i as u64))).map(|c| c.1.write(color_format(now)));
    let done = cx.s.extra.copied.as_ref().filter(|c| list.iter().any(|q| q.write(color_format(now)) == c.0)).map(|c| format!("{} copiado", c.0));
    let text = done.or(over).unwrap_or_else(|| "Últimos colores".into());
    cx.c.text(&text, line, &cx.t(12.0, p.text2).weight(Weight::Semibold).tabular());
    q.cut_top(5.0);
    for (i, (color, b)) in list.iter().zip(q.columns(12, 5.0)).enumerate() {
        let key = id("color", i as u64);
        let h = cx.heat(key);
        cx.button_hit(key, b, Cmd::Extra(Do::Copy(color.write(color_format(now)))));
        let b = b.centered(b.w.min(26.0) + 2.0 * h, 23.0 + 2.0 * h);
        cx.c.fill_round(b, 7.0, rgb(*color));
        cx.c.stroke_round(b, 7.0, 1.0, p.text.alpha(0.16));
        cx.focus_ring(key, b, 7.0);
    }
}

fn options(cx: &mut Cx, k: &mut Rect) {
    let t = cx.s.config.tools.clone();
    let on = |cx: &Cx, f: fn(&mut Config)| cx.set(f);
    let list = vec![("Abrir el editor", !t.direct, on(cx, |c| c.tools.direct = false)), ("Guardar y copiar", t.direct, on(cx, |c| c.tools.direct = true))];
    cx.choice(k, "cap-luego", "Al capturar", "", 248.0, list);
    cx.title(k, "Video");
    let list = vec![("30", !t.fast_video, on(cx, |c| c.tools.fast_video = false)), ("60", t.fast_video, on(cx, |c| c.tools.fast_video = true))];
    cx.choice(k, "cap-fps", "Cuadros por segundo", "60 para juegos; pesa más", 104.0, list);
    cx.switch(k, id("cap-cursor", 0), "Grabar el puntero", "", t.record_cursor, on(cx, |c| c.tools.record_cursor ^= true));
    // A media grabación se puede apagar, y se cierra en el acto; encender, no: el archivo ya empezó sin eso.
    let busy = cx.s.extra.recording.is_some();
    let live = matches!(cx.s.extra.recording, Some(Recording::On(_)));
    let (sound, mic) = sources(cx.s);
    let change = |cx: &Cx, now: bool, f: fn(&mut Config)| if busy && !now { Cmd::Extra(Do::Tell("Se elige antes de grabar")) } else { cx.set(f) };
    let sub = match (t.record_sound, sound) {
        (false, _) => "Apagado: el video va mudo",
        (true, false) => "Cerrado en esta grabación",
        _ => "Todo lo que suene quedará en el video",
    };
    cx.switch(k, id("cap-pc", 0), "Sonido de la PC", sub, t.record_sound, change(cx, t.record_sound, |c| c.tools.record_sound ^= true));
    let at = Rect { h: 42.0, ..*k };
    let sub = match (t.record_mic, mic) {
        (false, _) => "Apagado: nadie te oye",
        (true, false) => "Cerrado en esta grabación",
        _ if live => "Abierto: tu voz queda en el video",
        _ => "Se abrirá al grabar, y se verá el punto rojo",
    };
    cx.switch(k, id("cap-micro", 0), "Micrófono", sub, t.record_mic, change(cx, t.record_mic, |c| c.tools.record_mic ^= true));
    if live && mic {
        cx.c.circle((at.right() - 62.0, at.center().1), 4.0, cx.p.danger);
    }
    cx.title(k, "Dónde y cómo");
    let base = || r"Imágenes\Islet".to_owned();
    cx.link(k, id("cap-dir", 0), "Capturas", &t.images.as_deref().map_or_else(base, path_text), "Cambiar", Cmd::Choose(Choose::Images));
    cx.link(k, id("cap-dir", 1), "Videos", &t.videos.as_deref().map_or_else(|| r"Videos\Islet".into(), path_text), "Cambiar", Cmd::Choose(Choose::Videos));
    let l = &cx.s.extra.languages;
    if !l.is_empty() {
        cx.title(k, "Idioma al leer texto");
        let mut list = vec![("El de Windows", None, t.ocr_language.is_empty(), on(cx, |c| c.tools.ocr_language.clear()))];
        list.extend(l.iter().map(|l| (l.name.as_str(), None, l.tag == t.ocr_language, cx.set(|c| c.tools.ocr_language = l.tag.clone()))));
        cx.chips(k, "cap-idioma", list);
    }
    cx.note(k, "Todo se hace en esta PC: ni las capturas ni el texto que lees salen a internet. La isla no sale en ellas.");
    cx.buttons(k, "cap-mas", vec![("Recorte de Windows", Some(Icon::Snip), Look::Ghost, Cmd::Extra(Do::WindowsSnip)), ("Atajos", Some(Icon::Keyboard), Look::Ghost, Cmd::Extra(Do::Settings(super::settings::Section::Keys)))]);
}
