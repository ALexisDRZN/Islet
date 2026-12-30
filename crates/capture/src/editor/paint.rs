//! Disposición y dibujo del editor. No toca la ventana: también sirve para las imágenes de prueba.
use super::scene::{text_style, History, Item, Pt, Typing};
use crate::{codes::{Code, CodeKind}, ocr::OcrText, style::{Glyph, Style}, Zone};
use islet_core::Pixels;
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight, LINE_HEIGHT};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Marker,
    Eraser,
    Arrow,
    Box,
    Text,
    Mosaic,
    Crop,
}
impl Tool {
    pub const ALL: [Self; 8] = [Self::Pen, Self::Marker, Self::Eraser, Self::Arrow, Self::Box, Self::Text, Self::Mosaic, Self::Crop];
    /// Nombre y tecla.
    pub fn label(self) -> (&'static str, char) {
        match self {
            Self::Pen => ("Pluma", 'P'),
            Self::Marker => ("Marcador", 'M'),
            Self::Eraser => ("Borrador", 'E'),
            Self::Arrow => ("Flecha", 'F'),
            Self::Box => ("Rectángulo", 'R'),
            Self::Text => ("Texto", 'T'),
            Self::Mosaic => ("Pixelar", 'B'),
            Self::Crop => ("Recortar", 'C'),
        }
    }
    fn colored(self) -> bool {
        !matches!(self, Self::Eraser | Self::Mosaic | Self::Crop)
    }
}
pub const COLORS: [Color; 7] = [Color::hex(0xFF4B45), Color::hex(0xFF9F2E), Color::hex(0xFFDD3C), Color::hex(0x35D07F), Color::hex(0x3A93FF), Color::hex(0xFFFFFF), Color::hex(0x15171A)];
const COLOR_NAMES: [&str; 7] = ["Rojo", "Naranja", "Amarillo", "Verde", "Azul", "Blanco", "Negro"];
/// Grosor del trazo a la vista, en píxeles lógicos.
pub const WIDTHS: [f32; 3] = [2.5, 4.5, 8.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Undo,
    Redo,
    ReadText,
    ReadCode,
    Pin,
    Copy,
    Save,
    Close,
    Tool(Tool),
    Color(usize),
    Width(usize),
    /// En el panel de texto o códigos.
    CopyAll,
    CopyPart,
    Translate,
    Language,
    Done,
}

/// Lo que ocupa la barra de abajo en lugar de las herramientas.
#[derive(Clone, Debug)]
pub enum Panel {
    Tools,
    Busy(&'static str),
    Text { text: OcrText, picked: Option<(usize, usize)>, language: Option<String> },
    Codes(Vec<Code>),
}

/// Lo que se está haciendo con el ratón apretado.
#[derive(Clone, Debug, PartialEq)]
pub enum Draft {
    Stroke(Vec<Pt>),
    Drag(Pt, Pt),
    Erase,
    Words(usize),
    Pan(Pt),
}

pub struct Model {
    pub style: Style,
    pub base: Arc<Pixels>,
    pub history: History,
    pub tool: Tool,
    pub color: usize,
    pub width: usize,
    pub typing: Option<Typing>,
    pub draft: Option<Draft>,
    pub panel: Panel,
    pub pinned: bool,
    pub hover: Option<Btn>,
    pub down: Option<Btn>,
    pub notice: Option<String>,
    /// Acercamiento sobre el ajuste a la ventana, y desplazamiento en píxeles lógicos.
    pub zoom: f32,
    pub pan: Pt,
    /// Tamaño lógico de la ventana y escala del monitor.
    pub size: (f32, f32),
    pub scale: f32,
}

pub const TOP: f32 = 48.0;
pub const BOTTOM: f32 = 56.0;
/// Menos ancho y las herramientas no caben.
pub const MIN_SIZE: (f32, f32) = (740.0, 320.0);
const PAD: f32 = 16.0;

/// De píxeles de la imagen a la ventana.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Píxeles lógicos por píxel de la imagen.
    pub zoom: f32,
    dx: f32,
    dy: f32,
}
impl Place {
    pub fn to_image(self, p: Pt) -> Pt {
        ((p.0 - self.dx) / self.zoom, (p.1 - self.dy) / self.zoom)
    }
    pub fn to_view(self, r: Rect) -> Rect {
        Rect::new(r.x * self.zoom + self.dx, r.y * self.zoom + self.dy, r.w * self.zoom, r.h * self.zoom)
    }
}

