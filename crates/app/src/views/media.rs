//! Música: portada, avance y controles. El color lo pone la portada.
use crate::{state::State, fmt, ui::{id, Cmd, Cx, Slide}};
use islet_core::{Action, MediaState};
use islet_gfx::{Color, Icon, Rect, Weight};
use std::time::Duration;

const ART: f32 = 148.0;

pub fn height(_: &State) -> f32 {
    ART + 4.0
}
/// Posición en este instante: la última informada más lo que ha corrido.
pub fn position(m: &MediaState, now: std::time::Instant) -> Duration {
    let run = m.sampled_at.filter(|_| m.playing).map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
    let p = m.position + run;
    if m.duration.is_zero() { p } else { p.min(m.duration) }
}
pub fn art(cx: &Cx, r: Rect, radius: f32) {
    match cx.s.media.as_ref().and_then(|m| m.art.as_ref()) {
        Some(a) => cx.c.image(a, r, radius),
        None => {
            cx.c.fill_round(r, radius, cx.p.accent.alpha(0.16));
            let s = (r.w * 0.44).max(13.0);
            cx.c.icon(Icon::Music, r.centered(s, s), cx.p.accent);
        }
    }
    cx.c.stroke_round(r, radius, 1.0, cx.p.edge.alpha(0.8));
}

pub fn draw(cx: &mut Cx, r: Rect) {
    let p = cx.p;
    let Some(m) = &cx.s.media else {
        cx.empty(r, Icon::Music, "Nada sonando", "Pon música o un video en cualquier programa y aquí tendrás la portada y los controles.");
        return;
    };
    let color = p.cover(m.accent);
    let mut k = Rect { h: ART, ..r };
    let cover = k.cut_left(ART);
    let (gx, gy) = cover.center();
    cx.c.glow((gx, gy), 250.0, color.alpha(if p.dark { 0.20 } else { 0.16 }));
    cx.c.shadow(cover.offset(0.0, 6.0).inset(4.0), 18.0, 26.0, Color::BLACK.alpha(if p.dark { 0.45 } else { 0.22 }));
    art(cx, cover, 18.0);
    k.cut_left(22.0);

    // Origen y volumen, arriba.
    let mut top = k.cut_top(24.0);
    let vol = top.cut_right(116.0);
    volume(cx, vol, color);
    top.cut_right(12.0);
    cx.c.text(&m.app, top, &cx.t(11.5, p.text3).weight(Weight::Medium));
    k.cut_top(5.0);
    cx.c.text(&m.title, k.cut_top(27.0), &cx.t(20.0, p.text).weight(Weight::Semibold));
    cx.c.text(&m.artist, k.cut_top(20.0), &cx.t(13.5, p.text2));

    let bottom = k.cut_bottom(42.0);
    seek(cx, k.centered(k.w, 20.0).offset(0.0, 1.0), m, color);

    let dim = |on: bool| if on { p.text } else { p.text3.alpha(0.5) };
    let mid = bottom.centered(42.0, 42.0);
    let key = id("m-play", 0);
    let h = cx.heat(key);
    cx.c.circle(mid.center(), 21.0 + h, color.mix(if p.dark { Color::WHITE } else { Color::BLACK }, h * 0.12));
    cx.c.icon(if m.playing { Icon::Pause } else { Icon::Play }, mid.centered(23.0, 23.0), p.on(color));
    cx.focus_ring(key, mid, 21.0);
    cx.button_hit(key, mid, Cmd::Act(Action::PlayPause));
    cx.tip(key, mid, if m.playing { "Pausar" } else { "Reproducir" });
    let side = |dx: f32| Rect::centered_at(mid.center().0 + dx, mid.center().1, 38.0, 38.0);
    cx.icon_button(id("m-ant", 0), side(-56.0), Icon::Previous, 21.0, dim(m.can_previous), Cmd::Act(Action::Previous));
    cx.icon_button(id("m-sig", 0), side(56.0), Icon::Next, 21.0, dim(m.can_next), Cmd::Act(Action::Next));
    cx.tip(id("m-ant", 0), side(-56.0), "Anterior");
    cx.tip(id("m-sig", 0), side(56.0), "Siguiente");
    super::music_b::extras(cx, bottom, m, color);
}

fn volume(cx: &mut Cx, mut r: Rect, color: Color) {
    let a = &cx.s.audio;
    let icon = if a.muted || a.volume <= 0.0 { Icon::SpeakerOff } else { Icon::Speaker };
    let b = r.cut_left(28.0).centered(28.0, 28.0);
    cx.icon_button(id("m-mudo", 0), b, icon, 16.0, cx.p.text2, Cmd::Act(Action::ToggleMute));
    cx.tip(id("m-mudo", 0), b, if a.muted { "Quitar silencio" } else { "Silenciar" });
    r.cut_left(5.0);
    r.cut_right(1.0);
    cx.slider(id("m-vol", 0), r, if a.muted { 0.0 } else { a.volume }, color, Some(Slide::Volume));
}

fn seek(cx: &mut Cx, mut r: Rect, m: &MediaState, color: Color) {
    let t = cx.t(11.5, cx.p.text2).tabular();
    let total = m.duration.as_secs();
    if total == 0 {
        cx.c.text("En vivo", r, &t.color(color).weight(Weight::Semibold));
        return;
    }
    let real = position(m, cx.now.inst).as_secs_f32() / m.duration.as_secs_f32();
    let f = cx.ui.seek.unwrap_or(real);
    let w = if total >= 3600 { 48.0 } else { 34.0 };
    cx.c.text(&fmt::track((f * total as f32) as u64), r.cut_left(w), &t);
    cx.c.text(&fmt::track(total), r.cut_right(w), &t.end());
    let r = r.inset_xy(4.0, 0.0);
    cx.slider(id("m-pos", 0), r, f, color, m.can_seek.then_some(Slide::Seek));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn avanza_solo_si_suena() {
        let t = Instant::now();
        let mut m = MediaState { playing: true, position: Duration::from_secs(10), duration: Duration::from_secs(20), sampled_at: Some(t), ..Default::default() };
        assert_eq!(position(&m, t + Duration::from_secs(5)), Duration::from_secs(15));
        assert_eq!(position(&m, t + Duration::from_secs(50)), Duration::from_secs(20));
        m.playing = false;
        assert_eq!(position(&m, t + Duration::from_secs(5)), Duration::from_secs(10));
    }
}
