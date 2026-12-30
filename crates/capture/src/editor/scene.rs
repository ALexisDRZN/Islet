//! Lo dibujado sobre la imagen y su historial. Coordenadas en píxeles de la imagen original, también tras recortar.
use crate::{image, Zone};
use islet_core::Pixels;
use islet_gfx::{Canvas, Color, Gfx, Rect, Text, Weight, LINE_HEIGHT};
use std::sync::Arc;

pub type Pt = (f32, f32);

#[derive(Clone, Debug)]
pub enum Item {
    Stroke { points: Vec<Pt>, width: f32, color: Color, marker: bool },
    Arrow { a: Pt, b: Pt, width: f32, color: Color },
    Box { rect: Rect, width: f32, color: Color },
    Text { rect: Rect, text: String, size: f32, color: Color },
    /// Mosaico ya calculado: debajo no queda nada que recuperar en la imagen final.
    Patch { zone: Zone, image: Arc<Pixels> },
}

pub fn rect_of(a: Pt, b: Pt) -> Rect {
    Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}
/// Los píxeles que toca un rectángulo, dentro de `limit`.
pub fn pixels_of(r: Rect, limit: Zone) -> Zone {
    let (x, y) = (r.x.floor() as i32, r.y.floor() as i32);
    Zone::new(x, y, r.right().ceil() as i32 - x, r.bottom().ceil() as i32 - y).intersect(&limit)
}
fn to_rect(z: Zone) -> Rect {
    Rect::new(z.x as f32, z.y as f32, z.w as f32, z.h as f32)
}
fn distance(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}
/// Redondea las esquinas de un trazo a mano (Chaikin), sin mover sus extremos.
fn smooth(p: &[Pt]) -> Vec<Pt> {
    let mut p = p.to_vec();
    for _ in 0..2 {
        if p.len() < 3 {
            break;
        }
        let mut q = vec![p[0]];
        for w in p.windows(2) {
            let at = |t: f32| (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
            q.extend([at(0.25), at(0.75)]);
        }
        q.push(p[p.len() - 1]);
        p = q;
    }
    p
}
pub fn text_style(size: f32, color: Color) -> Text {
    Text::new(size, color).weight(Weight::Semibold).lines(200).top()
}

impl Item {
    /// ¿El borrador lo toca? `r`: radio del borrador.
    pub fn hit(&self, p: Pt, r: f32) -> bool {
        match self {
            Item::Stroke { points, width, .. } => {
                let near = |a, b| distance(p, a, b) <= r + width / 2.0;
                points.windows(2).any(|w| near(w[0], w[1])) || points.first().is_some_and(|a| near(*a, *a))
            }
            Item::Arrow { a, b, width, .. } => distance(p, *a, *b) <= r + width / 2.0,
            // Por el borde: el interior suele tener otras cosas.
            Item::Box { rect, width, .. } => rect.inset(-r).contains(p.0, p.1) && !rect.inset(width + r).contains(p.0, p.1),
            Item::Text { rect, .. } => rect.inset(-r).contains(p.0, p.1),
            Item::Patch { zone, .. } => to_rect(*zone).contains(p.0, p.1),
        }
    }
    pub fn draw(&self, c: &Canvas) {
        match self {
            Item::Stroke { points, width, color, marker } => {
                let color = color.alpha(if *marker { 0.42 } else { 1.0 });
                match points[..] {
                    [] => {}
                    [p] => c.circle(p, width / 2.0, color),
                    _ => c.polyline(&smooth(points), *width, color),
                }
            }
            Item::Arrow { a, b, width, color } => {
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                if len < 1.0 {
                    return;
                }
                let head = (width * 4.5).min(len * 0.6);
                let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                let wing = |s: f32| (b.0 - head * (ux * 0.82 + s * uy * 0.57), b.1 - head * (uy * 0.82 - s * ux * 0.57));
                c.polyline(&[*a, *b], *width, *color);
                c.polyline(&[wing(1.0), *b, wing(-1.0)], *width, *color);
            }
            Item::Box { rect, width, color } => c.stroke_round(rect.inset(-width / 2.0), width * 1.5, *width, *color),
            Item::Text { rect, text, size, color } => c.text(text, *rect, &text_style(*size, *color)),
            Item::Patch { zone, image } => c.image(image, to_rect(*zone), 0.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub items: Vec<Arc<Item>>,
    pub crop: Zone,
}
impl Scene {
    /// Imagen final: opaca, del tamaño del recorte y sin capas.
    pub fn flatten(&self, gfx: &Gfx, base: &Arc<Pixels>) -> windows::core::Result<Pixels> {
        let z = self.crop;
        if self.items.is_empty() {
            return Ok(image::crop(base, z));
        }
        let mut p = gfx.render_to_pixels(z.w as u32, z.h as u32, 1.0, |c| c.transform(1.0, (0.0, 0.0), -z.x as f32, -z.y as f32, |c| self.draw(c, base)))?;
        p.data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        Ok(p)
    }
    pub fn draw(&self, c: &Canvas, base: &Arc<Pixels>) {
        c.image(base, Rect::new(0.0, 0.0, base.width as f32, base.height as f32), 0.0);
        self.items.iter().for_each(|i| i.draw(c));
    }
    /// Mosaico de `zone` con todo lo que se ve ahí, incluido lo ya dibujado.
    pub fn patch(&self, gfx: &Gfx, base: &Arc<Pixels>, zone: Zone) -> windows::core::Result<Item> {
        let under = Scene { items: self.items.clone(), crop: zone }.flatten(gfx, base)?;
        Ok(Item::Patch { zone, image: Arc::new(image::scramble(&under)) })
    }
}

/// Deshacer y rehacer. Cada paso comparte los elementos con los demás.
pub struct History {
    past: Vec<Scene>,
    pub now: Scene,
    future: Vec<Scene>,
    /// Cambia con cada paso, también al deshacer.
    pub version: u64,
}
impl History {
    pub fn new(now: Scene) -> Self {
        Self { past: Vec::new(), now, future: Vec::new(), version: 0 }
    }
    pub fn change(&mut self, f: impl FnOnce(&mut Scene)) {
        self.past.push(self.now.clone());
        self.future.clear();
        self.version += 1;
        f(&mut self.now);
    }
    pub fn add(&mut self, i: Item) {
        self.change(|s| s.items.push(Arc::new(i)));
    }
    pub fn undo(&mut self) -> bool {
        let Some(s) = self.past.pop() else { return false };
        self.future.push(std::mem::replace(&mut self.now, s));
        self.version += 1;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(s) = self.future.pop() else { return false };
        self.past.push(std::mem::replace(&mut self.now, s));
        self.version += 1;
        true
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.future.is_empty())
    }
}

/// Texto que se está escribiendo.
#[derive(Clone, Debug)]
pub struct Typing {
    pub at: Pt,
    pub text: String,
    /// Posición del cursor, en bytes.
    pub caret: usize,
}
impl Typing {
    pub fn insert(&mut self, s: &str) {
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
    }
    fn before(&self) -> usize {
        self.text[..self.caret].char_indices().next_back().map_or(0, |c| c.0)
    }
    fn after(&self) -> usize {
        self.text[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8())
    }
    pub fn backspace(&mut self) {
        let from = self.before();
        self.text.replace_range(from..self.caret, "");
        self.caret = from;
    }
    pub fn delete(&mut self) {
        let to = self.after();
        self.text.replace_range(self.caret..to, "");
    }
    pub fn left(&mut self) {
        self.caret = self.before();
    }
    pub fn right(&mut self) {
        self.caret = self.after();
    }
    fn line(&self) -> (usize, usize) {
        let start = self.text[..self.caret].rfind('\n').map_or(0, |i| i + 1);
        (start, self.text[self.caret..].find('\n').map_or(self.text.len(), |i| self.caret + i))
    }
    pub fn home(&mut self) {
        self.caret = self.line().0;
    }
    pub fn end(&mut self) {
        self.caret = self.line().1;
    }
    /// Dónde va el cursor: (renglón, texto del renglón hasta él).
    pub fn caret_line(&self) -> (usize, &str) {
        (self.text[..self.caret].matches('\n').count(), &self.text[self.line().0..self.caret])
    }
    pub fn item(&self, c: &impl Measure, size: f32, color: Color) -> Item {
        let (w, h) = c.measure(&self.text, size);
        Item::Text { rect: Rect::new(self.at.0, self.at.1, w + size * 0.2, h.max(size * LINE_HEIGHT)), text: self.text.clone(), size, color }
    }
}
pub trait Measure {
    fn measure(&self, text: &str, size: f32) -> (f32, f32);
}
impl Measure for Canvas<'_> {
    fn measure(&self, text: &str, size: f32) -> (f32, f32) {
        // Un renglón vacío al final no lo cuenta DirectWrite.
        let text = if text.ends_with('\n') { &format!("{text} ") } else { text };
        Canvas::measure(self, text, f32::INFINITY, &text_style(size, Color::WHITE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: Color = Color::hex(0xFF0000);
    fn base(w: u32, h: u32) -> Arc<Pixels> {
        Arc::new(Pixels { width: w, height: h, data: (0..w * h).flat_map(|i| if (i % w / 2 + i / w / 2) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect() })
    }
    fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        p.data.as_chunks::<4>().0[(y * p.width + x) as usize]
    }
    #[test]
    fn el_resultado_es_exacto_y_tapa_de_verdad() {
        let gfx = Gfx::new_warp().unwrap();
        let b = base(200, 120);
        let whole = Zone::new(0, 0, 200, 120);
        let mut h = History::new(Scene { items: vec![], crop: whole });
        assert_eq!(h.now.flatten(&gfx, &b).unwrap(), *b);
        h.add(Item::Text { rect: Rect::new(20.0, 20.0, 150.0, 40.0), text: "secreto".into(), size: 30.0, color: RED });
        let zone = Zone::new(10, 10, 170, 60);
        let patch = h.now.patch(&gfx, &b, zone).unwrap();
        h.add(patch);
        let p = h.now.flatten(&gfx, &b).unwrap();
        // Fuera de la zona, la imagen original sin tocar; dentro, cuadros planos sin rastro del patrón.
        assert!((0..120).all(|y| (0..200).filter(|x| !zone.contains((*x, y))).all(|x| at(&p, x as u32, y as u32) == at(&b, x as u32, y as u32))));
        let cell = (60 / 5) as u32;
        assert!((0..cell).all(|d| at(&p, 10 + d, 10 + d) == at(&p, 10, 10)));
        h.change(|s| s.crop = Zone::new(150, 60, 50, 60));
        let c = h.now.flatten(&gfx, &b).unwrap();
        assert_eq!((c.width, c.height, at(&c, 40, 30)), (50, 60, at(&b, 190, 90)));
        assert!(h.undo() && h.undo() && h.now.items.len() == 1 && h.now.crop == whole);
        assert!(h.redo() && h.now.items.len() == 2);
        h.add(Item::Arrow { a: (0.0, 0.0), b: (9.0, 9.0), width: 2.0, color: RED });
        assert!(!h.redo() && h.can() == (true, false));
    }
    #[test]
    fn el_borrador_acierta() {
        let s = Item::Stroke { points: vec![(0.0, 0.0), (100.0, 0.0)], width: 4.0, color: RED, marker: false };
        assert!(s.hit((50.0, 6.0), 5.0) && !s.hit((50.0, 9.0), 5.0));
        let b = Item::Box { rect: Rect::new(0.0, 0.0, 100.0, 100.0), width: 4.0, color: RED };
        assert!(b.hit((2.0, 50.0), 3.0) && !b.hit((50.0, 50.0), 3.0));
        let dot = Item::Stroke { points: vec![(5.0, 5.0)], width: 4.0, color: RED, marker: false };
        assert!(dot.hit((6.0, 6.0), 1.0));
    }
    #[test]
    fn escribir_con_acentos_y_renglones() {
        let mut t = Typing { at: (0.0, 0.0), text: String::new(), caret: 0 };
        t.insert("añ");
        t.insert("o\nsí");
        t.backspace();
        assert_eq!(t.text, "año\ns");
        t.home();
        t.left();
        t.left();
        t.delete();
        assert_eq!((t.text.as_str(), t.caret_line()), ("añ\ns", (0, "añ")));
        t.home();
        t.left();
        t.backspace();
        t.end();
        t.right();
        assert_eq!(t.caret_line(), (1, ""));
        t.end();
        t.right();
        t.delete();
        assert_eq!((t.text.as_str(), t.caret), ("añ\ns", 5));
    }
}
