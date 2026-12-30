//! Música por pestañas: lo que suena (con su letra), radio por internet, archivos propios y lo que gustó.
use super::{capture::copied, consent, media};
use crate::{app::Do, os::Choose, state::State, state_b::{Module, MusicTab}, ui::{id, Cmd, Cx, FieldId, Knob, Look, Slide, RADIUS}};
use islet_core::{Action, MediaState};
use islet_gfx::{Color, Icon, Rect, Text, Weight};
use islet_online::{favorites::Liked, lyrics::{is_browser, Lyrics, Outcome}, player::{Source, Status}, radio::Station};
use std::sync::Arc;

const TABS: f32 = 30.0;
const TOP: f32 = TABS + 10.0;
const ROW: f32 = 40.0;
const GAP: f32 = 5.0;
const BAR: f32 = 48.0;

pub fn height(s: &State) -> f32 {
    let (x, t) = (&s.extra, &s.config.tools);
    let list = |n: usize| (n as f32 * (ROW + GAP) - GAP).clamp(150.0, super::MAX_BODY - TOP);
    TOP + match x.tab {
        MusicTab::Playing if s.media.is_some() && x.show_lyrics => super::MAX_BODY - TOP,
        MusicTab::Playing => media::height(s),
        MusicTab::Radio if !t.radio => 216.0,
        MusicTab::Radio if s.config.offline => 160.0,
        MusicTab::Files if t.music_folder.is_none() => 160.0,
        MusicTab::Radio | MusicTab::Files => super::MAX_BODY - TOP,
        MusicTab::Likes => list(x.likes.len()),
    }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let tab = cx.s.extra.tab;
    let list = [("Sonando", MusicTab::Playing), ("Radio", MusicTab::Radio), ("Mis archivos", MusicTab::Files), ("Me gusta", MusicTab::Likes)];
    cx.segments("fuentes", r.cut_top(TABS), list.map(|(l, t)| (l, t == tab, Cmd::Extra(Do::Tab(t)))).into());
    r.cut_top(10.0);
    match tab {
        MusicTab::Playing => playing(cx, r),
        MusicTab::Radio => radio(cx, r),
        MusicTab::Files => files(cx, r),
        MusicTab::Likes => likes(cx, r),
    }
}

// --- Lo que suena ---

fn playing(cx: &mut Cx, mut r: Rect) {
    media::draw(cx, r);
    let Some(m) = cx.s.media.as_ref().filter(|_| cx.s.extra.show_lyrics) else { return };
    r.cut_top(media::height(cx.s) + 4.0);
    lyrics(cx, r, m);
}
/// Corazón y letra, a los lados de los controles.
pub fn extras(cx: &mut Cx, mut bottom: Rect, m: &MediaState, color: Color) {
    let p = cx.p;
    let on = cx.s.extra.likes_it(&m.title, &m.artist);
    let b = bottom.cut_left(38.0).centered(38.0, 38.0);
    let key = id("m-gusta", 0);
    cx.icon_button(key, b, if on { Icon::HeartFull } else { Icon::Heart }, 19.0, if on { color } else { p.text2 }, Cmd::Extra(Do::Like(Liked { title: m.title.clone(), artist: m.artist.clone() })));
    cx.tip(key, b, if on { "Ya no me gusta" } else { "Me gusta" });
    let b = bottom.cut_right(38.0).centered(38.0, 38.0);
    let (key, on) = (id("m-letra", 0), cx.s.extra.show_lyrics);
    cx.icon_button(key, b, Icon::Text, 19.0, if on { color } else { p.text2 }, Cmd::Extra(Do::ShowLyrics(!on)));
    cx.tip(key, b, if on { "Ocultar la letra" } else { "Ver la letra" });
}

