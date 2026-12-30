//! Música, fotos, volumen por programa y programas favoritos.
use crate::{model::{Action, App, Channel, Kind, Size}, spectrum::BANDS, time::track, ui::{Cmd, Cx, Hit, How, PAD, RADIUS}};
use islet_core::{MediaState, Pixels};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};
use std::sync::Arc;

pub const PHOTO_FADE: f32 = 0.8;

// --- Música ---

fn art(c: &Canvas, x: &Cx, m: &MediaState, r: Rect, radius: f32) {
    match &m.art {
        Some(a) => c.image(a, r, radius),
        None => {
            c.fill_round(r, radius, x.p.fill2);
            let k = r.w.min(r.h) * 0.38;
            c.icon(Icon::Music, r.centered(k, k), x.p.text2);
        }
    }
}
fn bars(c: &Canvas, x: &Cx, r: Rect, n: usize, color: Color, playing: bool) {
    for (i, b) in r.columns(n, (r.w / n as f32 * 0.42).max(2.0)).enumerate() {
        let (from, to) = (i * BANDS / n, ((i + 1) * BANDS / n).max(i * BANDS / n + 1));
        let v = if playing { x.live.bands.0[from..to].iter().sum::<f32>() / (to - from) as f32 } else { 0.0 };
        let h = (r.h * v).max(b.w.min(4.0));
        c.fill_round(Rect::new(b.x, r.center().1 - h / 2.0, b.w, h), b.w / 2.0, color.alpha(if v > 0.02 { 1.0 } else { 0.45 }));
    }
}
fn position(x: &mut Cx, m: &MediaState) -> f32 {
    let run = if m.playing { m.sampled_at.map_or(0.0, |s| x.now.inst.saturating_duration_since(s).as_secs_f64()) } else { 0.0 };
    let p = (m.position.as_secs_f64() + run).min(m.duration.as_secs_f64());
    if m.playing && !m.duration.is_zero() {
        x.wake(1.0 - p % 1.0 + 0.01);
    }
    p as f32
}
fn controls(c: &Canvas, x: &mut Cx, m: &MediaState, o: (f32, f32), gap: f32, d: f32, color: Color) {
    if m.can_previous {
        x.button(c, (o.0 - gap, o.1), d * 0.84, Icon::Previous, Cmd::Act(Action::Previous), None);
    }
    x.button(c, o, d, if m.playing { Icon::Pause } else { Icon::Play }, Cmd::Act(Action::PlayPause), Some(color));
    if m.can_next {
        x.button(c, (o.0 + gap, o.1), d * 0.84, Icon::Next, Cmd::Act(Action::Next), None);
    }
}
pub fn music(c: &Canvas, x: &mut Cx, all: Rect) {
    x.hit(all, Cmd::Act(Action::Open(Kind::Music)));
    let r = all.inset(PAD);
    let d = x.d;
    let Some(m) = &d.media else { return x.empty(c, r, Icon::Music, "Pon música y aparecerá aquí") };
    let color = x.p.cover(m.accent);
    let title = Text::new(14.0, x.p.text).weight(Weight::Semibold);
    let progress = |c: &Canvas, x: &mut Cx, r: Rect, times: bool| {
        if m.duration.is_zero() {
            return;
        }
        let p = position(x, m);
        x.bar(c, Rect::new(r.x, r.y, r.w, 4.0), p / m.duration.as_secs_f32(), color);
        if times {
            let t = Text::new(11.0, x.p.text2).tabular();
            c.text(&track(p as u64), Rect::new(r.x, r.y + 8.0, 60.0, 16.0), &t);
            c.text(&track(m.duration.as_secs()), Rect::new(r.right() - 60.0, r.y + 8.0, 60.0, 16.0), &t.end());
        }
    };
    let show = x.o.visualizer;
    match x.size {
        Size::S => {
            art(c, x, m, all, RADIUS);
            // La portada manda: el texto va sobre una sombra propia, igual en todos los temas.
            c.clip_round(all, RADIUS, |c| c.fill_gradient(Rect::new(all.x, all.y + 40.0, all.w, all.h - 40.0), 0.0, Color::BLACK.alpha(0.0), Color::BLACK.alpha(0.82), 90.0));
            c.text(&m.title, Rect::new(r.x, r.bottom() - 34.0, r.w - 42.0, 18.0), &title.size_of(13.0).color(Color::WHITE));
            c.text(&m.artist, Rect::new(r.x, r.bottom() - 16.0, r.w - 42.0, 16.0), &Text::new(11.0, Color::WHITE.alpha(0.86)));
            x.button(c, (r.right() - 17.0, r.bottom() - 17.0), 34.0, if m.playing { Icon::Pause } else { Icon::Play }, Cmd::Act(Action::PlayPause), Some(Color::WHITE));
        }
        Size::M => {
            art(c, x, m, Rect::new(r.x, r.y, r.h, r.h), 12.0);
            let l = Rect::new(r.x + r.h + 16.0, r.y, r.w - r.h - 16.0, r.h);
            c.text(&m.title, Rect::new(l.x, l.y, l.w, 20.0), &title);
            c.text(&m.artist, Rect::new(l.x, l.y + 20.0, l.w, 17.0), &Text::new(12.0, x.p.text2));
            if show {
                bars(c, x, Rect::new(l.x, l.y + 45.0, l.w, 26.0), 20, color, m.playing);
                progress(c, x, Rect::new(l.x, l.y + 78.0, l.w, 4.0), false);
            } else {
                progress(c, x, Rect::new(l.x, l.y + 54.0, l.w, 4.0), true);
            }
            controls(c, x, m, (l.center().0, l.bottom() - 17.0), 46.0, 34.0, color);
        }
        Size::L => {
            let side = if show { 112.0 } else { 160.0 };
            let (cover, text) = if show { (Rect::new(r.x, r.y, side, side), Rect::new(r.x + side + 16.0, r.y, r.w - side - 16.0, side)) } else { (Rect::new(r.x + (r.w - side) / 2.0, r.y, side, side), Rect::new(r.x, r.y + side + 6.0, r.w, 48.0)) };
            c.shadow(cover.offset(0.0, 4.0), 14.0, 16.0, Color::BLACK.alpha(x.p.shadow));
            art(c, x, m, cover, 14.0);
            let (big, small) = (title.size_of(17.0).lines(if show { 2 } else { 1 }), Text::new(13.0, x.p.text2));
            if show {
                let h = c.measure(&m.title, text.w, &big).1;
                let y = text.y + (side - h - 44.0) / 2.0;
                c.text(&m.title, Rect::new(text.x, y, text.w, h + 2.0), &big.top());
                c.text(&m.artist, Rect::new(text.x, y + h + 3.0, text.w, 18.0), &small);
                c.text(&m.app, Rect::new(text.x, y + h + 24.0, text.w, 16.0), &Text::new(11.0, x.p.text3));
                bars(c, x, Rect::new(r.x, r.y + side + 16.0, r.w, 66.0), BANDS, color, m.playing);
            } else {
                c.text(&m.title, Rect::new(text.x, text.y, text.w, 24.0), &big.center());
                c.text(&m.artist, Rect::new(text.x, text.y + 24.0, text.w, 18.0), &small.center());
            }
            progress(c, x, Rect::new(r.x, r.bottom() - 82.0, r.w, 4.0), true);
            controls(c, x, m, (r.center().0, r.bottom() - 24.0), 64.0, 48.0, color);
        }
    }
}
trait Sized2 {
    fn size_of(self, s: f32) -> Self;
}
impl Sized2 for Text {
    fn size_of(self, size: f32) -> Self {
        Self { size, ..self }
    }
}

