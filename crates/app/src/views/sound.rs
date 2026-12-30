//! Sonido: volumen, micrófono y salida.
use crate::{state::State, fmt, views::mixer, ui::{id, Cmd, Cx, Slide, RADIUS}};
use islet_core::Action;
use islet_gfx::{Icon, Rect, Weight};

const ROW: f32 = 36.0;
const TOP: f32 = 60.0;

pub fn height(s: &State) -> f32 {
    // Si no caben todas, la última asoma cortada: así se nota que la lista sigue.
    (TOP + 14.0 + 20.0 + mixer::height(s) + s.audio.outputs.len().max(1) as f32 * ROW).min(if s.hub.programs.is_empty() { super::LIST_BODY } else { super::MAX_BODY })
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let (p, a) = (cx.p, &cx.s.audio);
    let mut top = r.cut_top(TOP);
    let mic = top.cut_right(196.0);
    top.cut_right(8.0);

    cx.card(top);
    let mut k = top.inset_xy(12.0, 0.0);
    let b = k.cut_left(36.0).centered(36.0, 36.0);
    let key = id("s-mudo", 0);
    let icon = if a.muted || a.volume <= 0.0 { Icon::SpeakerOff } else { Icon::Speaker };
    let h = cx.heat(key);
    cx.c.fill_round(b, 11.0, if a.muted { p.danger.alpha(0.16 + 0.08 * h) } else { p.accent.alpha(0.14 + 0.08 * h) });
    cx.c.icon(icon, b.centered(20.0, 20.0), if a.muted { p.danger } else { p.accent });
    cx.focus_ring(key, b, 11.0);
    cx.button_hit(key, b, Cmd::Act(Action::ToggleMute));
    cx.tip(key, b, if a.muted { "Quitar silencio" } else { "Silenciar" });
    k.cut_left(14.0);
    let v = if a.muted { "Mudo".into() } else { fmt::percent(a.volume).to_string() };
    cx.c.text(&v, k.cut_right(54.0), &cx.t(17.0, if a.muted { p.text2 } else { p.text }).weight(Weight::Semibold).tabular().end());
    k.cut_right(10.0);
    cx.slider(id("s-vol", 0), k, if a.muted { 0.0 } else { a.volume }, p.accent, Some(Slide::Volume));

    // Micrófono: toda la tarjeta es el interruptor.
    let key = id("s-mic", 0);
    let h = cx.heat(key);
    cx.c.fill_round(mic, RADIUS, p.fill.mix(p.fill2, if a.mic_present { h } else { 0.0 }));
    let mut k = mic.inset_xy(12.0, 0.0);
    let b = k.cut_left(36.0).centered(36.0, 36.0);
    let c = match (a.mic_present, a.mic_muted, a.mic_in_use) {
        (false, ..) => p.text3,
        (_, true, _) => p.danger,
        (_, _, true) => p.warn,
        _ => p.accent,
    };
    cx.c.fill_round(b, 11.0, c.alpha(0.15));
    cx.c.icon(if a.mic_muted || !a.mic_present { Icon::MicOff } else { Icon::Mic }, b.centered(20.0, 20.0), c);
    k.cut_left(11.0);
    let mut two = k.centered(k.w, 35.0);
    cx.c.text("Micrófono", two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Medium));
    let state = match (a.mic_present, a.mic_muted, a.mic_in_use) {
        (false, ..) => "No hay ninguno",
        (_, true, true) => "Apagado, en uso",
        (_, true, _) => "Apagado",
        (_, _, true) => "Te están oyendo",
        _ => "Encendido",
    };
    cx.c.text(state, two, &cx.t(11.5, if a.mic_in_use || a.mic_muted { c } else { p.text2 }));
    if a.mic_present {
        cx.focus_ring(key, mic.inset(2.5), RADIUS - 2.5);
        cx.button_hit(key, mic, Cmd::Act(Action::ToggleMic));
    }

    r.cut_top(14.0);
    let content = mixer::height(cx.s) + 20.0 + a.outputs.len().max(1) as f32 * ROW;
    cx.scroll(id("salidas", 0), r, content, false, |cx, mut body| {
        mixer::draw(cx, &mut body);
        outputs(cx, body);
    });
}
fn outputs(cx: &mut Cx, mut r: Rect) {
    let (p, a) = (cx.p, &cx.s.audio);
    let mut head = r.cut_top(20.0);
    head.cut_left(2.0);
    cx.c.text("Salida", head.offset(0.0, -3.0), &cx.t(12.0, p.text2).weight(Weight::Semibold));
    if a.outputs.is_empty() {
        cx.c.text("Windows no encuentra ninguna salida de audio.", r.offset(2.0, -4.0), &cx.t(12.5, p.text2));
        return;
    }
    for (i, (o, row)) in a.outputs.iter().zip(r.rows(a.outputs.len(), 0.0)).enumerate() {
        let key = id("salida", i as u64);
        let h = cx.heat(key);
        let on = cx.ui.anim(key ^ 1, o.is_default as u32 as f32, 0.25);
        let b = row.inset_xy(0.0, 2.0);
        cx.c.fill_round(b, 11.0, p.fill2.alpha((h * 0.6).max(on * 0.75)));
        let mut k = b.inset_xy(12.0, 0.0);
        let low = o.name.to_lowercase();
        let head = ["audífono", "auricular", "headphone", "headset", "buds"].iter().any(|w| low.contains(w));
        cx.c.icon(if head { Icon::Headphones } else { Icon::Speaker }, k.cut_left(18.0), p.text2.mix(p.accent, on));
        k.cut_left(12.0);
        cx.c.icon(Icon::Check, k.cut_right(16.0), p.accent.alpha(on));
        k.cut_right(10.0);
        let w = if o.is_default { Weight::Medium } else { Weight::Regular };
        cx.c.text(&o.name, k, &cx.t(13.0, p.text2.mix(p.text, on.max(h))).weight(w));
        cx.focus_ring(key, b.inset(2.5), 9.0);
        cx.button_hit(key, b, if o.is_default { Cmd::Go(super::View::Sound) } else { Cmd::Act(Action::SetOutput(o.id.clone())) });
    }
}