impl Model {
    pub fn new(style: Style, base: Arc<Pixels>) -> Self {
        let crop = Zone::new(0, 0, base.width as i32, base.height as i32);
        Self {
            style,
            base,
            history: History::new(super::scene::Scene { items: Vec::new(), crop }),
            tool: Tool::Pen,
            color: 0,
            width: 1,
            typing: None,
            draft: None,
            panel: Panel::Tools,
            pinned: false,
            hover: None,
            down: None,
            notice: None,
            zoom: 1.0,
            pan: (0.0, 0.0),
            size: MIN_SIZE,
            scale: 1.0,
        }
    }
    pub fn well(&self) -> Rect {
        Rect::new(0.0, TOP, self.size.0, (self.size.1 - TOP - BOTTOM).max(1.0))
    }
    pub fn place(&self) -> Place {
        let (z, well) = (self.history.now.crop, self.well());
        let room = well.inset(PAD);
        // Nunca más grande que en la pantalla: se vería borrosa.
        let fit = (room.w / z.w as f32).min(room.h / z.h as f32).min(1.0 / self.scale);
        let zoom = fit * self.zoom;
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let (cx, cy) = well.center();
        let (x, y) = (snap(cx - z.w as f32 * zoom / 2.0 + self.pan.0), snap(cy - z.h as f32 * zoom / 2.0 + self.pan.1));
        Place { zoom, dx: x - z.x as f32 * zoom, dy: y - z.y as f32 * zoom }
    }
    /// El recorte actual, en la ventana.
    pub fn frame(&self) -> Rect {
        let z = self.history.now.crop;
        self.place().to_view(Rect::new(z.x as f32, z.y as f32, z.w as f32, z.h as f32))
    }
    /// Acerca o aleja dejando quieto el punto bajo el puntero.
    pub fn zoom_at(&mut self, p: Pt, by: f32) {
        let before = self.place().to_image(p);
        self.zoom = (self.zoom * by).clamp(1.0, 12.0);
        if self.zoom < 1.01 {
            (self.zoom, self.pan) = (1.0, (0.0, 0.0));
            return;
        }
        let k = self.place();
        self.pan.0 += p.0 - (before.0 * k.zoom + k.dx);
        self.pan.1 += p.1 - (before.1 * k.zoom + k.dy);
        self.keep_in_view();
    }
    pub fn keep_in_view(&mut self) {
        let (z, k, w) = (self.history.now.crop, self.place().zoom, self.well());
        let limit = |len: f32, room: f32| ((len - room) / 2.0 + PAD).max(0.0);
        let (mx, my) = (limit(z.w as f32 * k, w.w), limit(z.h as f32 * k, w.h));
        self.pan = (self.pan.0.clamp(-mx, mx), self.pan.1.clamp(-my, my));
    }
    /// Grosor en píxeles de la imagen: se ve igual sin importar el acercamiento con que se dibuje.
    pub fn stroke(&self) -> f32 {
        let k = if self.tool == Tool::Marker { 4.0 } else { 1.0 };
        WIDTHS[self.width] * k / self.place().zoom
    }
    pub fn text_size(&self) -> f32 {
        [16.0, 24.0, 38.0][self.width] / self.place().zoom
    }
    pub fn ink(&self) -> Color {
        COLORS[self.color]
    }
    /// Lo que se está dibujando, ya como elemento.
    pub fn drafted(&self) -> Option<Item> {
        let (width, color) = (self.stroke(), self.ink());
        match (self.draft.as_ref()?, self.tool) {
            (Draft::Stroke(p), t) => Some(Item::Stroke { points: p.clone(), width, color, marker: t == Tool::Marker }),
            (Draft::Drag(a, b), Tool::Arrow) => Some(Item::Arrow { a: *a, b: *b, width, color }),
            (Draft::Drag(a, b), Tool::Box) => Some(Item::Box { rect: super::scene::rect_of(*a, *b), width, color }),
            _ => None,
        }
    }

