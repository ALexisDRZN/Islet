//! Inicio: hora, batería, lo próximo, música y pendientes.
use crate::{app::Do, state::{file_name, State}, fmt, style::Order, ui::{id, Cmd, Cx, FieldId, Kind, SortList}, views::{timers, View}};
use islet_core::{Action, Quick};
use islet_gfx::{Color, Icon, Rect, Weight};

pub fn height(s: &State) -> f32 {
    // Bajo la música caben tres pendientes justos; con más, el cuarto asoma para que se note que la lista sigue.
    let day = if !s.config.offline || (s.media.is_some() && s.config.todos.len() > 3) { 213.0 } else { 200.0 };
    day + if has_shelf(s) { TOOLS + 10.0 } else { 0.0 }
}
const TOOLS: f32 = 36.0;
fn has_shelf(s: &State) -> bool {
    !s.config.favorites.is_empty() || !s.config.home_buttons.is_empty()
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    if has_shelf(cx.s) {
        tools(cx, r.cut_bottom(TOOLS));
        r.cut_bottom(10.0);
    }
    let mut right = r;
    let left = right.cut_left(190.0);
    right.cut_left(18.0);
    clock(cx, left);
    if cx.s.media.is_some() {
        let card = right.cut_top(60.0);
        music(cx, card);
        right.cut_top(8.0);
    }
    todos(cx, right);
}

/// Pila con su nivel real. `r` centra un dibujo de 25x12.
pub fn battery(cx: &Cx, r: Rect, level: f32, charging: bool, color: Color) {
    let b = cx.c.snap_rect(r.centered(25.0, 12.0));
    let body = Rect { w: 22.0, ..b };
    cx.c.stroke_round(body, 4.0, 1.2, cx.p.text3);
    cx.c.fill_round(Rect::new(body.right() + 1.2, b.y + 3.8, 1.8, 4.4), 0.9, cx.p.text3);
    let inner = body.inset(2.4);
    cx.c.fill_round(Rect { w: (inner.w * level.clamp(0.0, 1.0)).max(2.4), ..inner }, 2.0, color);
    if charging {
        let k = Rect::centered_at(body.x + body.w / 2.0, b.y + b.h / 2.0, 11.0, 11.0);
        cx.c.icon(Icon::Bolt, k, cx.p.on(color));
    }
}

