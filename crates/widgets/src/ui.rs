//! Lo que comparten los dibujos: contexto de un cuadro, zonas de clic y piezas comunes. Todo en píxeles lógicos.
use crate::{calc::Calc, editor::{line_of, wrap, Editor}, model::{Action, Data, Size}, spectrum::BANDS, store::{Metric, Opts, Water}, theme::Palette, time::Now};
use islet_core::Pixels;
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};
use std::{sync::{atomic::{AtomicU64, Ordering}, Arc}, time::{Duration, Instant}};

pub const RADIUS: f32 = 22.0;
pub const PAD: f32 = 14.0;

/// Lo que se puede escribir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field { Note, Todo, Title, Date }

/// Lo que hace un clic. `Act` va a la app; el resto lo resuelve la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Act(Action),
    Calc(char),
    Month(i32),
    ThisMonth,
    /// Nota anterior o siguiente.
    Note(i32),
    NewNote,
    /// Escribir en este campo.
    Edit(Field),
    Water(i32),
    Goal(i32),
    Breathe,
    NextPhoto,
    PickPhoto,
    PickFolder,
    /// Abrir las opciones de este widget.
    Configure,
    /// Subir o bajar el volumen de un programa, arrastrando.
    Volume(String),
    // --- Edición ---
    Remove,
    Resize(Size),
    Add(crate::model::Kind),
    Palette,
    Done,
    Set(Opt),
    /// Mover el panel.
    Grab,
}
/// Un cambio en las opciones del widget elegido.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opt { Digital(bool), Seconds(bool), Visualizer(bool), Metric(Metric), Shuffle(bool), Every(u32), South(bool), Rhythm(u8) }

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    Click,
    /// Arrastrable dentro de este carril.
    Slide(Rect),
    Text,
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub rect: Rect,
    pub cmd: Cmd,
    pub how: How,
}

/// Pausa al escribir tras la que se guarda una nota, y lo más que se espera si no la hay.
const SAVE: Duration = Duration::from_secs(1);
const SAVE_MOST: Duration = Duration::from_secs(5);
fn new_draft() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct Edit {
    pub field: Field,
    pub ed: Editor,
    /// Última tecla: el cursor no parpadea mientras se escribe.
    pub typed: Instant,
    /// Clic por resolver (x, y, ampliar): se sabe a qué letra corresponde al dibujar, que es cuando se mide.
    pub point: Option<(f32, f32, bool)>,
    /// La nota que se edita; `None`, una nueva.
    pub note: Option<u64>,
    /// Desde cuándo hay cambios sin mandar.
    pub changed: Option<Instant>,
    /// Reconoce una nota nueva entre un guardado y el siguiente, mientras no tenga número.
    pub draft: u64,
    /// Ya se mandó alguna vez.
    sent: bool,
    /// Arriba o abajo por resolver.
    pub vertical: Option<(i32, bool)>,
}
impl Edit {
    pub fn new(field: Field, text: &str, note: Option<u64>) -> Self {
        Self { field, ed: Editor::new(text, field == Field::Note), typed: Instant::now(), point: None, note, changed: None, draft: new_draft(), sent: false, vertical: None }
    }
    /// Cuándo toca guardar la nota: tras una pausa, y si no la hay, de vez en cuando.
    pub fn due(&self) -> Option<Instant> {
        let first = self.changed.filter(|_| self.field == Field::Note)?;
        Some((self.typed + SAVE).min(first + SAVE_MOST))
    }
    /// Lo que hay que guardar de la nota, si algo cambió. `known`: ¿sigue existiendo esa?
    pub fn save(&mut self, closing: bool, known: impl Fn(u64) -> bool) -> Option<Action> {
        self.changed.take()?;
        let (text, id) = (self.ed.text(), self.note.filter(|id| known(*id)));
        // En blanco se borra al dejarla: puede que se esté reescribiendo.
        if text.trim().is_empty() && !(closing && (id.is_some() || self.sent)) {
            return None;
        }
        if self.note.is_some() && id.is_none() {
            // La borraron en otra parte: lo escrito sigue en una nueva, no en el número de aquella.
            (self.note, self.draft) = (None, new_draft());
        }
        self.sent = true;
        Some(Action::SaveNote { id, draft: self.draft, text })
    }
}

#[derive(Default)]
pub struct Photo {
    pub now: Option<Arc<Pixels>>,
    pub before: Option<Arc<Pixels>>,
    pub changed: Option<Instant>,
    /// La carpeta está vacía o la foto no se pudo leer.
    pub missing: bool,
}