    pub fn enabled(&self, b: Btn) -> bool {
        let free = !matches!(self.panel, Panel::Busy(_));
        match b {
            Btn::Undo => self.history.can().0 && matches!(self.panel, Panel::Tools),
            Btn::Redo => self.history.can().1 && matches!(self.panel, Panel::Tools),
            Btn::ReadText | Btn::ReadCode => free,
            Btn::CopyPart => matches!(self.panel, Panel::Text { picked: Some(_), .. }),
            _ => true,
        }
    }
    pub fn buttons(&self) -> Vec<(Btn, Rect)> {
        const B: f32 = 32.0;
        let mut v = Vec::with_capacity(30);
        let mut top = Rect::new(0.0, 0.0, self.size.0, TOP).inset_xy(10.0, (TOP - B) / 2.0);
        for (i, b) in [Btn::Undo, Btn::Redo, Btn::ReadText, Btn::ReadCode].into_iter().enumerate() {
            if i == 2 {
                top.cut_left(13.0);
            }
            v.push((b, top.cut_left(B)));
            top.cut_left(2.0);
        }
        for b in [Btn::Close, Btn::Save, Btn::Copy, Btn::Pin] {
            v.push((b, top.cut_right(B)));
            top.cut_right(if b == Btn::Close { 13.0 } else { 2.0 });
        }
        let bar = Rect::new(0.0, self.size.1 - BOTTOM, self.size.0, BOTTOM);
        match &self.panel {
            Panel::Tools => {
                let w = 8.0 * 34.0 + 21.0 + 7.0 * 28.0 + 21.0 + 3.0 * 30.0;
                let mut r = bar.centered(w, B);
                Tool::ALL.into_iter().for_each(|t| v.push((Btn::Tool(t), r.cut_left(34.0).centered(B, B))));
                r.cut_left(21.0);
                (0..COLORS.len()).for_each(|i| v.push((Btn::Color(i), r.cut_left(28.0))));
                r.cut_left(21.0);
                (0..WIDTHS.len()).for_each(|i| v.push((Btn::Width(i), r.cut_left(30.0))));
            }
            Panel::Busy(_) => {}
            Panel::Text { language, .. } => {
                let mut r = bar.inset_xy(12.0, (BOTTOM - B) / 2.0);
                let mut add = |b, w| {
                    v.push((b, r.cut_right(w)));
                    r.cut_right(8.0);
                };
                add(Btn::Done, 64.0);
                add(Btn::CopyAll, 104.0);
                add(Btn::CopyPart, 132.0);
                add(Btn::Translate, 84.0);
                if language.is_some() {
                    add(Btn::Language, 128.0);
                }
            }
            Panel::Codes(_) => {
                let mut r = bar.inset_xy(12.0, (BOTTOM - B) / 2.0);
                v.push((Btn::Done, r.cut_right(64.0)));
                r.cut_right(8.0);
                v.push((Btn::CopyAll, r.cut_right(84.0)));
            }
        }
        v
    }
    pub fn button_at(&self, p: Pt) -> Option<Btn> {
        self.buttons().into_iter().find(|(_, r)| r.contains(p.0, p.1)).map(|b| b.0)
    }
    fn tip(&self, b: Btn) -> Option<String> {
        Some(match b {
            Btn::Undo => "Deshacer  Ctrl+Z".into(),
            Btn::Redo => "Rehacer  Ctrl+Y".into(),
            Btn::ReadText => "Leer el texto".into(),
            Btn::ReadCode => "Leer código QR o de barras".into(),
            Btn::Pin if self.pinned => "Soltar".into(),
            Btn::Pin => "Fijar encima".into(),
            Btn::Copy => "Copiar  Ctrl+C".into(),
            Btn::Save => "Guardar  Ctrl+S".into(),
            Btn::Close => "Cerrar  Esc".into(),
            Btn::Tool(t) => format!("{}  {}", t.label().0, t.label().1),
            Btn::Color(i) => COLOR_NAMES[i].into(),
            Btn::Width(i) => ["Fino", "Medio", "Grueso"][i].into(),
            Btn::Translate => "Traducir lo elegido, o todo, en Islet".into(),
            Btn::Language => "Cambiar de idioma".into(),
            _ => return None,
        })
    }
}

