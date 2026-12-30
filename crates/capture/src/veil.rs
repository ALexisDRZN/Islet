//! Velo sobre cada monitor para elegir una zona, una ventana o un color. Se dibuja encima de una foto ya tomada.
use crate::{
    color::{ColorFormat, Rgb}, image,
    os::{self, Frozen, Shot},
    style::Style,
    ui::{self, Ui, View},
    Then, Zone,
};
use islet_core::Pixels;
use islet_gfx::{Canvas, Color, Rect, Text, Weight, WindowTarget};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc};
use windows::{core::Result, Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Zone(Then),
    Color,
}

/// Qué va eligiendo el usuario, en píxeles físicos del escritorio. Lógica pura.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pick {
    pub at: (i32, i32),
    from: Option<(i32, i32)>,
    pub dragging: bool,
}
impl Pick {
    pub fn down(&mut self, at: (i32, i32)) {
        *self = Self { at, from: Some(at), dragging: false };
    }
    /// `slack`: cuánto hay que moverse para que un clic pase a ser un arrastre.
    pub fn moved(&mut self, at: (i32, i32), slack: i32) {
        self.at = at;
        if let Some(f) = self.from {
            self.dragging |= (at.0 - f.0).abs().max((at.1 - f.1).abs()) >= slack;
        }
    }
    /// Lo que se tomaría ahora: el arrastre, la ventana bajo el puntero o el monitor.
    pub fn zone(&self, shot: &Shot) -> Zone {
        if let (Some(f), true) = (self.from, self.dragging) {
            return Zone::between(f, self.at);
        }
        let screen = shot.part_at(self.at).map(|p| p.screen.zone).unwrap_or_default();
        match shot.windows.iter().find(|w| w.contains(self.at)) {
            // Una ventana a medio salir cuenta solo por lo que se ve.
            Some(w) => shot.parts.iter().map(|p| p.screen.zone.intersect(w)).filter(|z| !z.is_empty()).reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Zone::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
            }).unwrap_or(screen),
            None => screen,
        }
    }
    pub fn up(&mut self, at: (i32, i32), slack: i32, shot: &Shot) -> Option<Zone> {
        self.from?;
        self.moved(at, slack);
        let z = self.zone(shot);
        (self.from, self.dragging) = (None, false);
        Some(z)
    }
}

struct Pane {
    hwnd: HWND,
    index: usize,
    target: RefCell<WindowTarget>,
}
pub struct Veil {
    ui: Rc<Ui>,
    purpose: Purpose,
    pub shot: Shot,
    pick: Cell<Pick>,
    format: Cell<ColorFormat>,
    panes: RefCell<Vec<Rc<Pane>>>,
    previous: HWND,
    /// Ya se eligió o se canceló: lo que llegue después no cuenta.
    over: Cell<bool>,
}
const ESCAPE: i32 = 1;