type Wrapped = (String, u32, u32, Vec<(usize, usize)>);
/// `Default` de la biblioteca llega a 32 elementos.
pub struct Bands(pub [f32; BANDS]);
impl Default for Bands {
    fn default() -> Self {
        Self([0.0; BANDS])
    }
}
/// Lo que dura entre cuadros y no se guarda en disco.
#[derive(Default)]
pub struct Live {
    pub calc: Calc,
    /// Meses de distancia del que se mira.
    pub month: i32,
    pub breathe: Option<Instant>,
    pub photo: Photo,
    pub bands: Bands,
    /// Valor mientras se arrastra un volumen.
    pub slide: Option<(String, f32)>,
    pub scroll: f32,
    pub scroll_max: f32,
    pub edit: Option<Edit>,
    /// Nota nueva que la app aún no devuelve: su marca y su texto.
    pub draft: Option<(u64, String)>,
    moon: Option<((u32, i64, bool), Arc<Pixels>)>,
    wrapped: Option<Wrapped>,
    week: Vec<((u32, i64, bool), Arc<Pixels>)>,
}
impl Live {
    /// Disco lunar, recalculado solo si cambió lo bastante para notarse.
    pub fn moon(&mut self, n: u32, e: f64, south: bool) -> Arc<Pixels> {
        let key = (n, (e * 2.0).round() as i64, south);
        let old = self.moon.take().filter(|m| m.0 == key);
        self.moon.insert(old.unwrap_or_else(|| (key, Arc::new(crate::moon::picture(n, e, south))))).1.clone()
    }
    /// Las lunas de los próximos días.
    pub fn moons(&mut self, n: u32, e: &[f64], south: bool) -> Vec<Arc<Pixels>> {
        let keys: Vec<_> = e.iter().map(|e| (n, (e / 3.0).round() as i64, south)).collect();
        if self.week.iter().map(|m| m.0).ne(keys.iter().copied()) {
            self.week = keys.iter().zip(e).map(|(k, e)| (*k, Arc::new(crate::moon::picture(n, *e, south)))).collect();
        }
        self.week.iter().map(|m| m.1.clone()).collect()
    }
    fn wrap(&mut self, c: &Canvas, s: &str, w: f32, t: &Text) -> Vec<(usize, usize)> {
        if let Some(k) = &self.wrapped {
            if k.0 == s && k.1 == w.to_bits() && k.2 == t.size.to_bits() {
                return k.3.clone();
            }
        }
        let bar = c.measure("|", 999.0, t).0;
        // Los espacios del final no cuentan para `measure`: se miden acompañados.
        let l = wrap(s, w, |s| c.measure(&format!("{s}|"), 9999.0, t).0 - bar);
        self.wrapped = Some((s.to_owned(), w.to_bits(), t.size.to_bits(), l.clone()));
        l
    }
}