pub fn paint(c: &Canvas, m: &Model) {
    let (s, all) = (&m.style, c.bounds());
    c.fill_round(all, 0.0, s.bg);
    let well = m.well();
    c.fill_round(c.snap_rect(well), 0.0, s.well);
    c.clip_round(c.snap_rect(well), 0.0, |c| canvas(c, m));

    let buttons = m.buttons();
    for (b, r) in &buttons {
        button(c, m, *b, *r);
    }
    let rule = |c: &Canvas, x: f32, y: f32| c.fill_round(c.snap_rect(Rect::new(x, y - 9.0, c.hairline(), 18.0)), 0.0, s.line.alpha(1.6));
    let of = |b: Btn| buttons.iter().find(|x| x.0 == b).map(|x| x.1);
    if let Some(r) = of(Btn::ReadText) {
        rule(c, r.x - 7.5, TOP / 2.0);
    }
    if let Some(r) = of(Btn::Close) {
        rule(c, r.x - 6.5, TOP / 2.0);
    }
    for b in [Btn::Color(0), Btn::Width(0)] {
        if let Some(r) = of(b) {
            rule(c, r.x - 10.5, r.center().1);
        }
    }

    let z = m.history.now.crop;
    let percent = (m.place().zoom * m.scale * 100.0).round();
    let label = format!("{} × {}  ·  {percent} %", z.w, z.h);
    c.text(&label, Rect::new(0.0, 0.0, all.w, TOP), &Text::new(12.0, s.muted).center().tabular());
    footer(c, m, &buttons);

    if let Some(n) = &m.notice {
        let t = Text::new(13.0, s.text).weight(Weight::Medium).center();
        let w = c.measure(n, all.w - 80.0, &t).0 + 28.0;
        let r = c.snap_rect(Rect::centered_at(all.w / 2.0, well.bottom() - 28.0, w, 32.0));
        bubble(c, s, r, 16.0);
        c.text(n, r, &t);
    } else if let (Some((b, r)), None) = (m.hover.and_then(|h| buttons.iter().find(|b| b.0 == h)), &m.down) {
        if let Some(tip) = m.tip(*b) {
            let t = Text::new(12.0, s.text).center();
            let w = c.measure(&tip, 300.0, &t).0 + 18.0;
            let y = if r.y < TOP { well.y + 6.0 } else { well.bottom() - 32.0 };
            let r = c.snap_rect(Rect::new((r.center().0 - w / 2.0).clamp(6.0, (all.w - w - 6.0).max(6.0)), y, w, 26.0));
            bubble(c, s, r, 8.0);
            c.text(&tip, r, &t);
        }
    }
    // Contorno de la ventana, para que no se pierda sobre algo del mismo color.
    c.stroke_round(all, 8.0, c.hairline(), s.edge);
}
fn bubble(c: &Canvas, s: &Style, r: Rect, radius: f32) {
    c.shadow(r.offset(0.0, 2.0), radius, 12.0, Color::BLACK.alpha(if s.dark { 0.45 } else { 0.18 }));
    c.fill_round(r, radius, s.bg);
    c.stroke_round(r, radius, c.hairline(), s.edge);
}