fn lyrics(cx: &mut Cx, r: Rect, m: &MediaState) {
    let t = &cx.s.config.tools;
    if !t.lyrics {
        return consent::page(cx, r, Module::Lyrics, false);
    }
    if cx.s.extra.asking == Some(Module::Browsers) {
        return consent::page(cx, r, Module::Browsers, true);
    }
    cx.card(r);
    if let Some(l) = cx.s.extra.lyrics().cloned() {
        return if l.instrumental {
            message(cx, r, "Es instrumental: no tiene letra", None);
        } else if l.synced {
            synced(cx, r, m, &l);
        } else {
            plain(cx, r, &l);
        };
    }
    if is_browser(cx.s.extra.playing_app(m)) && !t.lyrics_browsers {
        return message(cx, r, "Suena en el navegador, y su letra se pide aparte", Some(("Permitirla", Cmd::Extra(Do::Consent(Module::Browsers)))));
    }
    let text = match &cx.s.extra.song.outcome {
        _ if cx.s.config.offline => "«Sin internet» está encendido",
        None => "Buscando la letra…",
        Some(Outcome::Failed(e)) => e.message(),
        Some(Outcome::Skipped) => "Esto no parece una canción",
        _ => "No encontré la letra de esta canción",
    };
    message(cx, r, text, None);
}
fn message(cx: &mut Cx, r: Rect, text: &str, button: Option<(&str, Cmd)>) {
    let t = cx.t(13.0, cx.p.text2).center();
    let mut b = r.centered(r.w - 24.0, if button.is_some() { 62.0 } else { 20.0 });
    cx.c.text(text, b.cut_top(20.0), &t);
    if let Some((label, cmd)) = button {
        let w = cx.button_width(label, None);
        cx.button(id("m-permitir", 0), b.cut_bottom(30.0).centered(w, 30.0), label, None, Look::Soft, cmd);
    }
}
/// El renglón que se canta, al centro; un clic en otro lleva la canción hasta ahí.
fn synced(cx: &mut Cx, r: Rect, m: &MediaState, l: &Arc<Lyrics>) {
    const LINE: f32 = 27.0;
    let p = cx.p;
    let color = p.cover(m.accent);
    let at = l.line_at(media::position(m, cx.now.inst));
    let y = cx.ui.anim(id("letra", 0), at.unwrap_or(0) as f32 * LINE, 0.35);
    let view = r.inset_xy(12.0, 4.0);
    let top = view.center().1 - LINE / 2.0 - y;
    let c = cx.c;
    let outer = cx.clip;
    cx.clip = outer.map(|_| view);
    c.clip_fade(view, 26.0, 1.0, 1.0, |_| {
        for (i, line) in l.lines.iter().enumerate() {
            let b = Rect::new(view.x, top + i as f32 * LINE, view.w, LINE);
            if b.bottom() < view.y || b.y > view.bottom() {
                continue;
            }
            let key = id("renglon", i as u64);
            let h = if m.can_seek { cx.heat(key) } else { 0.0 };
            let on = cx.ui.anim(key ^ 1, (at == Some(i)) as u32 as f32, 0.25);
            let text = if line.text.is_empty() { "♪" } else { &line.text };
            let t = Text::new(14.0 + on, p.text3.mix(p.text2, h).mix(color.mix(p.text, 0.45), on)).weight(if on > 0.5 { Weight::Semibold } else { Weight::Medium }).center();
            c.text(text, b, &t);
            if m.can_seek && b.y >= view.y - 0.5 && b.bottom() <= view.bottom() + 0.5 {
                cx.button_hit(key, b, Cmd::Act(Action::Seek(line.at)));
            }
        }
    });
    cx.clip = outer;
}
fn plain(cx: &mut Cx, r: Rect, l: &Lyrics) {
    let text = l.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    let t = cx.t(13.0, cx.p.text).lines(400).top();
    let view = r.inset_xy(14.0, 8.0);
    let h = cx.c.measure(&text, view.w, &t).1.ceil();
    cx.scroll(id("letra-quieta", 0), view, h, true, |cx, body| cx.c.text(&text, body, &t));
}

// --- Listas ---

