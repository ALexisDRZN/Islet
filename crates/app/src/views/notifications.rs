//! Notificaciones de Windows. Apagadas hasta que el usuario las activa; viven solo en memoria.
use crate::{fmt, state::State, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_gfx::{Icon, Rect, Weight};
use islet_live::notifications::{Access, Notification};
use std::time::UNIX_EPOCH;

const ROW: f32 = 54.0;
const GAP: f32 = 6.0;
const HEAD: f32 = 28.0 + 8.0;

pub fn height(s: &State) -> f32 {
    match (s.config.notifications, s.notes.access, s.notes.list.len()) {
        (true, Some(Access::Allowed), n) if n > 0 => (HEAD + n as f32 * (ROW + GAP) - GAP).min(super::MAX_BODY),
        (true, Some(Access::Allowed), _) => HEAD + 156.0,
        _ => 206.0,
    }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    if !cx.s.config.notifications {
        let on = cx.set(|c| c.notifications = true);
        return cx.empty_with(
            r,
            Icon::Bell,
            "Tus notificaciones, también aquí",
            "Islet avisa cuando llega una y junta las de todos tus programas. Se quedan en la memoria de tu PC: no se guardan ni se envían a ningún lado.",
            vec![("Activar", None, Look::Primary, on)],
        );
    }
    let off = cx.set(|c| c.notifications = false);
    match cx.s.notes.access {
        Some(Access::Allowed) => {}
        None => {
            let (x, y) = r.center();
            cx.spinner((x, y - 14.0), 13.0);
            return cx.c.text("Preguntando a Windows…", Rect::new(r.x, y + 12.0, r.w, 22.0), &cx.t(12.5, p.text2).center());
        }
        Some(Access::NotAsked) => {
            return cx.empty_with(
                r,
                Icon::Shield,
                "Falta el permiso de Windows",
                "Al pulsar el botón, Windows te pregunta si Islet puede leer tus notificaciones. Si dices que no, lo demás sigue igual y después solo se cambia en Configuración.",
                vec![("Pedir permiso", None, Look::Primary, Cmd::AskAccess), super::quiet_button("Ahora no", off)],
            )
        }
        Some(Access::Denied) => {
            return cx.empty_with(
                r,
                Icon::Shield,
                "Windows no dio permiso",
                "Para activarlas abre Configuración › Privacidad y seguridad › Notificaciones y enciende Islet. Aquí aparecen solas.",
                vec![("Abrir Configuración", Some(Icon::Open), Look::Primary, Cmd::AccessSettings), super::quiet_button("Dejarlas apagadas", off)],
            )
        }
        Some(Access::Unavailable) => {
            return cx.empty_with(r, Icon::Bell, "No disponible en este Windows", "Esta versión no permite que otros programas lean las notificaciones.", vec![("Apagar", None, Look::Soft, off)])
        }
    }

    let list = &cx.s.notes.list;
    let mut bar = r.cut_top(28.0);
    r.cut_top(HEAD - 28.0);
    let b = bar.cut_right(28.0);
    cx.icon_button(id("n-apagar", 0), b, Icon::Power, 15.0, p.text3, off);
    cx.tip(id("n-apagar", 0), b, "Apagar notificaciones");
    bar.cut_right(2.0);
    if !list.is_empty() {
        cx.wipe_button(id("n-vaciar", 0), &mut bar, Cmd::ClearNotes);
    }
    bar.cut_left(2.0);
    let title = if list.is_empty() { "Notificaciones".into() } else { fmt::count(list.len(), "notificación", "notificaciones") };
    let t = cx.t(13.0, p.text).weight(Weight::Semibold);
    let w = cx.c.measure(&title, 200.0, &t).0;
    cx.c.text(&title, bar.cut_left(w), &t);
    bar.cut_left(8.0);
    if cx.s.notes.quiet {
        cx.tag(&mut bar, "No molestar", p.warn);
    } else if !list.is_empty() {
        cx.c.text("Clic para abrir el programa", bar, &cx.t(12.0, p.text3));
    }
    if list.is_empty() {
        let hint = if cx.s.notes.quiet { "«No molestar» está activo en Windows: las nuevas llegan aquí sin aviso." } else { "Cuando llegue una la verás en la isla." };
        return cx.empty(r, Icon::Bell, "Nada pendiente", hint);
    }
    let n = list.len();
    cx.scroll(id("notificaciones", 0), r, n as f32 * (ROW + GAP) - GAP, false, |cx, body| {
        for (n, b) in list.iter().zip(body.rows(n, GAP)) {
            row(cx, n, b);
        }
    });
}

fn row(cx: &mut Cx, n: &Notification, r: Rect) {
    let p = cx.p;
    let key = id("aviso-windows", n.id as u64);
    let del = key ^ 1;
    cx.button_hit(key, r, Cmd::OpenNote(n.id));
    cx.removable(key, Cmd::RemoveNote(n.id));
    if cx.unseen(r) {
        return;
    }
    let h = cx.heat(key).max(cx.heat(del));
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.8));
    cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
    let mut k = r.inset_xy(12.0, 0.0);
    let b = k.cut_left(30.0).centered(30.0, 30.0);
    match &n.icon {
        Some(i) => cx.c.image(i, b, 7.0),
        None => {
            cx.c.fill_round(b, 9.0, p.accent.alpha(0.14));
            cx.c.icon(Icon::Bell, b.centered(17.0, 17.0), p.accent);
        }
    }
    k.cut_left(12.0);
    let x = k.cut_right(28.0).centered(28.0, 28.0).offset(4.0, 0.0);
    cx.owner = Some(key);
    cx.icon_button(del, x, Icon::Close, 13.0, p.text3, Cmd::RemoveNote(n.id));
    cx.owner = None;
    cx.tip(del, x, "Descartar");
    k.cut_right(8.0);
    let at = n.at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let side = format!("{} · {}", n.app, fmt::ago(cx.now.secs().saturating_sub(at)));
    let mut two = k.centered(k.w, 36.0);
    let mut top = two.cut_top(18.0);
    let t = cx.t(11.0, p.text3).end();
    let w = cx.c.measure(&side, 190.0, &t).0;
    cx.c.text(&side, top.cut_right(w), &t);
    top.cut_right(12.0);
    let (title, body) = if n.title.is_empty() { (&n.body, "") } else { (&n.title, n.body.as_str()) };
    cx.c.text(title, top, &cx.t(13.0, p.text).weight(Weight::Semibold));
    cx.c.text(&body.replace(['\n', '\r'], " "), two, &cx.t(12.0, p.text2));
}
