//! Chats de IA: la página de cada empresa en una ventana propia, con su sesión aparte. Islet no lee ni toca lo que hay ahí.
use super::consent;
use crate::{app::Do, state::State, state_b::Module, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_gfx::{Color, Icon, Rect, Weight};
use islet_online::chats::{Chat, CHATS};

const ROW: f32 = 64.0;
const GAP: f32 = 8.0;
const LEFT: f32 = 40.0;

pub fn height(s: &State) -> f32 {
    // Apagado o sin internet no hay fichas, pero lo guardado se tiene que poder borrar.
    let left = if s.extra.sessions.is_empty() { 0.0 } else { LEFT };
    match (s.config.tools.chats, s.config.offline) {
        (false, _) => 200.0 + left,
        (_, true) => 190.0 + left,
        _ => 3.0 * ROW + 2.0 * GAP + 10.0 + 32.0,
    }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    if (!cx.s.config.tools.chats || cx.s.config.offline) && !cx.s.extra.sessions.is_empty() {
        leftovers(cx, r.cut_bottom(LEFT));
    }
    if !cx.s.config.tools.chats {
        return consent::page(cx, r, Module::Chats, false);
    }
    if cx.s.config.offline {
        return super::no_internet(cx, r, "Los chats son páginas de internet: hay que permitirlo.");
    }
    let foot = r.cut_bottom(32.0);
    r.cut_bottom(10.0);
    for (line, row) in CHATS.chunks(3).zip(r.rows(3, GAP)) {
        for (c, b) in line.iter().zip(row.columns(3, GAP)) {
            tile(cx, c, b);
        }
    }
    let t = cx.t(11.0, cx.p.text3).lines(2).center();
    cx.c.text("Lo que escribas ahí lo recibe esa empresa. Tu sesión queda en esta PC hasta que la borres; cada sitio va por separado y no puede descargar programas.", foot, &t);
}

/// Las sesiones que quedaron en esta PC, y cómo borrarlas todas.
fn leftovers(cx: &mut Cx, mut r: Rect) {
    r.cut_top(LEFT - 30.0);
    let x = &cx.s.extra;
    let (n, erasing) = (x.sessions.len(), !x.erasing.is_empty());
    if !erasing {
        cx.confirm(id("chat-borrar-todo", 0), &mut r, ("Borrar", "¿Borrar?"), Some(Icon::Trash), Cmd::Extra(Do::EraseChats));
        r.cut_right(8.0);
    }
    let text = match n {
        _ if erasing => "Borrando…".to_owned(),
        1 => "Queda 1 sesión guardada en esta PC".into(),
        n => format!("Quedan {n} sesiones guardadas en esta PC"),
    };
    r.cut_left(4.0);
    cx.c.text(&text, r, &cx.t(12.0, cx.p.text2));
}

/// El disco con la inicial no imita la marca de nadie.
fn hue(c: &Chat) -> Color {
    const TONES: [u32; 9] = [0x4FA38C, 0xD08A5A, 0x6C8FE8, 0x4AA3C7, 0x5C9AA8, 0x7082E0, 0x8A8F98, 0xE08B4A, 0x9A7BE0];
    Color::hex(TONES[CHATS.iter().position(|q| q.id == c.id).unwrap_or(0)])
}

fn tile(cx: &mut Cx, c: &'static Chat, r: Rect) {
    let p = cx.p;
    let x = &cx.s.extra;
    let n = CHATS.iter().position(|q| q.id == c.id).unwrap_or(0) as u64;
    let (key, out, wipe) = (id("chat", n), id("chat-fuera", n), id("chat-borrar", n));
    let (saved, open, erasing) = (x.sessions.contains(&c.id), x.chat == Some(c.id), x.erasing.contains(&c.id));
    let asking = cx.ui.asking.is_some_and(|a| a.0 == wipe);
    cx.button_hit(key, r, Cmd::Extra(Do::Chat(c)));
    let h = cx.heat(key).max(cx.heat(out)).max(cx.heat(wipe));
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let mut q = r.inset_xy(12.0, 0.0);
    // Al preguntar, el nombre necesita ese sitio.
    if !asking {
        let b = q.cut_left(30.0).centered(30.0, 30.0);
        cx.c.circle(b.center(), 15.0, hue(c).alpha(0.22));
        cx.c.text(&c.name[..1], b, &cx.t(14.0, hue(c).mix(p.text, 0.35)).weight(Weight::Bold).center());
        if open {
            cx.c.circle((b.right() - 2.0, b.y + 3.0), 4.0, p.good);
        }
        q.cut_left(10.0);
    }
    cx.owner = Some(key);
    if asking {
        let w = cx.button_width("¿Borrar?", None);
        cx.button(wipe, q.cut_right(w).offset(5.0, 0.0).centered(w, 28.0), "¿Borrar?", None, Look::Danger, Cmd::Ask(wipe, Box::new(Cmd::Extra(Do::EraseChat(c.id)))));
    } else if h > 0.02 {
        let mut small = |cx: &mut Cx, key, icon, tip: &str, cmd| {
            let b = q.cut_right(28.0).offset(6.0, 0.0).centered(28.0, 28.0);
            cx.icon_button(key, b, icon, 14.0, p.text2.alpha(h), cmd);
            cx.tip(key, b, tip);
        };
        small(cx, out, Icon::Open, "Abrir en tu navegador", Cmd::Extra(Do::ChatOutside(c)));
        if saved && !erasing {
            small(cx, wipe, Icon::Trash, "Cerrar sesión y borrar sus datos", Cmd::Ask(wipe, Box::new(Cmd::Extra(Do::EraseChat(c.id)))));
        }
    }
    cx.owner = None;
    let mut two = q.centered(q.w, 34.0);
    cx.c.text(c.name, two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Semibold));
    let sub = if erasing { "Borrando…" } else if open { "Abierto" } else if saved { "Con sesión" } else { c.company };
    cx.c.text(sub, two, &cx.t(11.5, if open { p.good } else { p.text2 }));
}