struct Item<'a> {
    key: u64,
    icon: Icon,
    title: &'a str,
    sub: &'a str,
    /// Es lo que suena.
    on: bool,
    cmd: Cmd,
    /// Corazón: lleno, y qué hace.
    heart: Option<(bool, Cmd)>,
}
fn item(cx: &mut Cx, r: Rect, q: Item) {
    let p = cx.p;
    cx.button_hit(q.key, r, q.cmd);
    let own = q.key ^ 0x6d;
    let h = cx.heat(q.key).max(cx.heat(own));
    cx.c.fill_round(r, 12.0, if q.on { p.accent.alpha(0.12) } else { p.fill }.mix(p.fill2, h * 0.8));
    cx.focus_ring(q.key, r.inset(2.5), 9.5);
    let mut k = r.inset_xy(13.0, 0.0);
    cx.c.icon(q.icon, k.cut_left(16.0).centered(16.0, 16.0), if q.on { p.accent } else { p.text3 });
    k.cut_left(11.0);
    if let Some((full, cmd)) = q.heart {
        let b = k.cut_right(28.0).offset(6.0, 0.0).centered(28.0, 28.0);
        cx.owner = Some(q.key);
        cx.icon_button(own, b, if full { Icon::HeartFull } else { Icon::Heart }, 15.0, if full { p.accent } else { p.text3 }, cmd.clone());
        cx.owner = None;
        cx.tip(own, b, if full { "Quitar de tus favoritas" } else { "Guardar" });
        if full {
            cx.removable(q.key, cmd);
        }
        k.cut_right(8.0);
    }
    let t = cx.t(12.0, p.text2);
    let w = cx.c.measure(q.sub, k.w * 0.45, &t).0;
    cx.c.text(q.sub, k.cut_right(w + 1.0), &t);
    k.cut_right(10.0);
    cx.c.text(q.title, k, &cx.t(13.0, p.text).weight(if q.on { Weight::Semibold } else { Weight::Medium }));
}
/// Solo se dibujan (y se registran) las filas a la vista y sus vecinas: una carpeta puede traer miles.
fn rows(cx: &mut Cx, key: u64, view: Rect, n: usize, mut f: impl FnMut(&mut Cx, usize, Rect)) {
    let step = ROW + GAP;
    cx.scroll(key, view, n as f32 * step - GAP, false, |cx, body| {
        let first = (((view.y - body.y) / step) as usize).saturating_sub(2);
        for i in first..n.min(first + (view.h / step) as usize + 6) {
            f(cx, i, Rect::new(body.x, body.y + i as f32 * step, body.w, ROW));
        }
    });
}
fn loading(cx: &Cx, r: Rect, text: &str) {
    let (x, y) = r.center();
    cx.spinner((x, y - 12.0), 11.0);
    cx.c.text(text, Rect::new(r.x, y + 10.0, r.w, 20.0), &cx.t(12.5, cx.p.text2).center());
}

// --- Radio ---