fn canvas(c: &Canvas, m: &Model) {
    let (s, place, frame) = (&m.style, m.place(), m.frame());
    c.shadow(frame.offset(0.0, 3.0), 2.0, 18.0, Color::BLACK.alpha(if s.dark { 0.5 } else { 0.2 }));
    c.clip_round(frame, 0.0, |c| {
        c.transform(place.zoom, (0.0, 0.0), place.dx, place.dy, |c| {
            m.history.now.draw(c, &m.base);
            if let Some(i) = m.drafted() {
                i.draw(c);
            }
            if let Some(t) = &m.typing {
                typing(c, m, t, place.zoom);
            }
        });
        if let Panel::Text { text, picked, .. } = &m.panel {
            let chosen = |i: usize| picked.is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&i));
            let mut i = 0;
            for line in &text.lines {
                // Lo elegido de un renglón, de corrido y sin cortes entre palabras.
                let mut band: Option<Rect> = None;
                for w in line {
                    let r = place.to_view(w.rect.inset(-1.0));
                    if chosen(i) {
                        band = Some(band.map_or(r, |b| {
                            let (x, y) = (b.x.min(r.x), b.y.min(r.y));
                            Rect::new(x, y, b.right().max(r.right()) - x, b.bottom().max(r.bottom()) - y)
                        }));
                    } else {
                        c.fill_round(Rect::new(r.x, r.bottom(), r.w, 1.5), 0.75, s.accent.alpha(0.8));
                    }
                    i += 1;
                }
                if let Some(b) = band {
                    c.fill_round(b.inset(-1.0), 3.0, s.accent.alpha(0.42));
                }
            }
        }
        if let (Some(Draft::Drag(a, b)), Tool::Mosaic | Tool::Crop) = (&m.draft, m.tool) {
            let r = place.to_view(super::scene::rect_of(*a, *b));
            if m.tool == Tool::Crop {
                let dim = Color::BLACK.alpha(0.5);
                c.fill_round(Rect::new(frame.x, frame.y, frame.w, r.y - frame.y), 0.0, dim);
                c.fill_round(Rect::new(frame.x, r.bottom(), frame.w, frame.bottom() - r.bottom()), 0.0, dim);
                c.fill_round(Rect::new(frame.x, r.y, r.x - frame.x, r.h), 0.0, dim);
                c.fill_round(Rect::new(r.right(), r.y, frame.right() - r.right(), r.h), 0.0, dim);
            } else {
                c.fill_round(r, 0.0, Color::BLACK.alpha(0.25));
            }
            c.stroke_round(r.inset(-0.5), 0.0, 2.5, Color::BLACK.alpha(0.4));
            c.stroke_round(r, 0.0, 1.5, Color::WHITE);
            let z = super::scene::pixels_of(super::scene::rect_of(*a, *b), m.history.now.crop);
            let label = format!("{} × {}", z.w, z.h);
            let t = Text::new(12.0, s.text).weight(Weight::Medium).center().tabular();
            let w = c.measure(&label, 200.0, &t).0 + 16.0;
            let y = if r.y - 30.0 >= frame.y { r.y - 30.0 } else { r.y + 6.0 };
            let r = c.snap_rect(Rect::new((r.center().0 - w / 2.0).clamp(frame.x, (frame.right() - w).max(frame.x)), y, w, 24.0));
            bubble(c, s, r, 8.0);
            c.text(&label, r, &t);
        }
    });
}
fn typing(c: &Canvas, m: &Model, t: &Typing, zoom: f32) {
    let size = m.text_size();
    let item = t.item(c, size, m.ink());
    if let Item::Text { rect, .. } = &item {
        let r = rect.inset_xy(-6.0 / zoom, -3.0 / zoom);
        c.stroke_round(r.inset(-1.0 / zoom), 4.0 / zoom, 3.0 / zoom, Color::BLACK.alpha(0.3));
        c.stroke_round(r, 3.0 / zoom, 1.2 / zoom, m.style.accent);
    }
    item.draw(c);
    let (line, before) = t.caret_line();
    // Los espacios finales no cuentan al medir: se cierra con una letra y se resta.
    let end = Canvas::measure(c, &format!("{before}|"), f32::INFINITY, &text_style(size, Color::WHITE)).0 - Canvas::measure(c, "|", f32::INFINITY, &text_style(size, Color::WHITE)).0;
    let y = t.at.1 + line as f32 * size * LINE_HEIGHT;
    c.fill_round(Rect::new(t.at.0 + end + 1.0 / zoom, y + size * 0.16, 1.6 / zoom, size), 0.0, m.style.accent);
}

