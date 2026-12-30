//! Dibujo de la barra, los avisos y el panel sin página.
use crate::{address::Shown, layout::{self, Bar, Button}};
use islet_core::Theme;
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub bg: Color,
    pub field: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub warn: Color,
    pub dark: bool,
}
impl Style {
    pub fn of(t: Theme) -> Self {
        let dark = |bg, field, text, muted, accent| Self {
            bg: Color::hex(bg), field: Color::hex(field), text: Color::hex(text), muted: Color::hex(muted), accent: Color::hex(accent), warn: Color::hex(0xFFB65C), dark: true,
        };
        match t {
            Theme::Ink => dark(0x0D0E10, 0x1D1F23, 0xF2F4F5, 0x9AA1A8, 0x7DE8C3),
            Theme::Aurora => dark(0x0B1024, 0x1A2140, 0xEEF1FF, 0x9BA6CF, 0x8FB4FF),
            Theme::Ember => dark(0x151110, 0x292120, 0xFBF1EC, 0xB5A29A, 0xFF9A62),
            Theme::Moss => dark(0x0B1510, 0x18271E, 0xEDF6EF, 0x94AD9C, 0x8EDB9B),
            Theme::Paper => Self {
                bg: Color::hex(0xF7F4EE), field: Color::hex(0xE8E3D9), text: Color::hex(0x23211D), muted: Color::hex(0x625D53),
                accent: Color::hex(0x1F6B57), warn: Color::hex(0x8A4B00), dark: false,
            },
        }
    }
}
pub fn rgb(c: Color) -> [u8; 3] {
    [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

#[derive(Clone)]
pub struct PromptText {
    pub icon: Icon,
    pub title: String,
    pub detail: &'static str,
    pub deny: &'static str,
    pub allow: &'static str,
}
#[derive(Clone)]
pub struct Panel {
    pub icon: Icon,
    pub title: String,
    pub detail: String,
    pub button: Option<&'static str>,
}

/// Todo lo que se ve en un cuadro.
#[derive(Clone)]
pub struct Chrome {
    pub style: Style,
    pub shown: Shown,
    /// Atada a un sitio: la dirección se ve pero no se escribe.
    pub site: bool,
    /// Mensaje breve en lugar de la dirección.
    pub notice: Option<&'static str>,
    /// Hueco del campo de texto nativo mientras se escribe.
    pub editing: Option<Rect>,
    pub back: bool,
    pub forward: bool,
    pub external: bool,
    pub loading: bool,
    /// Avance de la animación de carga, 0..1; None si Windows tiene las animaciones apagadas.
    pub phase: Option<f32>,
    pub pinned: bool,
    pub hover: Option<Button>,
    pub down: Option<Button>,
    pub prompt: Option<PromptText>,
    pub panel: Option<Panel>,
}

pub fn paint(c: &Canvas, s: &Chrome) {
    match s.editing {
        // El campo nativo queda debajo de esta superficie: se dibuja todo alrededor de su hueco.
        Some(hole) => {
            let b = c.bounds();
            for r in [
                Rect::new(0.0, 0.0, b.w, hole.y),
                Rect::new(0.0, hole.bottom(), b.w, b.h - hole.bottom()),
                Rect::new(0.0, hole.y, hole.x, hole.h),
                Rect::new(hole.right(), hole.y, b.w - hole.right(), hole.h),
            ] {
                c.clip_round(r, 0.0, |c| all(c, s));
            }
        }
        None => all(c, s),
    }
}

fn all(c: &Canvas, s: &Chrome) {
    let (st, b) = (&s.style, c.bounds());
    let bar = layout::bar(b.w, s.prompt.is_some());
    c.fill_round(b, 0.0, st.bg);
    c.fill_round(Rect::centered_at(b.w / 2.0, 6.5, 36.0, 3.0), 1.5, st.muted.alpha(0.45));

    button(c, s, bar.back, Button::Back, s.back, |c, r, k| c.icon(Icon::Left, r, k));
    button(c, s, bar.forward, Button::Forward, s.forward, |c, r, k| c.icon(Icon::Right, r, k));
    let stop = s.loading;
    button(c, s, bar.reload, Button::Reload, s.loading || s.panel.is_none(), |c, r, k| if stop { c.icon(Icon::Close, r.inset(1.5), k) } else { reload(c, r, k) });
    button(c, s, bar.external, Button::External, s.external, |c, r, k| c.icon(Icon::Open, r, k));
    let pin = if s.pinned { Icon::Pinned } else { Icon::Pin };
    let tint = s.pinned.then_some(st.accent);
    button(c, s, bar.pin, Button::Pin, true, |c, r, k| c.icon(pin, r, tint.unwrap_or(k)));
    button(c, s, bar.close, Button::Close, true, |c, r, k| c.icon(Icon::Close, r, k));
    field(c, s, &bar);

    if let (Some(p), Some(z)) = (&s.prompt, &bar.prompt) {
        c.fill_round(z.area, 12.0, st.field);
        c.stroke_round(z.area, 12.0, c.hairline(), st.accent.alpha(0.5));
        let mut t = z.text;
        let icon = t.cut_left(20.0);
        t.cut_left(8.0);
        c.icon(p.icon, Rect::new(icon.x, t.y - 1.0, 20.0, 20.0), st.accent);
        let title = t.cut_top(18.0);
        let style = Text::new(13.0, st.text).weight(Weight::Semibold);
        // Como en la barra: de un equipo largo importa el final.
        c.text(&fit_end(&p.title, |t| c.measure(t, 4000.0, &style).0 <= title.w), title, &style);
        c.text(p.detail, t, &Text::new(11.0, st.muted));
        for (r, label, id) in [(z.deny, p.deny, Button::Choice(0)), (z.allow, p.allow, Button::Choice(1))] {
            choice(c, s, r, label, id, false);
        }
    }
    if let Some(p) = &s.panel {
        panel(c, s, p, b);
    }
    // Línea de carga, sobre el límite con la página.
    if s.loading {
        let y = layout::bar_height(s.prompt.is_some()) - 2.0;
        let (x, w) = match s.phase {
            Some(t) => (b.w * (t * 1.35 - 0.35), b.w * 0.35),
            None => (0.0, b.w),
        };
        c.fill_round(Rect::new(x, y, w, 2.0), 1.0, st.accent);
    }
}

fn button(c: &Canvas, s: &Chrome, r: Rect, id: Button, on: bool, draw: impl FnOnce(&Canvas, Rect, Color)) {
    let st = &s.style;
    if on && s.hover == Some(id) {
        c.fill_round(r.inset(1.0), 8.0, st.text.alpha(if s.down == Some(id) { 0.16 } else { 0.09 }));
    }
    draw(c, r.centered(18.0, 18.0), if on { st.text } else { st.muted.alpha(0.4) });
}
fn reload(c: &Canvas, r: Rect, k: Color) {
    let ((x, y), u) = (r.center(), r.w / 24.0);
    // Vuelta abierta arriba a la derecha, con la punta de flecha en su extremo.
    c.arc((x, y), 7.4 * u, 20.0, 290.0, 1.6 * u, k);
    let tip = (x + 6.4 * u, y - 3.7 * u);
    c.polyline(&[(tip.0 + 0.3 * u, tip.1 - 4.4 * u), tip, (tip.0 - 4.5 * u, tip.1 - 0.2 * u)], 1.6 * u, k);
}
fn field(c: &Canvas, s: &Chrome, bar: &Bar) {
    let (st, r) = (&s.style, bar.address);
    let hover = s.hover == Some(Button::Address) && s.editing.is_none() && !s.site;
    c.fill_round(r, r.h / 2.0, if hover { st.field.mix(st.text, 0.05) } else { st.field });
    if s.editing.is_some() {
        return c.stroke_round(r, r.h / 2.0, 1.5, st.accent.alpha(0.8));
    }
    let mut t = r.inset_xy(12.0, 0.0);
    let small = Text::new(13.0, st.text);
    if let Some(n) = s.notice {
        return c.text(n, t, &small.color(st.warn));
    }
    if s.shown.host.is_empty() {
        let i = t.cut_left(16.0);
        t.cut_left(6.0);
        c.icon(Icon::Search, i.centered(15.0, 15.0), st.muted);
        return c.text(if s.site { "Abriendo…" } else { "Busca o escribe una dirección" }, t, &small.color(st.muted));
    }
    if s.shown.insecure {
        let label = Text::new(11.0, st.warn).weight(Weight::Semibold);
        let w = c.measure("No seguro", 80.0, &label).0.ceil();
        c.text("No seguro", t.cut_left(w), &label);
        t.cut_left(6.0);
    }
    // Un equipo largo se corta por delante: lo que identifica al sitio es el final.
    let host = fit_end(&s.shown.host, |h| c.measure(h, 4000.0, &small).0 <= t.w);
    let w = c.measure(&host, 4000.0, &small).0.ceil();
    c.text(&host, t.cut_left(w + 0.5), &small);
    if t.w > 16.0 {
        c.text(&s.shown.rest, t, &small.color(st.muted));
    }
}
/// Quita caracteres del principio hasta que quepa.
fn fit_end(s: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(s) {
        return s.into();
    }
    let at: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0, at.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if fits(&format!("…{}", &s[at[mid]..])) { hi = mid } else { lo = mid + 1 }
    }
    format!("…{}", at.get(lo).map_or("", |&i| &s[i..]))
}
fn choice(c: &Canvas, s: &Chrome, r: Rect, label: &str, id: Button, filled: bool) {
    let st = &s.style;
    let hover = if s.hover == Some(id) { if s.down == Some(id) { 0.16 } else { 0.09 } } else { 0.0 };
    let (bg, fg) = if filled { (st.accent, st.bg) } else { (st.text.alpha(0.08), st.text) };
    c.fill_round(r, r.h / 2.0, bg);
    c.fill_round(r, r.h / 2.0, st.text.alpha(hover));
    c.text(label, r, &Text::new(13.0, fg).weight(Weight::Semibold).center());
}
fn panel(c: &Canvas, s: &Chrome, p: &Panel, b: Rect) {
    let st = &s.style;
    let area = Rect::new(0.0, layout::BAR_H, b.w, (b.h - layout::BAR_H).max(0.0));
    let (cx, cy) = area.center();
    let w = (b.w - 48.0).clamp(0.0, 340.0);
    c.circle((cx, cy - 70.0), 28.0, st.field);
    c.icon(p.icon, Rect::centered_at(cx, cy - 70.0, 26.0, 26.0), st.accent);
    c.text(&p.title, Rect::centered_at(cx, cy - 20.0, w, 24.0), &Text::new(16.0, st.text).weight(Weight::Semibold).center());
    c.text(&p.detail, Rect::centered_at(cx, cy + 26.0, w, 56.0), &Text::new(12.0, st.muted).center().lines(3).top());
    if let Some(label) = p.button {
        choice(c, s, layout::panel_button(b.w, b.h), label, Button::Choice(0), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contraste_aa_en_todos_los_temas() {
        for t in Theme::ALL {
            let s = Style::of(t);
            for (name, fg, bg) in [
                ("texto", s.text, s.bg), ("texto en campo", s.text, s.field), ("tenue", s.muted, s.bg), ("tenue en campo", s.muted, s.field),
                ("aviso", s.warn, s.field), ("botón", s.bg, s.accent),
            ] {
                assert!(fg.contrast(bg) >= 4.5, "{t:?} {name}: {:.2}", fg.contrast(bg));
            }
        }
    }
    #[test]
    fn equipo_largo_conserva_el_final() {
        assert_eq!(fit_end("abc.com", |s| s.chars().count() <= 7), "abc.com");
        assert_eq!(fit_end("banco.com.malo.ru", |s| s.chars().count() <= 8), "…malo.ru");
        assert_eq!(fit_end("ñññ", |_| false), "…");
    }
}