fn radio(cx: &mut Cx, mut r: Rect) {
    if !cx.s.config.tools.radio {
        return consent::page(cx, r, Module::Radio, false);
    }
    if cx.s.config.offline {
        return super::no_internet(cx, r, "La radio se corta mientras tanto. Tus archivos sí se pueden tocar.");
    }
    let x = &cx.s.extra;
    player(cx, &mut r);
    let mut line = r.cut_top(34.0);
    r.cut_top(8.0);
    let w = cx.button_width("Buscar", None) + 6.0;
    cx.button(id("radio-buscar", 0), line.cut_right(w), "Buscar", None, Look::Soft, Cmd::Submit(FieldId::Station));
    line.cut_right(8.0);
    if x.found.is_some() || x.searching.is_some() {
        let w = cx.button_width("Tus emisoras", None);
        cx.button(id("radio-mias", 0), line.cut_right(w), "Tus emisoras", None, Look::Ghost, Cmd::Extra(Do::ForgetStations));
        line.cut_right(6.0);
    }
    cx.field(FieldId::Station, line, Icon::Search, "Nombre de una emisora");
    if x.searching.is_some() {
        return loading(cx, r, "Buscando emisoras…");
    }
    let list = match &x.found {
        Some(Err(e)) => return cx.c.text(e.message(), r, &cx.t(13.0, cx.p.warn).center()),
        Some(Ok(v)) if v.is_empty() => return cx.c.text("Ninguna emisora con ese nombre", r, &cx.t(13.0, cx.p.text2).center()),
        Some(Ok(v)) => v,
        None if x.stations.is_empty() => {
            return cx.empty_with(r, Icon::Radio, "Todavía no guardas emisoras", "Busca una por su nombre y guárdala con el corazón.", vec![("Las más escuchadas", None, Look::Soft, Cmd::Extra(Do::TopStations))]);
        }
        None => &x.stations,
    };
    let now = match &x.player.source {
        Some(Source::Radio(s)) => Some(&s.url),
        _ => None,
    };
    rows(cx, id(if x.found.is_some() { "halladas" } else { "emisoras" }, 0), r, list.len(), |cx, i, b| {
        let s: &Station = &list[i];
        let on = now == Some(&s.url);
        let cmd = Cmd::Extra(if on { Do::TogglePlay } else { Do::PlayRadio(s.clone()) });
        let kept = x.stations.iter().any(|k| k.url == s.url);
        item(cx, b, Item { key: id("emisora", id(&s.url, 0)), icon: Icon::Radio, title: &s.name, sub: &s.detail(), on, cmd, heart: Some((kept, Cmd::Extra(Do::KeepStation(s.clone())))) });
    });
}

// --- Archivos ---

fn files(cx: &mut Cx, mut r: Rect) {
    let x = &cx.s.extra;
    let Some(folder) = &cx.s.config.tools.music_folder else {
        return cx.empty_with(r, Icon::Folder, "Tu música, sin internet", "Elige la carpeta donde la guardas. Islet solo lee los nombres.", vec![("Elegir carpeta", None, Look::Primary, Cmd::Choose(Choose::Music))]);
    };
    player(cx, &mut r);
    let Some(all) = &x.songs else { return loading(cx, r, "Leyendo tu carpeta…") };
    let mut line = r.cut_top(34.0);
    r.cut_top(8.0);
    for (key, icon, tip, cmd) in [(id("mus-carpeta", 0), Icon::Folder, "Cambiar de carpeta", Cmd::Choose(Choose::Music)), (id("mus-otra", 0), Icon::Refresh, "Volver a leerla", Cmd::Extra(Do::Rescan))] {
        let b = line.cut_right(32.0).centered(32.0, 32.0);
        cx.icon_button(key, b, icon, 16.0, cx.p.text2, cmd);
        cx.tip(key, b, tip);
    }
    line.cut_right(6.0);
    let name = consent::path_text(folder);
    cx.field(FieldId::Song, line, Icon::Search, &format!("Buscar en {name}"));
    let list = &x.matching;
    if list.is_empty() {
        let text = if all.is_empty() { "No hay música en esa carpeta" } else { "Ninguna canción coincide" };
        return cx.c.text(text, r, &cx.t(13.0, cx.p.text2).center());
    }
    let now = match &x.player.source {
        Some(Source::File(s)) => Some(&s.path),
        _ => None,
    };
    rows(cx, id("canciones", 0), r, list.len(), |cx, i, b| {
        let s = &list[i];
        let on = now == Some(&s.path);
        let within = s.path.parent().filter(|p| p != folder).map(consent::path_text).unwrap_or_default();
        let cmd = Cmd::Extra(if on { Do::TogglePlay } else { Do::PlaySong(i) });
        item(cx, b, Item { key: id("cancion", id(&s.path.to_string_lossy(), 0)), icon: Icon::Music, title: &s.name, sub: &within, on, cmd, heart: None });
    });
}

// --- Me gusta ---

