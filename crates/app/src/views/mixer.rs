//! Volumen de cada programa que tiene sonido, dentro de Sonido.
use crate::{fmt, hub::{state::key, HubOut, HubSlide}, state::State, ui::{id, Cx, Slide}};
use islet_gfx::{Icon, Rect, Weight};

const ROW: f32 = 36.0;
const HEAD: f32 = 20.0;

pub fn height(s: &State) -> f32 {
    if s.hub.programs.is_empty() { 0.0 } else { HEAD + s.hub.programs.len() as f32 * ROW + 10.0 }
}

/// Corta lo suyo de arriba de `k`.
pub fn draw(cx: &mut Cx, k: &mut Rect) {
    let (p, h) = (cx.p, &cx.s.hub);
    if h.programs.is_empty() {
        return;
    }
    cx.c.text("Programas", k.cut_top(HEAD).offset(2.0, -3.0), &cx.t(12.0, p.text2).weight(Weight::Semibold));
    for q in &h.programs {
        let n = key(&q.id);
        let row = k.cut_top(ROW);
        let mut b = row.inset_xy(12.0, 2.0);
        let icon = b.cut_left(20.0).centered(20.0, 20.0);
        let mute = id("mudo-programa", n);
        let at = b.cut_right(30.0).centered(30.0, 28.0).offset(6.0, 0.0);
        let cmd = HubOut::ProgramMute(q.id.clone(), !q.muted).into();
        cx.icon_button(mute, at, if q.muted { Icon::SpeakerOff } else { Icon::Speaker }, 15.0, if q.muted { p.danger } else { p.text2 }, cmd);
        cx.tip(mute, at, if q.muted { "Quitar silencio" } else { "Silenciar" });
        b.cut_right(4.0);
        let v = if q.muted { 0.0 } else { q.volume };
        let text = if q.muted { "Mudo".into() } else { fmt::percent(q.volume).to_string() };
        cx.c.text(&text, b.cut_right(36.0), &cx.t(12.0, p.text2).weight(Weight::Medium).tabular().end());
        b.cut_right(10.0);
        let bar = b.cut_right(220.0);
        cx.slider(id("programa", n), bar, v, p.accent, Some(Slide::Hub(HubSlide::Program(n))));
        if cx.unseen(row) {
            continue;
        }
        // Lo que suena, a la altura a la que se oye.
        let peak = h.peaks.get(&q.id).copied().filter(|_| q.active && !q.muted).unwrap_or(0.0);
        let peak = cx.ui.anim(id("nivel-programa", n), peak.clamp(0.0, 1.0), 0.10);
        cx.c.fill_round(Rect::new(bar.x, bar.y + bar.h / 2.0 + 6.5, bar.w * v * peak, 2.0), 1.0, p.good.alpha(0.9));
        match &q.icon {
            Some(i) => cx.c.image(i, icon, 4.0),
            None => cx.c.icon(if q.system { Icon::Bell } else { Icon::Music }, icon.centered(17.0, 17.0), p.text2),
        }
        b.cut_left(12.0);
        b.cut_right(12.0);
        cx.c.text(&q.name, b, &cx.t(13.0, if q.active { p.text } else { p.text2 }));
    }
    k.cut_top(10.0);
}