fn clock(cx: &mut Cx, mut r: Rect) {
    let (p, l, h24) = (cx.p, &cx.now.local, cx.s.config.clock_24h);
    // La caja de la letra trae aire arriba: se sube para que los números arranquen con las tarjetas.
    let mut line = r.cut_top(48.0).offset(-2.5, -3.0);
    // Con «p. m.» y el personaje no cabe a su tamaño.
    let buddy = cx.s.config.style.buddy;
    let t = cx.t(if buddy && !h24 { 43.0 } else { 52.0 }, p.text).weight(Weight::Semibold).tabular();
    let s = fmt::time(l, h24);
    let w = cx.c.measure(&s, 200.0, &t).0;
    cx.c.text(&s, line.cut_left(w), &t);
    let half = fmt::meridiem(l, h24);
    if !half.is_empty() {
        cx.c.text(half, Rect::new(line.x + 6.0, line.y + 25.0, 50.0, 18.0), &cx.t(12.0, p.text2).weight(Weight::Medium));
    }
    if buddy {
        let b = Rect::new(r.right() - 48.0, line.y + 2.0, 48.0, 48.0);
        cx.ui.buddy.draw(cx.c, b);
        cx.button_hit(id("personaje", 0), b, Cmd::Style(Order::Poke));
        cx.focus_ring(id("personaje", 0), b, 14.0);
    }
    r.cut_top(5.0);
    cx.c.text(&fmt::long_date(l), r.cut_top(19.0), &cx.t(13.0, p.text2));
    r.cut_top(9.0);
    if let Some(b) = cx.s.battery {
        let mut row = r.cut_top(18.0);
        let low = b.percent <= 20 && !b.charging;
        let c = if low { p.danger } else if b.charging { p.good } else { p.text2 };
        battery(cx, row.cut_left(25.0), b.percent as f32 / 100.0, b.charging, c);
        row.cut_left(8.0);
        let rest = match (b.charging, b.minutes_left) {
            (true, _) => " · cargando".to_owned(),
            (_, Some(m)) => format!(" · quedan {}", fmt::duration(m as u64 * 60)),
            _ => String::new(),
        };
        let t = cx.t(12.0, p.text2).tabular();
        cx.c.text(&format!("{} %{rest}", b.percent), row, &t);
    }
    // Abajo, lo próximo y encima el clima.
    let card = r.cut_bottom(46.0);
    if !cx.s.config.offline {
        r.cut_bottom(6.0);
        super::weather::card(cx, r.cut_bottom(46.0));
    }
    let key = id("proximo", 0);
    let h = cx.heat(key);
    cx.c.fill_round(card, 13.0, p.fill.mix(p.fill2, h));
    let mut k = card;
    k.cut_left(12.0);
    let icon = k.cut_left(20.0);
    k.cut_left(10.0);
    k.cut_right(10.0);
    // Lo que ya venció y nadie ha atendido va antes que lo siguiente.
    let next = cx.s.reminders.iter().min_by_key(|r| (!r.fired, r.due));
    let fired = next.is_some_and(|r| r.fired);
    let (i, c, title, sub) = match next {
        Some(r) if r.fired => (if r.is_timer { Icon::Timer } else { Icon::Bell }, p.warn, timers::label(r), timers::overdue(r, cx.now)),
        Some(r) if r.is_timer => (Icon::Timer, p.accent, timers::label(r), format!("Quedan {}", fmt::countdown(cx.now.left(r.due)))),
        Some(r) => (Icon::Bell, p.accent, timers::label(r), fmt::when(r.due, cx.now.secs(), h24)),
        None => (Icon::Timer, p.text3, "Nada programado".into(), "Crear un temporizador".into()),
    };
    cx.c.icon(i, icon.centered(19.0, 19.0), c);
    let mut two = k.centered(k.w, 33.0);
    cx.c.text(&title, two.cut_top(17.0), &cx.t(12.5, p.text).weight(Weight::Medium));
    cx.c.text(&sub, two, &cx.t(11.5, if fired { p.warn } else { p.text2 }).tabular());
    cx.focus_ring(key, card, 13.0);
    cx.button_hit(key, card, Cmd::Go(View::Timers));
}

fn music(cx: &mut Cx, r: Rect) {
    let Some(m) = &cx.s.media else { return };
    let p = cx.p;
    let key = id("inicio-musica", 0);
    let h = cx.heat(key);
    cx.c.fill_round(r, crate::ui::RADIUS, p.fill.mix(p.fill2, h * 0.6));
    cx.button_hit(key, r, Cmd::Go(View::Media));
    cx.focus_ring(key, r, crate::ui::RADIUS);
    let mut k = r.inset(8.0);
    super::media::art(cx, k.cut_left(44.0), 9.0);
    k.cut_left(12.0);
    let mut b = k.cut_right(104.0);
    k.cut_right(8.0);
    let mut two = k.centered(k.w, 36.0);
    cx.c.text(&m.title, two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Semibold));
    cx.c.text(if m.artist.is_empty() { &m.app } else { &m.artist }, two, &cx.t(12.0, p.text2));
    let dim = |on: bool| if on { p.text } else { p.text3.alpha(0.5) };
    let play = if m.playing { Icon::Pause } else { Icon::Play };
    let mut cell = || b.cut_left(34.0).centered(34.0, 34.0);
    let (a, c, d) = (cell(), cell(), cell());
    cx.icon_button(id("i-ant", 0), a, Icon::Previous, 17.0, dim(m.can_previous), Cmd::Act(Action::Previous));
    cx.icon_button(id("i-play", 0), c, play, 21.0, p.text, Cmd::Act(Action::PlayPause));
    cx.icon_button(id("i-sig", 0), d, Icon::Next, 17.0, dim(m.can_next), Cmd::Act(Action::Next));
    cx.tip(id("i-ant", 0), a, "Anterior");
    cx.tip(id("i-play", 0), c, if m.playing { "Pausar" } else { "Reproducir" });
    cx.tip(id("i-sig", 0), d, "Siguiente");
}