fn likes(cx: &mut Cx, r: Rect) {
    let list = &cx.s.extra.likes;
    if list.is_empty() {
        return cx.empty(r, Icon::Heart, "Nada por aquí todavía", "Pulsa el corazón cuando suene algo que te guste. La lista vive en esta PC.");
    }
    rows(cx, id("gustan", 0), r, list.len(), |cx, i, b| {
        let l = &list[i];
        let text = [l.artist.as_str(), &l.title].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
        let sub = if copied(cx, &text) { "Copiado" } else { &l.artist };
        item(cx, b, Item { key: id("gusta", id(&text, 0)), icon: Icon::Music, title: &l.title, sub, on: false, cmd: Cmd::Extra(Do::Copy(text)), heart: Some((true, Cmd::Extra(Do::Like(l.clone())))) });
    });
}

// --- Reproductor propio ---

/// Barra inferior mientras el reproductor de Islet tiene algo.
fn player(cx: &mut Cx, r: &mut Rect) {
    let q = &cx.s.extra.player;
    let Some(source) = &q.source else { return };
    let p = cx.p;
    let b = r.cut_bottom(BAR);
    r.cut_bottom(8.0);
    cx.c.fill_round(b, RADIUS, p.fill2.alpha(0.8));
    let mut k = b.inset_xy(8.0, 0.0);
    let button = |cx: &mut Cx, k: &mut Rect, left: bool, name: &str, icon, size, color, tip: &str, d: Do| {
        let b = if left { k.cut_left(34.0) } else { k.cut_right(34.0) }.centered(34.0, 34.0);
        cx.icon_button(id(name, 0), b, icon, size, color, Cmd::Extra(d));
        cx.tip(id(name, 0), b, tip);
    };
    let many = q.total > 1;
    if many {
        button(cx, &mut k, true, "r-ant", Icon::Previous, 16.0, p.text2, "Anterior", Do::PreviousSong);
    }
    let playing = matches!(q.status, Status::Playing | Status::Opening);
    button(cx, &mut k, true, "r-play", if playing { Icon::Pause } else { Icon::Play }, 20.0, p.text, if playing { "Pausar" } else { "Reproducir" }, Do::TogglePlay);
    if many {
        button(cx, &mut k, true, "r-sig", Icon::Next, 16.0, p.text2, "Siguiente", Do::NextSong);
    }
    button(cx, &mut k, false, "r-alto", Icon::Stop, 16.0, p.text2, "Detener", Do::StopPlayer);
    if many {
        button(cx, &mut k, false, "r-azar", Icon::Shuffle, 16.0, if q.shuffle { p.accent } else { p.text3 }, if q.shuffle { "En orden" } else { "Al azar" }, Do::Shuffle(!q.shuffle));
    }
    k.cut_right(6.0);
    let bar = k.cut_right(84.0).centered(84.0, 30.0);
    let v = cx.ui.knob.filter(|q| q.0 == Knob::Player).map_or_else(|| Knob::Player.get(&cx.s.config), |q| q.1);
    cx.slider(id("perilla", Knob::Player as u64), bar, v, p.accent, Some(Slide::Knob(Knob::Player)));
    k.cut_right(8.0);
    cx.c.icon(Icon::Speaker, k.cut_right(14.0), p.text3);
    k.cut_right(10.0);
    k.cut_left(8.0);
    let (name, sub) = match source {
        Source::Radio(s) => (&s.name, s.detail()),
        Source::File(s) => (&s.name, format!("{} de {}", q.index + 1, q.total)),
    };
    let (sub, color) = match (q.error, q.status) {
        (Some(e), _) => (e.message().to_owned(), p.warn),
        (_, Status::Opening) => ("Conectando…".into(), p.text2),
        (_, Status::Paused) => ("En pausa".into(), p.text2),
        _ => (sub, p.text2),
    };
    let mut two = k.centered(k.w, 33.0);
    cx.c.text(name, two.cut_top(17.0), &cx.t(12.5, p.text).weight(Weight::Semibold));
    cx.c.text(&sub, two, &cx.t(11.5, color).tabular());
}