fn button(c: &Canvas, m: &Model, b: Btn, r: Rect) {
    let s = &m.style;
    let on = match b {
        Btn::Tool(t) => m.tool == t,
        Btn::Pin => m.pinned,
        Btn::Width(i) => m.width == i,
        _ => false,
    };
    let enabled = m.enabled(b);
    let hover = enabled && m.hover == Some(b);
    let r = c.snap_rect(r);
    if let Btn::CopyAll | Btn::CopyPart | Btn::Translate | Btn::Language | Btn::Done = b {
        let codes = matches!(m.panel, Panel::Codes(_));
        let label = match (b, &m.panel) {
            (Btn::CopyAll, _) if codes => "Copiar",
            (Btn::CopyAll, _) => "Copiar todo",
            (Btn::CopyPart, _) => "Copiar selección",
            (Btn::Translate, _) => "Traducir",
            (Btn::Language, Panel::Text { language: Some(l), .. }) => l,
            _ => "Listo",
        };
        // Destaca lo más probable: la selección si la hay y, si no, todo.
        let main = b == Btn::CopyPart && enabled || b == Btn::CopyAll && !m.enabled(Btn::CopyPart);
        let (fill, text) = if main { (s.accent, s.on_accent) } else { (if hover { s.fill2 } else { s.fill }, s.text) };
        c.layer(if enabled { 1.0 } else { 0.4 }, |c| {
            c.fill_round(r, 9.0, if main && hover { fill.mix(s.text, 0.12) } else { fill });
            c.text(label, r.inset_xy(8.0, 0.0), &Text::new(12.5, text).weight(Weight::Medium).center());
        });
        return;
    }
    if on || hover {
        c.fill_round(r, 9.0, if on { s.fill2 } else { s.fill });
    }
    let ink = if !enabled { s.muted.alpha(0.4) } else if on { s.accent } else if hover { s.text } else { s.muted };
    let g = r.centered(20.0, 20.0);
    let dimmed = if m.tool.colored() { 1.0 } else { 0.35 };
    match b {
        Btn::Undo => Glyph::Undo.draw(c, g, ink),
        Btn::Redo => Glyph::Redo.draw(c, g, ink),
        Btn::ReadText => Glyph::ReadText.draw(c, g, ink),
        Btn::ReadCode => Glyph::ReadCode.draw(c, g, ink),
        Btn::Pin => c.icon(if m.pinned { Icon::Pinned } else { Icon::Pin }, g, ink),
        Btn::Copy => Glyph::Copy.draw(c, g, ink),
        Btn::Save => Glyph::Save.draw(c, g, ink),
        Btn::Close => c.icon(Icon::Close, g.inset(1.0), ink),
        Btn::Tool(t) => match t {
            Tool::Pen => Glyph::Pen.draw(c, g, ink),
            Tool::Marker => Glyph::Marker.draw(c, g, ink),
            Tool::Eraser => Glyph::Eraser.draw(c, g, ink),
            Tool::Arrow => Glyph::Arrow.draw(c, g, ink),
            Tool::Box => Glyph::Box.draw(c, g, ink),
            Tool::Text => c.icon(Icon::Text, g, ink),
            Tool::Mosaic => Glyph::Mosaic.draw(c, g, ink),
            Tool::Crop => Glyph::Crop.draw(c, g, ink),
        },
        Btn::Color(i) => {
            let q = r.center();
            if m.color == i && m.tool.colored() {
                c.circle(q, 11.0, s.text);
                c.circle(q, 9.2, s.bg);
            }
            c.circle(q, 7.5, s.text.alpha(0.28 * dimmed));
            c.circle(q, 7.5 - c.hairline(), COLORS[i].mix(s.bg, 1.0 - dimmed));
        }
        Btn::Width(i) => c.circle(r.center(), [2.0, 3.5, 5.5][i], ink.alpha(if m.tool.colored() { 1.0 } else { 0.5 })),
        _ => {}
    }
}