// --- Fotos ---

pub fn photos(c: &Canvas, x: &mut Cx, all: Rect) {
    let r = all.inset(PAD);
    let chosen = x.o.path.is_some();
    let Some(now) = x.live.photo.now.clone() else {
        let text = if !chosen { "Enmarca una foto o una carpeta" } else if x.live.photo.missing { "Aquí no hay fotos que se puedan abrir" } else { "Buscando fotos…" };
        if chosen && !x.live.photo.missing {
            return x.empty(c, r, Icon::Image, text);
        }
        x.empty(c, Rect::new(r.x, r.y, r.w, r.h - 36.0), Icon::Image, text);
        let w = ((r.w - 6.0) / 2.0).min(104.0);
        let left = r.center().0 - w - 3.0;
        x.pill(c, Rect::new(left, r.bottom() - 30.0, w, 30.0), "Foto", Cmd::PickPhoto, false);
        return x.pill(c, Rect::new(left + w + 6.0, r.bottom() - 30.0, w, 30.0), "Carpeta", Cmd::PickFolder, true);
    };
    let t = x.live.photo.changed.map_or(1.0, |i| x.now.inst.saturating_duration_since(i).as_secs_f32() / PHOTO_FADE);
    let before = x.live.photo.before.clone().filter(|_| t < 1.0 && !x.still);
    match before {
        Some(b) => {
            c.image(&b, all, RADIUS);
            c.layer(t * t * (3.0 - 2.0 * t), |c| c.image(&now, all, RADIUS));
            x.wake(0.0);
        }
        None => c.image(&now, all, RADIUS),
    }
    if x.hot(all) && x.o.path.as_ref().is_some_and(|p| p.is_dir()) {
        x.button(c, (r.right() - 16.0, r.bottom() - 16.0), 32.0, Icon::Right, Cmd::NextPhoto, Some(Color::WHITE));
    }
}

// --- Volumen por programa ---

