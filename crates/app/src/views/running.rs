//! Lo que está pasando en la PC, encima de las gráficas de Sistema: descargas, trabajos largos y quién escucha o mira.
use crate::{hub::{activity::{rate, size}, HubOut}, state::State, ui::{id, Cmd, Cx, Look, RADIUS}};
use islet_gfx::{Color, Icon, Rect, Weight};

const ROW: f32 = 40.0;
const GAP: f32 = 6.0;
/// Las demás, desplazando: las gráficas no se mueven de su sitio.
const SHOWN: usize = 2;

fn count(s: &State) -> usize {
    let h = &s.hub;
    h.downloads.len() + h.jobs.len() + !h.using.camera.is_empty() as usize + !h.using.microphone.is_empty() as usize
}
pub fn height(s: &State) -> f32 {
    count(s).min(SHOWN) as f32 * (ROW + GAP)
}

/// Corta lo suyo de arriba de `r`.
pub fn draw(cx: &mut Cx, r: &mut Rect) {
    let (p, h, n) = (cx.p, &cx.s.hub, count(cx.s));
    if n == 0 {
        return;
    }
    let mut view = r.cut_top(height(cx.s));
    view.cut_bottom(GAP);
    // En una lista corta que no llega al borde de la isla, el margen de abajo no es suyo.
    cx.scroll(id("en-curso", 0), view, n as f32 * (ROW + GAP) - GAP, true, |cx, mut body| {
        let mut next = || {
            let r = body.cut_top(ROW);
            body.cut_top(GAP);
            r
        };
        for (icon, c, what, list) in [(Icon::Video, p.good, "usa la cámara", &h.using.camera), (Icon::Mic, p.warn, "usa el micrófono", &h.using.microphone)] {
            let Some(first) = list.first() else { continue };
            let name = if first.program.name.is_empty() { "Un programa" } else { &first.program.name };
            let more = if list.len() > 1 { format!(" y {} más", list.len() - 1) } else { String::new() };
            line(cx, next(), icon, c, &format!("{name}{more}"), what, None);
        }
        for j in &h.jobs {
            let k = line(cx, next(), Icon::Chart, p.accent, &j.program, &format!("{} %", j.percent), Some((id("trabajo-ver", j.window as u64), "Ver", HubOut::Bring(j.window).into())));
            meter(cx, k, j.percent as f32 / 100.0);
        }
        for d in &h.downloads {
            let sub = if d.stalled { format!("{} · En pausa o sin conexión", size(d.bytes)) } else { format!("{} · {}", size(d.bytes), rate(d.speed)) };
            line(cx, next(), Icon::Download, if d.stalled { p.text3 } else { p.accent }, d.name.as_deref().unwrap_or("Descargando"), &sub, None);
        }
    });
}

fn meter(cx: &mut Cx, r: Rect, f: f32) {
    let bar = Rect::new(r.x + 13.0, r.bottom() - 4.5, r.w - 26.0, 2.0);
    cx.c.fill_round(bar, 1.0, cx.p.fill2);
    cx.c.fill_round(Rect { w: bar.w * f.clamp(0.0, 1.0), ..bar }, 1.0, cx.p.accent);
}
fn line(cx: &mut Cx, r: Rect, icon: Icon, c: Color, title: &str, sub: &str, button: Option<(u64, &str, Cmd)>) -> Rect {
    let p = cx.p;
    cx.c.fill_round(r, RADIUS - 2.0, p.fill);
    let mut k = r.inset_xy(13.0, 0.0);
    cx.c.icon(icon, k.cut_left(17.0), c);
    k.cut_left(10.0);
    if let Some((key, label, cmd)) = button {
        let w = cx.button_width(label, None);
        cx.button(key, k.cut_right(w).offset(7.0, 0.0).centered(w, 28.0), label, None, Look::Ghost, cmd);
    }
    let t = cx.t(12.0, p.text2).tabular().end();
    let w = cx.c.measure(sub, 240.0, &t).0 + 1.0;
    cx.c.text(sub, k.cut_right(w), &t);
    k.cut_right(12.0);
    cx.c.text(title, k, &cx.t(12.5, p.text).weight(Weight::Medium));
    r
}
