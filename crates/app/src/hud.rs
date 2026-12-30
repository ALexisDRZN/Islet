//! Contador de FPS sobre un juego, y la grabación cuando la isla está escondida: una cápsula chica que no recibe clics ni
//! toma el teclado.
use crate::{state::State, state_b::{clock, Recording}, theme::Palette};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};

/// Ventana con sitio para la cápsula más ancha y su sombra.
pub const SIZE: (f32, f32) = (260.0, 52.0);
const H: f32 = 30.0;

/// `side`: -1 pegada a la izquierda, 0 centrada, 1 a la derecha.
pub fn draw(c: &Canvas, s: &State, p: &Palette, side: f32) {
    let game = s.fps.game();
    // Texto, si graba en este momento y si el micrófono está abierto.
    let tape = s.extra.recording.map(|r| match r {
        Recording::On(q) => (clock(q.elapsed), !q.paused, q.microphone),
        Recording::Starting => ("Preparando…".into(), false, false),
    });
    if game.is_none() && tape.is_none() {
        return;
    }
    // Sobre un juego puede haber cualquier cosa detrás: siempre letra clara en cápsula oscura.
    let (ink, soft) = (Color::hex(0xF3F5F6), Color::hex(0xB4BAC1));
    let accent = if p.dark && p.accent.contrast(Color::hex(0x0C0D0F)) >= 4.5 { p.accent } else { Color::hex(0x74E4BC) };
    let big = Text::new(15.0, ink).weight(Weight::Semibold).tabular();
    let small = Text::new(11.5, soft).weight(Weight::Medium).tabular();
    let red = Color::hex(0xFF6B60);
    let mut parts: Vec<(String, Text, f32)> = Vec::new();
    // El hueco tras el tiempo lleva el micrófono.
    parts.extend(tape.iter().map(|(t, _, mic)| (t.clone(), big, if *mic { 20.0 } else { 0.0 })));
    let next = |parts: &mut Vec<(String, Text, f32)>| parts.last_mut().into_iter().for_each(|p| p.2 += 12.0);
    if let Some(g) = game {
        next(&mut parts);
        parts.extend([(format!("{}", g.rate.fps.round() as u32), big, 4.0), ("FPS".into(), small, 0.0)]);
        // Con la grabación delante no cabe todo.
        if let Some(l) = g.rate.low_1.filter(|_| tape.is_none()) {
            next(&mut parts);
            parts.push((format!("1 % {}", l.round() as u32), small, 0.0));
        }
        if let Some(t) = s.gpu.as_ref().and_then(|g| g.celsius).filter(|_| tape.is_none()) {
            next(&mut parts);
            parts.push((format!("GPU {t} °C"), small.color(if t >= 85 { Color::hex(0xFFB65C) } else { soft }), 0.0));
        }
    }
    let width: Vec<f32> = parts.iter().map(|(s, t, _)| c.measure(s, 120.0, t).0).collect();
    let w = 34.0 + width.iter().sum::<f32>() + parts.iter().map(|p| p.2).sum::<f32>() + 13.0;
    let x = 10.0 + (SIZE.0 - 20.0 - w) * (side + 1.0) / 2.0;
    let r = c.snap_rect(Rect::new(x, (SIZE.1 - H) / 2.0, w, H));
    c.shadow(r.offset(0.0, 2.0), H / 2.0, 9.0, Color::BLACK.alpha(0.35));
    c.fill_round(r, H / 2.0, Color::hex(0x0C0D0F).alpha(0.80));
    c.stroke_round(r.inset(0.5), H / 2.0 - 0.5, c.hairline(), Color::WHITE.alpha(0.14));
    let mut k = r;
    k.cut_left(11.0);
    let lead = k.cut_left(16.0);
    match &tape {
        Some((_, on, _)) => c.circle(lead.center(), 5.0, if *on { red } else { soft }),
        None => c.icon(Icon::Gamepad, lead, accent),
    }
    k.cut_left(7.0);
    for (i, ((s, t, gap), w)) in parts.iter().zip(width).enumerate() {
        c.text(s, k.cut_left(w + 1.0), t);
        let gap = k.cut_left(gap - 1.0);
        if i == 0 && tape.as_ref().is_some_and(|t| t.2) {
            c.icon(Icon::Mic, Rect { w: 14.0, x: gap.x + 5.0, ..gap }, red);
        }
    }
}