// SAFETY del bloque: ventanas propias usadas en su hilo.
impl Veil {
    pub fn open(ui: &Rc<Ui>, shot: Shot, purpose: Purpose) -> Result<Rc<Self>> {
        let gfx = ui.gfx()?;
        let v = Rc::new(Self {
            ui: ui.clone(),
            purpose,
            shot,
            pick: Cell::new(Pick { at: os::cursor(), ..Default::default() }),
            format: Cell::new(ui.options.borrow().color_format),
            panes: RefCell::default(),
            previous: unsafe { GetForegroundWindow() },
            over: Cell::new(false),
        });
        for (index, part) in v.shot.parts.iter().enumerate() {
            let z = part.screen.zone;
            // Una por monitor: así cada una dibuja a la escala del suyo.
            let made = ui::create(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, z, None).and_then(|hwnd| {
                let off = BOOL_TRUE;
                let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), 4) };
                gfx.window_target(hwnd, z.w as u32, z.h as u32).map(|t| Pane { hwnd, index, target: RefCell::new(t) }).inspect_err(|_| ui::destroy(hwnd))
            });
            match made {
                Ok(p) => {
                    ui::attach(p.hwnd, v.clone());
                    v.panes.borrow_mut().push(Rc::new(p));
                }
                Err(e) => {
                    v.close();
                    return Err(e);
                }
            }
        }
        let panes = v.panes.borrow().clone();
        for p in &panes {
            v.draw(p);
            let _ = unsafe { ShowWindow(p.hwnd, SW_SHOWNOACTIVATE) };
        }
        if let (false, Some(p)) = (ui.quiet, panes.first()) {
            unsafe {
                // Con el teclado llegan Esc y las flechas. Si Windows no lo concede, Esc se pide como atajo mientras dure.
                if !SetForegroundWindow(p.hwnd).as_bool() {
                    let _ = RegisterHotKey(Some(p.hwnd), ESCAPE, HOT_KEY_MODIFIERS(0), VK_ESCAPE.0 as u32);
                }
            }
        }
        Ok(v)
    }
    pub fn close(&self) {
        self.over.set(true);
        let panes = std::mem::take(&mut *self.panes.borrow_mut());
        unsafe {
            let mine = panes.iter().any(|p| p.hwnd == GetForegroundWindow());
            for p in &panes {
                let _ = UnregisterHotKey(Some(p.hwnd), ESCAPE);
                ui::destroy(p.hwnd);
            }
            if mine && IsWindow(Some(self.previous)).as_bool() {
                let _ = SetForegroundWindow(self.previous);
            }
        }
    }
    fn pane(&self, h: HWND) -> Option<Rc<Pane>> {
        self.panes.borrow().iter().find(|p| p.hwnd == h).cloned()
    }
    fn repaint(&self) {
        self.panes.borrow().iter().for_each(|p| {
            let _ = unsafe { InvalidateRect(Some(p.hwnd), None, false) };
        });
    }
    fn draw(&self, p: &Pane) {
        let part = &self.shot.parts[p.index];
        let look = self.look();
        let _ = p.target.borrow_mut().draw(part.screen.scale, |c| paint(c, part, &look));
    }
    fn look(&self) -> Look<'_> {
        let pick = self.pick.get();
        Look { style: Style::of(self.ui.options.borrow().theme), shot: &self.shot, purpose: self.purpose, zone: pick.zone(&self.shot), pick, format: self.format.get(), recent: self.ui.history.borrow().colors.clone() }
    }
    /// Cierra después, desde el bucle: aquí todavía se está dentro de un mensaje de la propia ventana.
    fn finish(&self, f: impl FnOnce(&Rc<Ui>) + Send + 'static) {
        if !self.over.replace(true) {
            self.ui.mailbox.send(f);
        }
    }
    fn cancel(&self) {
        self.finish(|ui| ui.cancelled());
    }
    fn choose(&self, zone: Zone) {
        match self.purpose {
            Purpose::Zone(then) => self.finish(move |ui| ui.picked_zone(zone, then)),
            Purpose::Color => {
                if let Some([r, g, b]) = self.shot.pixel(self.pick.get().at) {
                    let f = self.format.get();
                    self.finish(move |ui| ui.picked_color(Rgb(r, g, b), f));
                }
            }
        }
    }
    fn slack(&self, at: (i32, i32)) -> i32 {
        (self.shot.part_at(at).map_or(1.0, |p| p.screen.scale) * 4.0) as i32
    }
    fn key(&self, k: VIRTUAL_KEY) {
        let step = if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { 10 } else { 1 };
        let (x, y) = self.pick.get().at;
        let go = |dx: i32, dy: i32| {
            let _ = unsafe { SetCursorPos(x + dx * step, y + dy * step) };
        };
        match k {
            VK_ESCAPE => self.cancel(),
            VK_LEFT => go(-1, 0),
            VK_RIGHT => go(1, 0),
            VK_UP => go(0, -1),
            VK_DOWN => go(0, 1),
            VK_RETURN => self.choose(self.pick.get().zone(&self.shot)),
            VK_TAB if self.purpose == Purpose::Color => {
                let all = ColorFormat::ALL;
                let i = all.iter().position(|f| *f == self.format.get()).unwrap_or(0);
                self.format.set(all[(i + 1) % all.len()]);
                self.repaint();
            }
            _ => {}
        }
    }
}
#[cfg(test)]
impl Veil {
    pub fn first(&self) -> isize {
        self.panes.borrow().first().map_or(0, |p| p.hwnd.0 as isize)
    }
}
const BOOL_TRUE: i32 = 1;