/// Un cuadro de un widget.
pub struct Cx<'a> {
    pub p: &'a Palette,
    pub d: &'a Data,
    pub o: &'a Opts,
    pub size: Size,
    pub water: &'a Water,
    pub now: &'a Now,
    pub live: &'a mut Live,
    pub hits: &'a mut Vec<Hit>,
    pub mouse: Option<(f32, f32)>,
    pub down: Option<&'a Cmd>,
    /// Sin transiciones: animaciones apagadas en Windows.
    pub still: bool,
    /// En cuántos segundos cambia lo dibujado, si es que cambia solo.
    pub wake: f64,
}
impl Cx<'_> {
    pub fn wake(&mut self, s: f64) {
        self.wake = self.wake.min(s.max(0.0));
    }
    pub fn hit(&mut self, rect: Rect, cmd: Cmd) {
        self.hits.push(Hit { rect, cmd, how: How::Click });
    }
    pub fn hot(&self, r: Rect) -> bool {
        self.mouse.is_some_and(|(x, y)| r.contains(x, y))
    }
    /// Fondo de algo que se puede pulsar: 0 reposo, 1 encima, 2 pulsado.
    fn press(&self, r: Rect, cmd: &Cmd) -> u8 {
        if self.down == Some(cmd) { 2 } else { u8::from(self.hot(r) && self.down.is_none()) }
    }
    pub fn label(&self) -> Text {
        Text::new(12.0, self.p.text2).weight(Weight::Semibold)
    }

    /// Botón redondo con icono. `strong`: el principal.
    pub fn button(&mut self, c: &Canvas, center: (f32, f32), d: f32, icon: Icon, cmd: Cmd, strong: Option<Color>) {
        let r = Rect::centered_at(center.0, center.1, d, d);
        // El objetivo de clic nunca baja de 28.
        let zone = Rect::centered_at(center.0, center.1, d.max(28.0), d.max(28.0));
        let state = self.press(zone, &cmd);
        let k = if state == 2 { 0.94 } else { 1.0 };
        c.transform(k, center, 0.0, 0.0, |c| {
            let ink = match strong {
                Some(a) => {
                    let a = if state == 1 { a.mix(if self.p.dark { Color::WHITE } else { Color::BLACK }, 0.12) } else { a };
                    c.circle(center, d / 2.0, a);
                    if a.contrast(Color::BLACK) > a.contrast(Color::WHITE) { Color::hex(0x101214) } else { Color::WHITE }
                }
                None => {
                    if state > 0 {
                        c.circle(center, d / 2.0, self.p.fill2);
                    }
                    if state > 0 { self.p.text } else { self.p.text2 }
                }
            };
            let s = d * if strong.is_some() { 0.50 } else { 0.58 };
            c.icon(icon, r.centered(s, s), ink);
        });
        self.hit(zone, cmd);
    }
    /// Botón con texto.
    pub fn pill(&mut self, c: &Canvas, r: Rect, text: &str, cmd: Cmd, strong: bool) {
        let state = self.press(r, &cmd);
        let (bg, ink) = if strong { (self.p.accent.mix(self.p.text, if state == 1 { 0.12 } else { 0.0 }), self.p.on_accent) } else { (if state > 0 { self.p.fill2 } else { self.p.fill }, self.p.text) };
        c.fill_round(r, r.h / 2.0, bg);
        c.text(text, r.inset_xy(8.0, 0.0), &Text::new(12.0, ink).weight(Weight::Semibold).center());
        self.hit(r, cmd);
    }
    /// Zona sin adorno que se ilumina apenas al pasar por encima.
    pub fn soft(&mut self, c: &Canvas, r: Rect, radius: f32, cmd: Cmd) {
        if self.press(r, &cmd) > 0 {
            c.fill_round(r, radius, self.p.fill);
        }
        self.hit(r, cmd);
    }
    /// Frase con dibujo para cuando no hay nada que enseñar.
    pub fn empty(&self, c: &Canvas, r: Rect, icon: Icon, text: &str) {
        let t = Text::new(12.0, self.p.text2).center().lines(4).top();
        let w = r.w.min(210.0);
        let h = c.measure(text, w, &t).1;
        let all = r.centered(w, h + 34.0);
        c.icon(icon, Rect::centered_at(all.center().0, all.y + 12.0, 24.0, 24.0), self.p.text3);
        c.text(text, Rect::new(all.x, all.y + 34.0, all.w, h + 2.0), &t);
    }
    /// Selector de varias opciones.
    pub fn segments(&mut self, c: &Canvas, r: Rect, items: &[(&str, Cmd, bool)]) {
        c.fill_round(r, r.h / 2.0, self.p.fill);
        let n = items.len();
        for ((name, cmd, on), b) in items.iter().zip(r.inset(2.0).columns(n, 0.0)) {
            if *on {
                c.fill_round(b, b.h / 2.0, self.p.accent);
            } else if self.press(b, cmd) > 0 {
                c.fill_round(b, b.h / 2.0, self.p.fill);
            }
            c.text(name, b.inset_xy(2.0, 0.0), &Text::new(12.0, if *on { self.p.on_accent } else { self.p.text2 }).weight(Weight::Semibold).center());
            self.hit(Rect::new(b.x, r.y, b.w, r.h), cmd.clone());
        }
    }
    /// Interruptor con su nombre, en toda la fila.
    pub fn toggle(&mut self, c: &Canvas, r: Rect, name: &str, on: bool, cmd: Cmd) {
        c.text(name, r, &Text::new(13.0, self.p.text));
        let t = Rect::new(r.right() - 36.0, r.center().1 - 10.0, 36.0, 20.0);
        c.fill_round(t, 10.0, if on { self.p.accent } else { self.p.fill2 });
        c.circle((if on { t.right() - 10.0 } else { t.x + 10.0 }, t.center().1), 7.0, if on { self.p.on_accent } else { self.p.text2 });
        self.hit(r, cmd);
    }
    pub fn bar(&self, c: &Canvas, r: Rect, v: f32, color: Color) {
        c.fill_round(r, r.h / 2.0, self.p.fill2);
        let w = r.w * v.clamp(0.0, 1.0);
        if w > 0.0 {
            c.fill_round(Rect::new(r.x, r.y, w.max(r.h), r.h), r.h / 2.0, color);
        }
    }
    pub fn ring(&self, c: &Canvas, center: (f32, f32), r: f32, width: f32, v: f32, color: Color) {
        c.arc(center, r, 0.0, 360.0, width, self.p.fill2);
        let v = v.clamp(0.0, 1.0);
        if v > 0.004 {
            c.arc(center, r, -90.0, 360.0 * v, width, color);
        }
    }

    /// Texto que se escribe con un clic. Dibuja el valor, o el editor si es el que está abierto.
    /// Devuelve el alto de todo el contenido.
    pub fn field(&mut self, c: &Canvas, r: Rect, field: Field, value: &str, hint: &str, t: &Text) -> f32 {
        self.hits.push(Hit { rect: r, cmd: Cmd::Edit(field), how: How::Text });
        let mut edit = self.live.edit.take_if(|e| e.field == field);
        let shown = edit.as_ref().map_or_else(|| value.to_owned(), |e| e.ed.text());
        let line = (t.size * 1.45).round();
        let multi = field == Field::Note;
        let t = t.top();
        let lines = if multi { self.live.wrap(c, &shown, r.w, &t) } else { vec![(0, shown.chars().count())] };
        let chars: Vec<char> = shown.chars().collect();
        let bar = c.measure("|", 999.0, &t).0;
        let width = |a: usize, b: usize| if a == b { 0.0 } else { c.measure(&(chars[a..b].iter().collect::<String>() + "|"), 9999.0, &t).0 - bar };
        let near = |l: (usize, usize), x: f32| (l.0..=l.1).min_by(|a, b| (width(l.0, *a) - x).abs().total_cmp(&(width(l.0, *b) - x).abs())).unwrap_or(l.0);
        let high = lines.len() as f32 * line;
        let max = if multi { (high - r.h).max(0.0) } else { 0.0 };
        let mut scroll = if multi { self.live.scroll.clamp(0.0, max) } else { 0.0 };
        let mut left = 0.0;
        if let Some(e) = &mut edit {
            if let Some((x, y, select)) = e.point.take() {
                let row = (((y - r.y + scroll) / line).floor().max(0.0) as usize).min(lines.len() - 1);
                e.ed.place(near(lines[row], x - r.x), select);
            }
            if let Some((d, select)) = e.vertical.take() {
                let row = line_of(&lines, e.ed.caret);
                let x = width(lines[row].0, e.ed.caret.min(lines[row].1));
                let to = row as i32 + d;
                let at = if to < 0 { 0 } else if to as usize >= lines.len() { chars.len() } else { near(lines[to as usize], x) };
                e.ed.place(at, select);
            }
            if multi {
                // El cursor siempre a la vista mientras se escribe.
                let y = line_of(&lines, e.ed.caret) as f32 * line;
                if e.typed.elapsed().as_millis() < 300 {
                    scroll = scroll.min(y).max(y + line - r.h);
                }
            } else {
                left = (width(0, e.ed.caret) + 2.0 - r.w).max(0.0);
            }
        }
        if multi {
            (self.live.scroll, self.live.scroll_max) = (scroll.max(0.0), max);
        }
        let top = if multi { r.y - scroll } else { r.y + ((r.h - line) / 2.0).floor() };
        let draw = |c: &Canvas| {
            for (i, l) in lines.iter().enumerate() {
                let y = top + i as f32 * line;
                if y + line < r.y || y > r.bottom() {
                    continue;
                }
                if let Some(e) = &edit {
                    let (a, b) = e.ed.selection();
                    let (a, b) = (a.max(l.0), b.min(l.1));
                    if a < b {
                        c.fill_round(Rect::new(r.x - left + width(l.0, a), y, width(a, b), line), 3.0, self.p.accent.alpha(0.32));
                    }
                }
                let s: String = chars[l.0..l.1].iter().collect();
                if !s.trim().is_empty() {
                    // Sin editar, lo largo termina en puntos suspensivos.
                    let w = if edit.is_some() || multi { r.w + left + 40.0 } else { r.w };
                    c.text(&s, Rect::new(r.x - left, y, w, line), &t);
                }
            }
        };
        if shown.is_empty() {
            let h = if multi { Text { lines: 3, ..t } } else { t };
            c.text(hint, Rect::new(r.x, top, r.w, r.h.max(line)), &h.color(self.p.text3));
        } else if multi && max > 0.0 {
            c.clip_fade(r, 14.0, if scroll > 1.0 { 1.0 } else { 0.0 }, if scroll < max - 1.0 { 1.0 } else { 0.0 }, draw);
        } else {
            c.clip_round(Rect::new(r.x - 2.0, r.y, r.w + 4.0, r.h), 0.0, draw);
        }
        if let Some(e) = &edit {
            let row = line_of(&lines, e.ed.caret);
            let (x, y) = (r.x - left + width(lines[row].0, e.ed.caret.min(lines[row].1)), top + row as f32 * line);
            let beat = (e.typed.elapsed().as_secs_f64() / 0.53) as u64;
            if beat % 2 == 0 && y > r.y - line / 2.0 && y < r.bottom() - line / 3.0 {
                c.fill_round(Rect::new(c.snap(x), y + 1.0, 1.5, line - 3.0), 0.75, self.p.accent);
            }
            self.wake(0.53 - e.typed.elapsed().as_secs_f64() % 0.53);
        }
        if edit.is_some() {
            self.live.edit = edit;
        }
        high
    }
}