fn todos(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    cx.card(r);
    let mut k = r.inset(6.0);
    let field = k.cut_bottom(32.0);
    k.cut_bottom(4.0);
    let list = &cx.s.config.todos;
    if list.is_empty() {
        let t = cx.t(12.5, p.text2).center();
        cx.c.text("Sin pendientes. Escribe el primero aquí abajo.", k, &t);
    } else {
        const ROW: f32 = 28.0;
        cx.scroll(id("pendientes", 0), k, list.len() as f32 * ROW, true, |cx, body| {
            for (i, (t, row)) in list.iter().zip(body.rows(list.len(), 0.0)).enumerate() {
                let key = id("pendiente", i as u64);
                cx.button_hit(key, row, Cmd::ToggleTodo(i));
                cx.removable(key, Cmd::RemoveTodo(i));
                if cx.unseen(row) {
                    continue;
                }
                let h = cx.heat(key).max(cx.heat(key ^ 1));
                cx.c.fill_round(row.inset_xy(0.0, 1.0), 9.0, p.fill2.alpha(h * 0.7));
                cx.focus_ring(key, row.inset_xy(3.0, 3.0), 8.0);
                let mut k = row;
                k.cut_left(8.0);
                let v = cx.ui.anim(key ^ 2, t.done as u32 as f32, 0.22);
                let b = cx.c.snap_rect(k.cut_left(16.0).centered(16.0, 16.0));
                cx.c.stroke_round(b, 5.0, 1.4, p.text3.alpha(1.0 - v));
                cx.c.fill_round(b, 5.0, p.accent.alpha(v));
                cx.c.icon(Icon::Check, b.centered(12.0, 12.0), p.on_accent.alpha(v));
                k.cut_left(9.0);
                k.cut_right(if h > 0.01 { 32.0 } else { 8.0 });
                let style = cx.t(13.0, p.text.mix(p.text3, v));
                cx.c.text(&t.text, k, &style);
                if v > 0.01 {
                    let w = cx.c.measure(&t.text, k.w, &style).0;
                    let y = cx.c.snap(k.y + k.h / 2.0 + 0.5);
                    cx.c.fill_round(Rect::new(k.x, y, w * v, 1.0), 0.0, p.text3);
                }
                if h > 0.01 {
                    let x = Rect::new(row.right() - 28.0, row.y, 28.0, row.h);
                    cx.owner = Some(key);
                    cx.icon_button(key ^ 1, x, Icon::Trash, 14.0, p.text3.alpha(h), Cmd::RemoveTodo(i));
                    cx.owner = None;
                    cx.tip(key ^ 1, x, "Borrar");
                }
            }
        });
    }
    cx.field(FieldId::Todo, field, Icon::Plus, "Agregar un pendiente");
}

/// Qué es cada botón de Inicio, y si está encendido.
pub fn quick(q: Quick, s: &State) -> (Icon, &'static str, Cmd, bool) {
    let act = |icon, name, a| (icon, name, Cmd::Act(a), false);
    match q {
        Quick::Region => act(Icon::Snip, "Capturar región", Action::Snip),
        Quick::Convert => (Icon::Convert, "Convertir archivos", Cmd::PickFiles, false),
        Quick::Mic if s.audio.mic_muted => (Icon::MicOff, "Activar micrófono", Cmd::Act(Action::ToggleMic), true),
        Quick::Mic => act(Icon::Mic, "Silenciar micrófono", Action::ToggleMic),
        Quick::Mute if s.audio.muted => (Icon::SpeakerOff, "Quitar silencio", Cmd::Act(Action::ToggleMute), true),
        Quick::Mute => act(Icon::Speaker, "Silenciar", Action::ToggleMute),
        Quick::Tuck => act(Icon::Tuck, "Esconder la isla", Action::Tuck(true)),
        Quick::Picker => act(Icon::Picker, "Cuentagotas", Action::PickColor),
        Quick::Record => act(Icon::Record, "Grabar pantalla", Action::Record),
        Quick::Command => act(Icon::Search, "Barra de comandos", Action::CommandBar),
        Quick::ReadText => act(Icon::Text, "Leer texto de la pantalla", Action::ReadText),
        Quick::Screen => (Icon::Screen, "Capturar la pantalla", Cmd::Extra(Do::Screen), false),
        Quick::Code => (Icon::Qr, "Leer un código QR", Cmd::Extra(Do::ReadCode), false),
        Quick::Voice => (Icon::Voice, "Mantén pulsado para hablar", Cmd::Extra(Do::Listen), s.extra.voice.held),
    }
}