impl View for Veil {
    fn message(&self, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let point = || {
            let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = unsafe { ClientToScreen(h, &mut p) };
            (p.x, p.y)
        };
        let mut pick = self.pick.get();
        match m {
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(h), None) };
                if let Some(p) = self.pane(h) {
                    self.draw(&p);
                }
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SETCURSOR => {
                unsafe { SetCursor(LoadCursorW(None, IDC_CROSS).ok()) };
                return Some(LRESULT(1));
            }
            WM_MOUSEMOVE => {
                let at = point();
                if at != pick.at {
                    pick.moved(at, self.slack(at));
                    self.pick.set(pick);
                    self.repaint();
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                unsafe { SetCapture(h) };
                pick.down(point());
                self.pick.set(pick);
                self.repaint();
            }
            WM_LBUTTONUP => {
                let at = point();
                let z = pick.up(at, self.slack(at), &self.shot);
                self.pick.set(pick);
                let _ = unsafe { ReleaseCapture() };
                if let Some(z) = z {
                    self.choose(z);
                }
            }
            WM_RBUTTONUP | WM_DISPLAYCHANGE => self.cancel(),
            WM_HOTKEY if w.0 as i32 == ESCAPE => self.cancel(),
            WM_KEYDOWN => self.key(VIRTUAL_KEY(w.0 as u16)),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_ACTIVATE if w.0 as u32 & 0xFFFF == WA_INACTIVE && !self.ui.quiet => self.cancel(),
            // Cada ventana ya nació a la escala de su monitor.
            WM_DPICHANGED => {}
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// Todo lo que se ve en un cuadro.
pub struct Look<'a> {
    pub style: Style,
    pub shot: &'a Shot,
    pub purpose: Purpose,
    pub zone: Zone,
    pub pick: Pick,
    pub format: ColorFormat,
    pub recent: Vec<Rgb>,
}

pub fn paint(c: &Canvas, part: &Frozen, k: &Look) {
    let (all, screen) = (c.bounds(), part.screen.zone);
    let local = |z: Zone| Rect::new((z.x - screen.x) as f32 / c.scale(), (z.y - screen.y) as f32 / c.scale(), z.w as f32 / c.scale(), z.h as f32 / c.scale());
    c.image(&part.image, all, 0.0);
    if let Purpose::Zone(_) = k.purpose {
        let hole = local(k.zone.intersect(&screen));
        let dim = Color::BLACK.alpha(0.52);
        if hole.w <= 0.0 || hole.h <= 0.0 {
            c.fill_round(all, 0.0, dim);
        } else {
            for r in [
                Rect::new(0.0, 0.0, all.w, hole.y),
                Rect::new(0.0, hole.bottom(), all.w, all.h - hole.bottom()),
                Rect::new(0.0, hole.y, hole.x, hole.h),
                Rect::new(hole.right(), hole.y, all.w - hole.right(), hole.h),
            ] {
                c.fill_round(r, 0.0, dim);
            }
            // Por fuera, para no tapar lo que se va a capturar; en los bordes de la pantalla, por dentro.
            let w = if k.pick.dragging { 1.5 } else { 2.0 };
            let edge = hole.inset(-w);
            let (x, y) = (edge.x.max(0.0), edge.y.max(0.0));
            let edge = Rect::new(x, y, edge.right().min(all.w) - x, edge.bottom().min(all.h) - y);
            c.stroke_round(edge.inset(-1.0), 0.0, 1.0, Color::BLACK.alpha(0.35));
            c.stroke_round(edge, 0.0, w, k.style.accent);
        }
    }
    if screen.contains(k.pick.at) {
        let at = ((k.pick.at.0 - screen.x) as f32 / c.scale(), (k.pick.at.1 - screen.y) as f32 / c.scale());
        hint(c, k, at);
        loupe(c, k, at);
    }
}

fn card(c: &Canvas, s: &Style, r: Rect, radius: f32) {
    c.shadow(r.offset(0.0, 3.0), radius, 18.0, Color::BLACK.alpha(0.4));
    c.fill_round(r, radius, s.bg);
    c.stroke_round(r, radius, c.hairline(), s.edge);
}
fn hint(c: &Canvas, k: &Look, at: (f32, f32)) {
    let text = match k.purpose {
        Purpose::Zone(Then::Record) => "Arrastra la zona que quieres grabar  ·  Clic: la ventana  ·  Esc: cancelar",
        Purpose::Zone(_) => "Arrastra para elegir una zona  ·  Clic: la ventana  ·  Esc: cancelar",
        Purpose::Color => "Clic: copiar  ·  Tab: cambiar formato  ·  Flechas: afinar  ·  Esc: cancelar",
    };
    let t = Text::new(13.0, k.style.text).weight(Weight::Medium).center();
    let (w, _) = c.measure(text, c.bounds().w - 48.0, &t);
    let r = c.snap_rect(Rect::centered_at(c.bounds().w / 2.0, 44.0, w + 32.0, 34.0));
    // Se quita si estorba.
    if !k.pick.dragging && !r.inset(-40.0).contains(at.0, at.1) {
        card(c, &k.style, r, 17.0);
        c.text(text, r, &t);
    }
}

/// Píxeles por lado de la lupa. Impar: el del puntero queda en el centro.
const SIDE: i32 = 15;
fn loupe(c: &Canvas, k: &Look, at: (f32, f32)) {
    let s = &k.style;
    let cell = (8.0 * c.scale()).round().max(1.0);
    let glass = SIDE as f32 * cell / c.scale();
    const PAD: f32 = 8.0;
    let color = k.shot.pixel(k.pick.at).map_or(Rgb(0, 0, 0), |[r, g, b]| Rgb(r, g, b));
    let picking = k.purpose == Purpose::Color;
    let rows = if picking { 3.0 * 22.0 + 8.0 + if k.recent.is_empty() { 0.0 } else { 20.0 } } else { 44.0 };
    let (w, h) = (if picking { glass + 2.0 * PAD + 24.0 } else { glass + 2.0 * PAD }, glass + 2.0 * PAD + rows);
    let r = c.snap_rect(beside(at, (w, h), c.bounds()));
    card(c, s, r, 14.0);

    let z = Zone::new(k.pick.at.0 - SIDE / 2, k.pick.at.1 - SIDE / 2, SIDE, SIDE);
    let zoom: Arc<Pixels> = Arc::new(image::magnify(&k.shot.crop(z), cell as usize));
    let g = c.snap_rect(Rect::new(r.center().0 - glass / 2.0, r.y + PAD, glass, glass));
    c.image(&zoom, g, 8.0);
    c.stroke_round(g, 8.0, c.hairline(), s.edge);
    let one = cell / c.scale();
    let mid = Rect::new(g.x + (SIDE / 2) as f32 * one, g.y + (SIDE / 2) as f32 * one, one, one);
    // Doble borde: se ve sobre cualquier color.
    c.stroke_round(mid.inset(-2.0), 2.0, 1.0, Color::BLACK.alpha(0.7));
    c.stroke_round(mid.inset(-1.0), 1.0, 1.0, Color::WHITE);

    let mut rest = Rect::new(r.x + PAD + 4.0, g.bottom() + 6.0, w - 2.0 * PAD - 8.0, rows);
    let swatch = |c: &Canvas, r: Rect, q: Rgb| {
        c.fill_round(r, 4.0, rgb(q));
        c.stroke_round(r, 4.0, c.hairline(), s.text.alpha(0.3));
    };
    if picking {
        for f in ColorFormat::ALL {
            let mut row = rest.cut_top(22.0);
            let on = f == k.format;
            if on {
                swatch(c, row.cut_left(12.0).centered(12.0, 12.0), color);
            } else {
                row.cut_left(12.0);
            }
            row.cut_left(8.0);
            c.text(&color.write(f), row, &Text::new(12.5, if on { s.text } else { s.muted }).weight(if on { Weight::Semibold } else { Weight::Regular }).tabular());
        }
        if !k.recent.is_empty() {
            rest.cut_top(6.0);
            for (q, r) in k.recent.iter().zip(rest.cut_top(12.0).columns(12, 0.0)) {
                c.circle(r.center(), 4.5, s.text.alpha(0.25));
                c.circle(r.center(), 4.0, rgb(*q));
            }
        }
    } else {
        let size = format!("{} × {}", k.zone.w, k.zone.h);
        c.text(&size, rest.cut_top(20.0), &Text::new(13.0, s.text).weight(Weight::Semibold).center().tabular());
        c.text(&format!("{}, {}", k.pick.at.0, k.pick.at.1), rest.cut_top(16.0), &Text::new(11.0, s.muted).center().tabular());
    }
}
fn rgb(q: Rgb) -> Color {
    Color::hex((q.0 as u32) << 16 | (q.1 as u32) << 8 | q.2 as u32)
}
/// Junto al puntero sin taparlo: abajo a la derecha o, si no cabe, del otro lado.
fn beside(at: (f32, f32), (w, h): (f32, f32), all: Rect) -> Rect {
    const GAP: f32 = 22.0;
    let place = |p: f32, len: f32, max: f32| if p + GAP + len + 8.0 <= max { p + GAP } else { (p - GAP - len).max(8.0) };
    Rect::new(place(at.0, w, all.w), place(at.1, h, all.h), w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::Screen;
    fn shot() -> Shot {
        let part = |x: i32, w: i32, scale: f32| {
            let zone = Zone::new(x, 0, w, 100);
            Frozen { screen: Screen { handle: 0, zone, work: zone, scale }, image: Arc::new(Pixels { width: w as u32, height: 100, data: vec![9; w as usize * 400] }) }
        };
        Shot { parts: vec![part(0, 200, 1.0), part(200, 300, 1.5)], windows: vec![Zone::new(20, 20, 50, 50), Zone::new(150, 60, 100, 90), Zone::new(0, 0, 60, 60)] }
    }
    #[test]
    fn clic_elige_ventana_y_arrastre_zona() {
        let s = shot();
        let mut p = Pick::default();
        p.moved((30, 30), 4);
        assert_eq!(p.zone(&s), s.windows[0], "la de adelante");
        p.moved((5, 5), 4);
        assert_eq!(p.zone(&s), s.windows[2]);
        p.moved((160, 70), 4);
        assert_eq!(p.zone(&s), Zone::new(150, 60, 100, 40), "sin lo que se sale de la pantalla");
        p.moved((300, 10), 4);
        assert_eq!(p.zone(&s), s.parts[1].screen.zone, "sin ventana, el monitor");
        assert_eq!(p.up((1, 1), 4, &s), None, "soltar sin haber pulsado");
        p.down((30, 30));
        assert_eq!(p.up((32, 31), 4, &s), Some(s.windows[0]), "un temblor sigue siendo un clic");
        p.down((190, 50));
        p.moved((260, 20), 4);
        assert!(p.dragging);
        p.moved((191, 50), 4); // volver cerca del origen no lo convierte en clic
        assert_eq!(p.up((260, 20), 4, &s), Some(Zone::new(190, 20, 71, 31)), "a través de dos monitores");
        assert_eq!(p.zone(&s), s.parts[1].screen.zone);
    }
    #[test]
    fn la_lupa_no_se_sale() {
        let all = Rect::new(0.0, 0.0, 800.0, 600.0);
        for at in [(0.0, 0.0), (799.0, 599.0), (400.0, 590.0), (790.0, 10.0)] {
            let r = beside(at, (140.0, 190.0), all);
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= 800.0 && r.bottom() <= 600.0 && !r.contains(at.0, at.1), "{at:?} {r:?}");
        }
    }
}