fn picture(c: &Canvas, x: &Cx, icon: &Option<Arc<Pixels>>, name: &str, r: Rect) {
    match icon {
        Some(i) => c.image(i, r, 0.0),
        None => {
            c.fill_round(r, r.w * 0.26, x.p.fill2);
            let s: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            c.text(&s, r, &Text::new((r.w * 0.5).max(11.0), x.p.text).weight(Weight::Semibold).center());
        }
    }
}
pub fn mixer(c: &Canvas, x: &mut Cx, r: Rect) {
    let d = x.d;
    if d.channels.is_empty() {
        return x.empty(c, r, Icon::Speaker, "Los programas que suenen aparecerán aquí");
    }
    // En tamaño L cada programa lleva su nombre encima; en M y S basta el icono.
    let (rows, named) = match x.size {
        Size::S => (4, false),
        Size::M => (4, false),
        Size::L => (6, true),
    };
    let n = d.channels.len().min(rows);
    let high = if named { 50.0 } else { 32.0 };
    let top = if named { r.y } else { r.center().1 - n as f32 * high / 2.0 };
    for (i, v) in d.channels.iter().take(n).enumerate() {
        let b = Rect::new(r.x, top + i as f32 * high, r.w, high);
        channel(c, x, v, b, named);
    }
}
fn channel(c: &Canvas, x: &mut Cx, v: &Channel, b: Rect, named: bool) {
    let y = b.center().1;
    let volume = x.live.slide.as_ref().filter(|s| s.0 == v.id).map_or(v.volume, |s| s.1);
    let side = if named { 30.0 } else { 24.0 };
    let icon = Rect::new(b.x, y - side / 2.0, side, side);
    c.layer(if v.muted { 0.35 } else { 1.0 }, |c| picture(c, x, &v.icon, &v.name, icon));
    x.hit(Rect::centered_at(icon.center().0, y, 32.0, 28.0), Cmd::Act(Action::ToggleMute(v.id.clone())));
    let mut l = Rect::new(icon.right() + 12.0, y, b.right() - icon.right() - 12.0, 0.0);
    let value = if v.muted { "Mudo".into() } else { format!("{} %", (volume * 100.0).round()) };
    let t = Text::new(12.0, x.p.text2).weight(Weight::Medium).end().tabular();
    let mut line = y;
    if named {
        line = y + 10.0;
        c.text(&v.name, Rect::new(l.x, y - 18.0, l.w - 50.0, 18.0), &Text::new(12.0, x.p.text).weight(Weight::Medium));
        c.text(&value, Rect::new(l.right() - 50.0, y - 18.0, 50.0, 18.0), &t);
    } else if x.size == Size::M {
        c.text(&v.name, Rect::new(l.x, y - 9.0, 92.0, 18.0), &Text::new(12.0, x.p.text).weight(Weight::Medium));
        c.text(&value, Rect::new(l.right() - 40.0, y - 9.0, 40.0, 18.0), &t);
        l = Rect::new(l.x + 100.0, y, l.w - 100.0 - 48.0, 0.0);
    }
    let zone = Rect::new(l.x - 6.0, line - 14.0, l.w + 12.0, 28.0);
    let hot = x.hot(zone) || x.live.slide.as_ref().is_some_and(|s| s.0 == v.id);
    let h = if hot { 8.0 } else { 6.0 };
    let color = if v.muted { x.p.text3 } else { x.p.accent };
    x.bar(c, Rect::new(l.x, line - h / 2.0, l.w, h), volume, color);
    if hot {
        c.circle((l.x + (l.w * volume).clamp(5.0, l.w - 5.0), line), 7.0, x.p.text);
    }
    x.hits.push(Hit { rect: zone, cmd: Cmd::Volume(v.id.clone()), how: How::Slide(Rect::new(l.x, zone.y, l.w, zone.h)) });
}

// --- Programas ---

pub fn apps(c: &Canvas, x: &mut Cx, r: Rect) {
    let d = x.d;
    if d.apps.is_empty() {
        x.empty(c, r, Icon::Plus, "Agrega tus programas favoritos desde la isla");
        return x.hit(r, Cmd::Act(Action::Open(Kind::Apps)));
    }
    let (cols, rows) = match x.size {
        Size::S => (2, 2),
        Size::M => (4, 2),
        Size::L => (4, 4),
    };
    let named = x.size == Size::L;
    for (a, b) in d.apps.iter().zip(r.inset(-4.0).rows(rows, 4.0).flat_map(|b| b.columns(cols, 4.0))) {
        app(c, x, a, b, named);
    }
}
fn app(c: &Canvas, x: &mut Cx, a: &App, b: Rect, named: bool) {
    x.soft(c, b, 14.0, Cmd::Act(Action::Launch(a.id.clone())));
    let k = if x.down == Some(&Cmd::Act(Action::Launch(a.id.clone()))) { 0.92 } else { 1.0 };
    let side = if named { 38.0 } else { 40.0 };
    let o = (b.center().0, if named { b.y + 28.0 } else { b.center().1 });
    c.transform(k, o, 0.0, 0.0, |c| picture(c, x, &a.icon, &a.name, Rect::centered_at(o.0, o.1, side, side)));
    if named {
        c.text(&a.name, Rect::new(b.x + 2.0, b.bottom() - 22.0, b.w - 4.0, 16.0), &Text::new(11.0, x.p.text2).center());
    }
}