/// Botones y programas elegidos por el usuario. Se reordenan arrastrándolos.
fn tools(cx: &mut Cx, mut r: Rect) {
    const CELL: f32 = 40.0;
    let (p, s) = (cx.p, cx.s);
    cx.c.fill_round(r, 12.0, p.fill);
    r = r.inset(3.0);
    let mut later = None;
    let buttons: Vec<_> = s.config.home_buttons.iter().copied().enumerate().collect();
    for (at, q) in buttons.iter().copied() {
        let (icon, name, cmd, on) = quick(q, s);
        let slot = r.cut_left(CELL);
        let key = id("rapido", q as u64);
        let draw = move |cx: &mut Cx| {
            let b = cx.slide_into(SortList::Home, key, slot).centered(CELL - 4.0, slot.h);
            let h = cx.heat(key);
            cx.c.fill_round(b, 9.0, p.fill2.alpha(h));
            cx.c.icon(icon, b.centered(18.0, 18.0), if on { p.warn } else { p.text2.mix(p.text, h) });
            cx.focus_ring(key, b, 9.0);
        };
        cx.hit(key, slot, Kind::Sort { list: SortList::Home, at, cmd });
        cx.tip(key, slot, name);
        // El que va en la mano, encima de los demás.
        if cx.ui.sorting.is_some_and(|k| k.id == key) { later = Some(draw) } else { draw(cx) }
    }
    if let Some(draw) = later {
        draw(cx);
    }
    if s.config.favorites.is_empty() {
        return;
    }
    if !buttons.is_empty() {
        cx.c.fill_round(r.cut_left(9.0).centered(1.0, 18.0), 0.0, p.line);
    }
    let mut later = None;
    for (at, path) in s.config.favorites.iter().enumerate() {
        let key = id("favorito", id(&path.to_string_lossy(), 0));
        let slot = r.cut_left(CELL);
        if slot.w < CELL {
            break;
        }
        let draw = move |cx: &mut Cx| {
            let b = cx.slide_into(SortList::Favorites, key, slot).centered(CELL - 4.0, slot.h);
            let h = cx.heat(key);
            cx.c.fill_round(b, 9.0, p.fill2.alpha(h));
            match s.icons.get(path) {
                Some(Some(i)) => cx.c.image(i, b.centered(20.0, 20.0), 4.0),
                _ => cx.c.icon(Icon::Open, b.centered(17.0, 17.0), p.text2.mix(p.text, h)),
            }
            if s.hub.open.contains(path) {
                cx.c.circle((b.center().0, b.bottom() - 2.0), 1.8, p.accent);
            }
            cx.focus_ring(key, b, 9.0);
        };
        cx.hit(key, slot, Kind::Sort { list: SortList::Favorites, at, cmd: Cmd::Launch(path.clone()) });
        cx.tip(key, slot, &app_name(path));
        if cx.ui.sorting.is_some_and(|k| k.id == key) { later = Some(draw) } else { draw(cx) }
    }
    if let Some(draw) = later {
        draw(cx);
    }
}
/// "Bloc de notas" y no "Bloc de notas.lnk".
pub fn app_name(p: &std::path::Path) -> String {
    p.file_stem().map_or_else(|| file_name(p), |s| s.to_string_lossy().into_owned())
}
