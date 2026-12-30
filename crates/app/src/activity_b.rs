//! La isla compacta cuando se graba, se habla o termina una captura.
use crate::{activity::{Lead, Pill, Trail}, clock::Now, state::{file_name, State}, state_b::{self, Ear, Recording, Saved}, theme::Palette, ui::{Cmd, Cx, Look}, app::Do, views::View};
use islet_capture::Rgb;
use islet_core::{MediaState, Pixels};
use islet_gfx::{Color, Icon, Rect, Weight};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Saved(Saved),
    /// Una captura que solo se copió.
    Copied(Arc<Pixels>),
    /// Con su texto, y si se pudo copiar.
    Color(Rgb, String, bool),
    /// Lo que se entendió, o por qué no.
    Heard(String),
    /// Qué falló, por qué y dónde se ve entero.
    Trouble(&'static str, String, View),
}
impl Told {
    pub fn seconds(&self) -> f64 {
        match self {
            Told::Saved(_) | Told::Trouble(..) => 6.0,
            Told::Color(..) => 3.0,
            _ => 2.2,
        }
    }
    pub fn has_buttons(&self) -> bool {
        matches!(self, Told::Saved(_) | Told::Trouble(..))
    }
}
pub fn rgb(c: Rgb) -> Color {
    Color::hex((c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32)
}

/// `base`: la descripción en blanco de la compacta.
/// `badge`: círculo con icono, o el personaje si se usa (`buddy`).
pub fn told(t: &Told, p: &Palette, badge: &dyn Fn(Icon, Color) -> Lead, buddy: bool, base: Pill) -> Pill {
    let key = |k: String| format!("dicho-{k}");
    match t {
        Told::Saved(s) => {
            let video = s.thumb.is_none();
            let lead = if video { badge(Icon::Record, p.good) } else { Lead::App(s.thumb.clone(), p.good) };
            Pill {
                key: key(file_name(&s.path)), lead,
                title: if video { "Video guardado" } else { "Captura guardada" }.into(),
                sub: s.detail.clone(),
                trail: Trail::Buttons(vec![("Mostrar", Look::Soft, Cmd::RevealFile(s.path.clone())), ("Abrir", Look::Primary, Cmd::OpenFile(s.path.clone()))]),
                view: View::Capture, ..base
            }
        }
        Told::Copied(thumb) => Pill { key: key("copia".into()), lead: Lead::Art(Some(thumb.clone()), p.accent), title: "Captura copiada".into(), trail: if buddy { Trail::Buddy } else { Trail::None }, view: View::Capture, ..base },
        Told::Color(c, text, copied) => Pill {
            key: key(text.clone()), lead: Lead::Swatch(rgb(*c)), title: text.clone(),
            trail: Trail::Text(if *copied { "Copiado" } else { "Sin copiar" }.into(), if *copied { p.text2 } else { p.warn }, false),
            view: View::Capture, ..base
        },
        Told::Heard(text) => Pill { key: key(text.clone()), lead: Lead::Icon(Icon::Mic, p.accent), title: text.clone(), trail: Trail::None, ..base },
        Told::Trouble(what, why, view) => {
            Pill { key: key((*what).into()), lead: badge(Icon::Close, p.danger), title: (*what).into(), sub: why.clone(), trail: Trail::Buttons(vec![("Ver", Look::Soft, Cmd::Go(*view))]), view: *view, ..base }
        }
    }
}

/// El renglón que se canta, si se eligió verlo cerrada. Entre uno y otro, el título.
pub fn sung(s: &State, m: &MediaState, now: &Now) -> Option<String> {
    let l = s.extra.lyrics().filter(|l| s.config.tools.lyrics_compact && m.playing && l.synced)?;
    let at = l.line_at(crate::views::media::position(m, now.inst))?;
    Some(l.lines[at].text.clone()).filter(|t| !t.is_empty())
}

pub fn recording(s: &State, p: &Palette, base: Pill) -> Pill {
    let stop = ("Detener", Look::Danger, Cmd::Extra(Do::StopRecording));
    let (title, paused) = recording_text(s);
    let mut buttons = vec![stop];
    if let Some(Recording::On(q)) = s.extra.recording {
        buttons.insert(0, (if q.paused { "Seguir" } else { "Pausar" }, Look::Soft, Cmd::Extra(Do::PauseRecording(!q.paused))));
    }
    Pill { key: "graba".into(), lead: Lead::Icon(Icon::Record, if paused { p.text3 } else { p.danger }), title, title_color: if paused { p.text2 } else { p.text }, trail: Trail::Buttons(buttons), view: View::Capture, ..base }
}
/// "0:32 · 12.4 MB" y si está en pausa.
pub fn recording_text(s: &State) -> (String, bool) {
    match s.extra.recording {
        Some(Recording::On(q)) => (format!("{} · {}", state_b::clock(q.elapsed), state_b::size(q.bytes)), q.paused),
        _ => ("Preparando…".into(), true),
    }
}
/// ¿Se graba o se escucha? El punto rojo que no se puede perder.
pub fn on_tape(s: &State) -> bool {
    s.extra.recording.is_some() || s.extra.voice.ear == Ear::Listening
}
/// Lo mismo con la isla abierta, junto a la hora: también lo que se entendió.
pub fn badge(cx: &mut Cx, r: &mut Rect) {
    let (p, x) = (cx.p, &cx.s.extra);
    let (text, color) = if x.voice.ear != Ear::Idle {
        let (t, c) = voice_text(&x.voice.ear, p);
        (t.to_owned(), c)
    } else if let Some((t, _)) = &x.voice.said {
        (t.clone(), p.accent)
    } else {
        match x.recording {
            Some(Recording::On(q)) => (state_b::clock(q.elapsed), if q.paused { p.text3 } else { p.danger }),
            Some(Recording::Starting) => ("Preparando…".into(), p.text3),
            None => return,
        }
    };
    let t = cx.t(12.0, p.text).weight(Weight::Semibold).tabular();
    let wide = cx.c.measure(&text, 180.0, &t).0 + 1.0;
    let talk = x.voice.ear != Ear::Idle || x.voice.said.is_some();
    // Con muchos iconos: lo que se dice pasa un momento por encima; el tiempo pierde su fondo y, si ni así, queda el punto.
    let full = wide + 31.0;
    let b = match r.w {
        w if w >= full => r.cut_right(full).centered(full, 26.0),
        _ if talk => {
            let b = Rect::new(r.right() - full, r.y, full, r.h).centered(full, 26.0);
            r.cut_right(r.w);
            cx.c.fill_round(b.inset(-3.0), 16.0, p.bg);
            b
        }
        w if w >= wide + 15.0 => {
            let mut b = r.cut_right(wide + 15.0);
            cx.c.circle((b.x + 4.0, b.center().1), 4.0, color);
            b.cut_left(13.0);
            return cx.c.text(&text, b, &t);
        }
        _ => {
            let b = r.cut_right(r.w.min(16.0));
            return cx.c.circle(b.center(), 4.0, color);
        }
    };
    r.cut_right(4.0);
    cx.c.fill_round(b, 13.0, color.alpha(0.15));
    let mut q = b.inset_xy(10.0, 0.0);
    cx.c.circle((q.x + 2.0, q.center().1), 4.0, color);
    q.cut_left(11.0);
    cx.c.text(&text, q, &t);
}
pub fn voice(s: &State, p: &Palette, buddy: bool, base: Pill) -> Pill {
    let (title, color) = voice_text(&s.extra.voice.ear, p);
    let trail = match s.extra.voice.ear {
        _ if buddy => Trail::Buddy,
        Ear::Listening => Trail::Text("Suelta al terminar".into(), p.text2, false),
        _ => Trail::None,
    };
    let title = if buddy && s.extra.voice.ear == Ear::Listening { "Te escucho… suelta al terminar" } else { title };
    Pill { key: "voz".into(), lead: Lead::Icon(Icon::Mic, color), title: title.into(), long: true, trail, view: View::Home, ..base }
}
/// El rojo solo cuando el micrófono está abierto.
pub fn voice_text(e: &Ear, p: &Palette) -> (&'static str, Color) {
    match e {
        Ear::Idle | Ear::Opening => ("Abriendo el micrófono…", p.text3),
        Ear::Listening => ("Te escucho…", p.danger),
        Ear::Thinking => ("Un momento…", p.accent),
    }
}