fn footer(c: &Canvas, m: &Model, buttons: &[(Btn, Rect)]) {
    let s = &m.style;
    let left = buttons.iter().filter(|b| b.1.y > TOP).map(|b| b.1.x).fold(m.size.0, f32::min);
    let mut r = Rect::new(16.0, m.size.1 - BOTTOM, left - 28.0, BOTTOM);
    let t = Text::new(13.0, s.text);
    match &m.panel {
        Panel::Tools => {}
        Panel::Busy(what) => c.text(what, r, &t.color(s.muted)),
        Panel::Text { text, .. } => {
            let n = text.lines.len();
            let label = format!("{n} {} de texto", if n == 1 { "renglón" } else { "renglones" });
            let mut r = r.centered(r.w, 36.0);
            c.text(&label, r.cut_top(19.0), &t.weight(Weight::Semibold));
            c.text("Arrastra sobre la imagen para elegir", r, &t.color(s.muted));
        }
        Panel::Codes(v) => {
            Glyph::ReadCode.draw(c, r.cut_left(20.0).centered(20.0, 20.0), s.accent);
            r.cut_left(12.0);
            let kind = match &v[..] {
                [one] => match one.kind {
                    CodeKind::Qr if one.is_link() => "Enlace en código QR",
                    CodeKind::Qr => "Código QR",
                    _ => "Código de barras",
                }.to_string(),
                _ => format!("{} códigos", v.len()),
            };
            let mut r = r.centered(r.w, 36.0);
            c.text(&kind, r.cut_top(18.0), &Text::new(12.0, s.muted));
            let all: Vec<&str> = v.iter().map(|c| c.text.trim()).collect();
            c.text(&all.join("  ·  ").replace(|c: char| c.is_control(), " "), r, &t.weight(Weight::Medium));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::Theme;
    fn model(w: u32, h: u32) -> Model {
        let mut m = Model::new(Style::of(Theme::Ink), Arc::new(Pixels { width: w, height: h, data: vec![255; (w * h * 4) as usize] }));
        m.size = (900.0, 600.0);
        m
    }
    #[test]
    fn la_imagen_cabe_y_se_convierte_ida_y_vuelta() {
        for (w, h, scale) in [(3840, 2160, 1.5), (100, 50, 1.0), (300, 4000, 1.25)] {
            let mut m = model(w, h);
            m.scale = scale;
            let f = m.frame();
            assert!(f.x >= 15.0 && f.y >= TOP + 15.0 && f.right() <= 885.0 && f.bottom() <= 600.0 - BOTTOM - 15.0, "{f:?}");
            assert!(m.place().zoom * scale <= 1.001);
            let p = m.place().to_image((f.x + f.w, f.y));
            assert!((p.0 - w as f32).abs() < 0.01 * w as f32 && p.1.abs() < 1.0);
        }
    }
    #[test]
    fn acercar_deja_quieto_el_puntero() {
        let mut m = model(2000, 1000);
        let p = (500.0, 300.0);
        let before = m.place().to_image(p);
        (0..5).for_each(|_| m.zoom_at(p, 1.25));
        let after = m.place().to_image(p);
        assert!((before.0 - after.0).abs() < 2.0 && (before.1 - after.1).abs() < 2.0, "{before:?} {after:?}");
        (0..30).for_each(|_| m.zoom_at((10.0, 100.0), 0.8));
        assert_eq!((m.zoom, m.pan), (1.0, (0.0, 0.0)));
    }
    #[test]
    fn los_botones_caben_y_no_se_enciman() {
        let word = crate::ocr::Word { text: "a".into(), rect: Rect::new(0.0, 0.0, 9.0, 9.0) };
        for panel in [Panel::Tools, Panel::Text { text: OcrText { lines: vec![vec![word]] }, picked: None, language: Some("Español".into()) }, Panel::Codes(vec![]), Panel::Busy("…")] {
            let mut m = model(100, 100);
            m.size = MIN_SIZE;
            m.panel = panel;
            let b = m.buttons();
            for (i, (x, r)) in b.iter().enumerate() {
                assert!(r.x >= 0.0 && r.right() <= m.size.0 && r.w >= 28.0 && r.h >= 28.0, "{x:?} {r:?}");
                assert!(b[i + 1..].iter().all(|(_, q)| r.right() <= q.x + 0.01 || q.right() <= r.x + 0.01 || r.bottom() <= q.y || q.bottom() <= r.y), "{x:?}");
            }
        }
    }
}