/// Curva que pasa por los puntos sin rebasarlos: Hermite con pendientes limitadas.
pub fn smooth(p: &[(f32, f32)], n: usize) -> Vec<(f32, f32)> {
    let slope = |i: usize| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0).max(1e-3);
    let tangent = |i: usize| {
        if i == 0 || i + 1 == p.len() {
            return 0.0;
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let mut out = Vec::with_capacity(p.len() * n);
    out.extend(p.first());
    for i in 0..p.len().saturating_sub(1) {
        let (h, a, b) = (p[i + 1].0 - p[i].0, tangent(i), tangent(i + 1));
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p[i].1 + (t3 - 2.0 * t2 + t) * h * a + (3.0 * t2 - 2.0 * t3) * p[i + 1].1 + (t3 - t2) * h * b;
            out.push((p[i].0 + h * t, y));
        }
    }
    out
}
/// Gráfica de 0..1 pegada a la derecha: lo nuevo entra por ahí. `slots`: muestras que caben.
pub fn graph(c: &Canvas, r: Rect, v: &[f32], slots: usize, color: Color, width: f32) {
    let v = &v[v.len().saturating_sub(slots)..];
    if v.len() < 2 {
        return;
    }
    let step = r.w / (slots - 1) as f32;
    let x0 = r.right() - step * (v.len() - 1) as f32;
    let p: Vec<_> = v.iter().enumerate().map(|(i, v)| (x0 + step * i as f32, r.bottom() - width - (r.h - 2.0 * width) * v.clamp(0.0, 1.0))).collect();
    let p = smooth(&p, 4);
    c.area(&p, r.bottom(), color.alpha(0.30), color.alpha(0.0));
    c.polyline(&p, width, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn write(e: &mut Edit, s: &str) {
        e.ed.insert(s);
        (e.changed, e.typed) = (e.changed.or(Some(Instant::now())), Instant::now());
    }
    #[test]
    fn la_nota_se_guarda_mientras_se_escribe() {
        let mut e = Edit::new(Field::Note, "", None);
        assert!(e.due().is_none() && e.save(true, |_| true).is_none(), "sin tocarla no hay nada que guardar");
        write(&mut e, "  ");
        assert!(e.save(true, |_| true).is_none(), "en blanco y nueva, tampoco");
        write(&mut e, "Pan");
        assert_eq!(e.due(), Some(e.typed + SAVE));
        let draft = e.draft;
        assert_eq!(e.save(false, |_| true), Some(Action::SaveNote { id: None, draft, text: "  Pan".into() }));
        assert!(e.due().is_none() && e.save(true, |_| true).is_none(), "ya está guardada");
        // Sin parar de escribir también se guarda.
        write(&mut e, " y queso");
        e.changed = Some(e.typed - Duration::from_secs(60));
        assert!(e.due().unwrap() < e.typed);
        assert_eq!(e.save(false, |_| true), Some(Action::SaveNote { id: None, draft, text: "  Pan y queso".into() }), "la misma nota, no otra");
        // Vaciarla no la borra hasta dejarla.
        e.ed.select_all();
        write(&mut e, "");
        assert!(e.save(false, |_| true).is_none());
        write(&mut e, "");
        assert_eq!(e.save(true, |_| true), Some(Action::SaveNote { id: None, draft, text: String::new() }));
        assert_ne!(Edit::new(Field::Note, "", None).draft, draft);
    }
    #[test]
    fn una_nota_que_se_borro_en_otra_parte_se_guarda_como_nueva() {
        let mut e = Edit::new(Field::Note, "Medidas", Some(7));
        write(&mut e, "!");
        assert!(matches!(e.save(false, |id| id == 7), Some(Action::SaveNote { id: Some(7), .. })));
        let old = e.draft;
        write(&mut e, "!");
        assert!(matches!(e.save(true, |_| false), Some(Action::SaveNote { id: None, draft, text }) if text == "Medidas!!" && draft != old));
    }
}
