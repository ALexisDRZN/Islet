//! Ventana del editor: entrada del usuario y acciones. Una por captura; todas en el hilo de `ui`.
pub mod paint;
pub mod scene;

use crate::{codes, ocr, os, style::Style, ui::{self, Ui, View}, CaptureEvent, Zone};
use islet_core::Pixels;
use islet_gfx::{Gfx, WindowTarget};
use paint::{Btn, Draft, Model, Panel, Tool, BOTTOM, MIN_SIZE, TOP};
use scene::{pixels_of, rect_of, Measure, Pt, Typing};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc, time::Duration};
use windows::{core::Result, Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
}};

const TIMER_NOTICE: usize = 1;
const NOTICE: Duration = Duration::from_millis(2200);
/// Radio del borrador, en píxeles lógicos.
const ERASER: f32 = 6.0;

pub struct Editor {
    pub hwnd: HWND,
    ui: Rc<Ui>,
    gfx: Gfx,
    target: RefCell<WindowTarget>,
    m: RefCell<Model>,
    /// Versión del dibujo ya copiada o guardada.
    kept: Cell<u64>,
    warned: Cell<bool>,
    /// Primera mitad de un carácter que llega en dos mensajes (emojis).
    half: Cell<u16>,
}
struct Gauge<'a>(&'a Gfx);
impl Measure for Gauge<'_> {
    fn measure(&self, text: &str, size: f32) -> (f32, f32) {
        let mut r = (0.0, 0.0);
        let _ = self.0.render_to_pixels(1, 1, 1.0, |c| r = Measure::measure(c, text, size));
        r
    }
}
fn ctrl() -> bool {
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 }
}
fn shift() -> bool {
    unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

// SAFETY del bloque: ventana propia usada en su hilo. Nunca se llama a Windows con `m` prestado si eso puede volver a entrar
// en `message`.
impl Editor {
    pub fn open(ui: &Rc<Ui>, base: Arc<Pixels>, near: Zone) -> Result<Rc<Self>> {
        let gfx = ui.gfx()?;
        let mut model = Model::new(Style::of(ui.options.borrow().theme), base);
        let screens = os::screens();
        let at = (near.x + near.w / 2, near.y + near.h / 2);
        let screen = screens.iter().find(|s| s.zone.contains(at)).or(screens.first()).ok_or(E_FAIL)?;
        model.scale = screen.scale;
        // Al tamaño real de la imagen si cabe en el 85 % del monitor.
        let (k, work) = (screen.scale, screen.work);
        let fit = |image: i32, extra: f32, min: f32, room: i32| ((image as f32 + (extra + 32.0) * k).max(min * k).min(room as f32 * 0.85)) as i32;
        let (w, h) = (fit(model.history.now.crop.w, 0.0, MIN_SIZE.0, work.w), fit(model.history.now.crop.h, TOP + BOTTOM, MIN_SIZE.1, work.h));
        let zone = if ui.quiet { corner(work, w.min(work.w / 2), h.min(work.h / 2)) } else { Zone::new(work.x + (work.w - w) / 2, work.y + (work.h - h) / 2, w, h) };
        model.size = (zone.w as f32 / k, zone.h as f32 / k);

        let ex = WS_EX_NOREDIRECTIONBITMAP | if ui.quiet { WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW } else { WS_EX_APPWINDOW };
        let hwnd = ui::create(ex, WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX, zone, None)?;
        let target = gfx.window_target(hwnd, zone.w as u32, zone.h as u32).inspect_err(|_| ui::destroy(hwnd))?;
        let e = Rc::new(Self { hwnd, ui: ui.clone(), gfx, target: RefCell::new(target), m: RefCell::new(model), kept: Cell::new(0), warned: Cell::new(false), half: Cell::new(0) });
        ui::attach(hwnd, e.clone());
        unsafe {
            let corner = DWMWCP_ROUND;
            // En Windows 10 no existe y la ventana queda con esquinas rectas.
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), size_of_val(&corner) as u32);
            // El marco se quita ahora que los mensajes llegan aquí.
            let _ = SetWindowPos(hwnd, None, zone.x, zone.y, zone.w, zone.h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            e.draw();
            let _ = ShowWindow(hwnd, if ui.quiet { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL });
            if !ui.quiet {
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Ok(e)
    }
    pub fn repaint(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }
    fn draw(&self) {
        let mut m = self.m.borrow_mut();
        m.style = Style::of(self.ui.options.borrow().theme);
        let _ = self.target.borrow_mut().draw(m.scale, |c| paint::paint(c, &m));
    }
    fn notice(&self, text: impl Into<String>) {
        self.m.borrow_mut().notice = Some(text.into());
        unsafe { SetTimer(Some(self.hwnd), TIMER_NOTICE, NOTICE.as_millis() as u32, None) };
        self.repaint();
    }
    fn size_changed(&self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        if r.right > 0 && r.bottom > 0 {
            {
                let mut m = self.m.borrow_mut();
                m.scale = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
                m.size = (r.right as f32 / m.scale, r.bottom as f32 / m.scale);
                m.keep_in_view();
                let _ = self.target.borrow_mut().resize(r.right as u32, r.bottom as u32);
            }
            // Ya, y no en el próximo WM_PAINT: si no, el contenido va un paso atrás del borde.
            self.draw();
        }
    }

    // --- Acciones ---

    fn finish_typing(&self) {
        let mut m = self.m.borrow_mut();
        if let Some(t) = m.typing.take() {
            if !t.text.trim().is_empty() {
                let (size, ink) = (m.text_size(), m.ink());
                let item = t.item(&Gauge(&self.gfx), size, ink);
                m.history.add(item);
            }
        }
    }
    fn image(&self) -> Option<Pixels> {
        self.finish_typing();
        let m = self.m.borrow();
        let r = m.history.now.flatten(&self.gfx, &m.base);
        drop(m);
        if r.is_err() {
            self.notice("La tarjeta de video no pudo componer la imagen");
        }
        r.ok()
    }
    /// Para el resultado de un trabajo: el editor pudo cerrarse mientras tanto.
    fn handle(&self) -> isize {
        self.hwnd.0 as isize
    }
    fn version(&self) -> u64 {
        self.m.borrow().history.version
    }
    fn copy(&self) {
        let Some(p) = self.image() else { return };
        let (h, version) = (self.handle(), self.version());
        self.ui.copy_image(p, move |ui, r| {
            let e = ui.editor(h);
            match r {
                Ok(thumb) => {
                    ui.emit(CaptureEvent::CopiedImage(thumb));
                    if let Some(e) = e {
                        e.kept.set(version);
                        e.notice("Imagen copiada");
                    }
                }
                Err(m) => e.map_or_else(|| ui.fail(m.clone()), |e| e.notice(m.clone())),
            }
        });
    }
    fn save(&self) {
        let Some(p) = self.image() else { return };
        let (h, version) = (self.handle(), self.version());
        self.ui.save(p, false, move |ui, r| {
            let e = ui.editor(h);
            match r {
                Ok((path, thumb, copied)) => {
                    if let Some(e) = e {
                        let folder = path.parent().and_then(|p| Some(format!("{}\\{}", p.parent()?.file_name()?.to_string_lossy(), p.file_name()?.to_string_lossy())));
                        e.kept.set(version);
                        e.notice(folder.map_or("Imagen guardada".into(), |f| format!("Guardada en {f}")));
                    }
                    ui.emit(CaptureEvent::Saved { path, thumb, copied });
                }
                Err(m) => e.map_or_else(|| ui.fail(m.clone()), |e| e.notice(m.clone())),
            }
        });
    }
    pub fn read_text(&self) {
        let language = self.ui.options.borrow().ocr_language.clone();
        self.read_in(language);
    }
    fn read_in(&self, language: Option<String>) {
        let Some(p) = self.image() else { return };
        let crop = self.m.borrow().history.now.crop;
        self.m.borrow_mut().panel = Panel::Busy("Leyendo el texto…");
        self.repaint();
        let h = self.handle();
        self.ui.work(move || {
            let all = ocr::languages();
            let mut t = ocr::recognize(&p, language.as_deref())?;
            t.lines.iter_mut().flatten().for_each(|w| w.rect = w.rect.offset(crop.x as f32, crop.y as f32));
            // Con un solo idioma instalado no hay nada que elegir.
            let name = (all.len() > 1).then(|| language.and_then(|l| all.iter().find(|a| a.tag == l).map(|a| a.name.clone())).unwrap_or("Automático".into()));
            Ok((t, name))
        }, move |ui, r| {
            let Some(e) = ui.editor(h) else { return };
            let (panel, notice) = match r {
                // Sin texto se deja cambiar de idioma: puede ser justo por eso.
                Ok((text, language)) if !text.is_empty() || language.is_some() => {
                    let notice = text.is_empty().then(|| "No se encontró texto".to_string());
                    (Panel::Text { text, picked: None, language }, notice)
                }
                Ok(_) => (Panel::Tools, Some("No se encontró texto".into())),
                Err(m) => (Panel::Tools, Some(m)),
            };
            e.m.borrow_mut().panel = panel;
            e.repaint();
            if let Some(n) = notice {
                e.notice(n);
            }
        });
    }
    fn next_language(&self) {
        let now = match &self.m.borrow().panel {
            Panel::Text { language: Some(l), .. } => l.clone(),
            _ => return,
        };
        let h = self.handle();
        self.ui.work(|| Ok(ocr::languages()), move |ui, all| {
            let (Some(e), Ok(all)) = (ui.editor(h), all) else { return };
            let next = all.iter().position(|l| l.name == now).map_or(0, |i| i + 1);
            e.read_in(all.get(next).map(|l| l.tag.clone()));
        });
    }
    fn read_codes(&self) {
        let Some(p) = self.image() else { return };
        self.m.borrow_mut().panel = Panel::Busy("Buscando códigos…");
        self.repaint();
        let h = self.handle();
        self.ui.work(move || Ok(codes::decode(&p)), move |ui, r| {
            let v = r.unwrap_or_default();
            if let Some(e) = ui.editor(h) {
                let none = v.is_empty();
                e.m.borrow_mut().panel = if none { Panel::Tools } else { Panel::Codes(v.clone()) };
                e.repaint();
                if none {
                    e.notice("No se encontró ningún código");
                }
            }
            ui.emit(CaptureEvent::Codes(v));
        });
    }
    fn copy_text(&self, all: bool) {
        let text = match &self.m.borrow().panel {
            Panel::Text { text, picked: Some((a, b)), .. } if !all => text.range(*a, *b),
            Panel::Text { text, .. } => text.text(),
            Panel::Codes(v) => v.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n"),
            _ => return,
        };
        if text.is_empty() {
            return;
        }
        let h = self.handle();
        self.ui.copy_text(text, move |ui, r| {
            let ok = r.is_ok();
            if let Some(e) = ui.editor(h) {
                e.notice(r.err().unwrap_or("Texto copiado".into()));
            }
            if ok {
                ui.emit(CaptureEvent::CopiedText);
            }
        });
    }
    /// Lo elegido, o todo. Lo que se haga con ello lo decide Islet.
    fn translate(&self) {
        let text = match &self.m.borrow().panel {
            Panel::Text { text, picked: Some((a, b)), .. } => text.range(*a, *b),
            Panel::Text { text, .. } => text.text(),
            _ => return,
        };
        if !text.trim().is_empty() {
            self.ui.emit(CaptureEvent::Translate(text));
        }
    }
    fn step(&self, back: bool) {
        self.finish_typing();
        {
            let mut m = self.m.borrow_mut();
            if !m.enabled(if back { Btn::Undo } else { Btn::Redo }) {
                return;
            }
            if back { m.history.undo() } else { m.history.redo() };
            m.keep_in_view();
        }
        self.repaint();
    }
    fn choose(&self, t: Tool) {
        self.finish_typing();
        self.m.borrow_mut().tool = t;
        self.repaint();
    }
    fn pin(&self) {
        let on = {
            let mut m = self.m.borrow_mut();
            m.pinned = !m.pinned;
            m.pinned
        };
        let _ = unsafe { SetWindowPos(self.hwnd, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        self.repaint();
    }
    fn is_loose(&self) -> bool {
        self.version() != self.kept.get() && self.m.borrow().history.can().0
    }
    /// La imagen, si tiene dibujos que no se han copiado ni guardado.
    pub fn unsaved(&self) -> Option<Pixels> {
        self.finish_typing();
        self.is_loose().then(|| self.image()).flatten()
    }
    /// Con dibujos sin guardar, la primera vez solo avisa.
    fn close(&self) {
        if self.is_loose() && !self.warned.replace(true) {
            return self.notice("Hay cambios sin guardar: cierra otra vez para descartarlos");
        }
        let h = self.handle();
        self.ui.mailbox.send(move |ui| ui.close_editor(HWND(h as _)));
    }
    fn press(&self, b: Btn) {
        if !self.m.borrow().enabled(b) {
            return;
        }
        match b {
            Btn::Undo => self.step(true),
            Btn::Redo => self.step(false),
            Btn::ReadText => self.read_text(),
            Btn::ReadCode => self.read_codes(),
            Btn::Pin => self.pin(),
            Btn::Copy => self.copy(),
            Btn::Save => self.save(),
            Btn::Close => self.close(),
            Btn::Tool(t) => self.choose(t),
            Btn::Color(i) => {
                let mut m = self.m.borrow_mut();
                m.color = i;
                // Elegir color con el borrador en la mano es querer dibujar.
                if matches!(m.tool, Tool::Eraser | Tool::Mosaic | Tool::Crop) {
                    m.tool = Tool::Pen;
                }
            }
            Btn::Width(i) => self.m.borrow_mut().width = i,
            Btn::CopyAll => self.copy_text(true),
            Btn::CopyPart => self.copy_text(false),
            Btn::Translate => self.translate(),
            Btn::Language => self.next_language(),
            Btn::Done => self.m.borrow_mut().panel = Panel::Tools,
        }
        self.repaint();
    }

    // --- Teclado ---

    fn key(&self, k: VIRTUAL_KEY) {
        let typing = self.m.borrow().typing.is_some();
        if ctrl() {
            let reading = matches!(self.m.borrow().panel, Panel::Text { .. } | Panel::Codes(_));
            match k {
                VK_Z => self.step(!shift()),
                VK_Y => self.step(false),
                VK_C if reading => self.copy_text(false),
                VK_A if reading => {
                    if let Panel::Text { text, picked, .. } = &mut self.m.borrow_mut().panel {
                        *picked = text.words().count().checked_sub(1).map(|n| (0, n));
                    }
                    self.repaint();
                }
                VK_C => self.copy(),
                VK_S => self.save(),
                VK_0 => {
                    self.m.borrow_mut().zoom_at((0.0, 0.0), 0.0);
                    self.repaint();
                }
                _ => {}
            }
            return;
        }
        if typing {
            let mut m = self.m.borrow_mut();
            if let Some(t) = &mut m.typing {
                match k {
                    VK_LEFT => t.left(),
                    VK_RIGHT => t.right(),
                    VK_HOME => t.home(),
                    VK_END => t.end(),
                    VK_DELETE => t.delete(),
                    VK_ESCAPE => {
                        drop(m);
                        self.finish_typing();
                    }
                    _ => {}
                }
            }
            return self.repaint();
        }
        match k {
            VK_ESCAPE => {
                let back = {
                    let mut m = self.m.borrow_mut();
                    let open = !matches!(m.panel, Panel::Tools | Panel::Busy(_));
                    if m.draft.take().is_some() {
                        true
                    } else if open {
                        m.panel = Panel::Tools;
                        true
                    } else {
                        false
                    }
                };
                if back { self.repaint() } else { self.close() }
            }
            _ if matches!(self.m.borrow().panel, Panel::Tools) => {
                if let Some(t) = Tool::ALL.into_iter().find(|t| t.label().1 as u16 == k.0) {
                    self.choose(t);
                }
            }
            _ => {}
        }
    }
    fn character(&self, c: char) {
        {
            let mut m = self.m.borrow_mut();
            let Some(t) = &mut m.typing else { return };
            match c {
                '\u{8}' => t.backspace(),
                '\r' => t.insert("\n"),
                c if !c.is_control() => t.insert(c.encode_utf8(&mut [0; 4])),
                _ => return,
            }
        }
        self.repaint();
    }

    // --- Ratón ---

    fn point(&self, l: LPARAM) -> Pt {
        let k = self.m.borrow().scale;
        (l.0 as i16 as f32 / k, (l.0 >> 16) as i16 as f32 / k)
    }
    fn down(&self, p: Pt, pan: bool) {
        unsafe { SetCapture(self.hwnd) };
        let button = self.m.borrow().button_at(p);
        if button != Some(Btn::Close) {
            self.warned.set(false);
        }
        if button.is_some() && !pan {
            self.m.borrow_mut().down = button;
            return self.repaint();
        }
        let writing = self.m.borrow().typing.is_some();
        self.finish_typing();
        let mut m = self.m.borrow_mut();
        let at = m.place().to_image(p);
        m.draft = match (&m.panel, m.tool) {
            _ if pan => Some(Draft::Pan(p)),
            _ if !m.well().contains(p.0, p.1) => None,
            (Panel::Text { text, .. }, _) => text.nearest(at.0, at.1).map(Draft::Words),
            (Panel::Tools, Tool::Pen | Tool::Marker) => Some(Draft::Stroke(vec![at])),
            (Panel::Tools, Tool::Eraser) => Some(Draft::Erase),
            // El clic que termina un texto no empieza otro.
            (Panel::Tools, Tool::Text) if writing => None,
            (Panel::Tools, Tool::Text) => {
                let half = m.text_size() * islet_gfx::LINE_HEIGHT / 2.0;
                m.typing = Some(Typing { at: (at.0, at.1 - half), text: String::new(), caret: 0 });
                None
            }
            (Panel::Tools, _) => Some(Draft::Drag(at, at)),
            _ => None,
        };
        if let (Some(Draft::Words(_)), Panel::Text { picked, .. }) = (&m.draft.clone(), &mut m.panel) {
            *picked = None;
        }
        drop(m);
        self.erase(p);
        self.repaint();
    }
    fn erase(&self, p: Pt) {
        let mut m = self.m.borrow_mut();
        if m.draft != Some(Draft::Erase) {
            return;
        }
        let (at, r) = (m.place().to_image(p), ERASER / m.place().zoom);
        // De arriba hacia abajo y uno por vez: lo que se ve encima es lo que se quita.
        if let Some(i) = m.history.now.items.iter().rposition(|i| i.hit(at, r)) {
            m.history.change(|s| {
                s.items.remove(i);
            });
        }
    }
    fn moved(&self, p: Pt) {
        let mut m = self.m.borrow_mut();
        let k = m.place();
        let at = k.to_image(p);
        let crop = m.history.now.crop;
        let clamp = |q: Pt| (q.0.clamp(crop.x as f32, crop.right() as f32), q.1.clamp(crop.y as f32, crop.bottom() as f32));
        let bounded = matches!(m.tool, Tool::Mosaic | Tool::Crop);
        let mut hover = None;
        match m.draft.take() {
            Some(Draft::Stroke(mut v)) => {
                // Con Mayús, línea recta.
                if shift() {
                    v.truncate(1);
                }
                if v.last().is_none_or(|q| (q.0 - at.0).hypot(q.1 - at.1) * k.zoom >= 1.5) {
                    v.push(at);
                }
                m.draft = Some(Draft::Stroke(v));
            }
            Some(Draft::Drag(a, _)) => m.draft = Some(if bounded { Draft::Drag(clamp(a), clamp(at)) } else { Draft::Drag(a, at) }),
            Some(Draft::Words(a)) => {
                if let Panel::Text { text, picked, .. } = &mut m.panel {
                    *picked = text.nearest(at.0, at.1).map(|b| (a, b));
                }
                m.draft = Some(Draft::Words(a));
            }
            Some(Draft::Pan(from)) => {
                m.pan = (m.pan.0 + p.0 - from.0, m.pan.1 + p.1 - from.1);
                m.keep_in_view();
                m.draft = Some(Draft::Pan(p));
            }
            Some(Draft::Erase) => {
                m.draft = Some(Draft::Erase);
                drop(m);
                self.erase(p);
                return self.repaint();
            }
            None => {
                hover = m.button_at(p);
                if hover == m.hover {
                    return;
                }
            }
        }
        m.hover = hover;
        drop(m);
        let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut t) };
        self.repaint();
    }
    fn up(&self, p: Pt) {
        // Antes de soltar el ratón: al hacerlo, Windows avisa y ese aviso descarta lo que esté a medias.
        let (button, item, draft) = {
            let mut m = self.m.borrow_mut();
            (m.down.take(), m.drafted(), m.draft.take())
        };
        let _ = unsafe { ReleaseCapture() };
        self.repaint();
        if let Some(b) = button {
            if self.m.borrow().button_at(p) == Some(b) {
                self.press(b);
            }
            return;
        }
        let Some(draft) = draft else { return };
        let mut m = self.m.borrow_mut();
        // Un clic sin arrastrar no deja una flecha de un píxel.
        let zoom = m.place().zoom;
        let real = |a: Pt, b: Pt| (a.0 - b.0).hypot(a.1 - b.1) * zoom >= 4.0;
        let mut failed = false;
        match draft {
            Draft::Stroke(_) => {
                if let Some(i) = item {
                    m.history.add(i);
                }
            }
            Draft::Drag(a, b) if real(a, b) => {
                let zone = pixels_of(rect_of(a, b), m.history.now.crop);
                match m.tool {
                    Tool::Crop if zone.w >= 8 && zone.h >= 8 => {
                        m.history.change(|s| s.crop = zone);
                        (m.zoom, m.pan) = (1.0, (0.0, 0.0));
                    }
                    Tool::Mosaic if !zone.is_empty() => match m.history.now.patch(&self.gfx, &m.base, zone) {
                        Ok(i) => m.history.add(i),
                        Err(_) => failed = true,
                    },
                    _ => {
                        if let Some(i) = item {
                            m.history.add(i);
                        }
                    }
                }
            }
            _ => {}
        }
        drop(m);
        if failed {
            self.notice("No se pudo pixelar esa zona");
        }
    }
    fn frame(&self) -> i32 {
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd).max(96);
            GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        }
    }
    /// Bordes para cambiar el tamaño, barras para mover y lo demás para dibujar.
    fn part(&self, l: LPARAM) -> u32 {
        let mut q = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        let _ = unsafe { ScreenToClient(self.hwnd, &mut q) };
        let m = self.m.borrow();
        let p = (q.x as f32 / m.scale, q.y as f32 / m.scale);
        if !unsafe { IsZoomed(self.hwnd) }.as_bool() {
            let side = |v: f32, max: f32| if v < 6.0 { 0 } else if v >= max - 6.0 { 2 } else { 1 };
            let hit = [[HTTOPLEFT, HTTOP, HTTOPRIGHT], [HTLEFT, HTCLIENT, HTRIGHT], [HTBOTTOMLEFT, HTBOTTOM, HTBOTTOMRIGHT]][side(p.1, m.size.1)][side(p.0, m.size.0)];
            if hit != HTCLIENT {
                return hit;
            }
        }
        if m.well().contains(p.0, p.1) || m.button_at(p).is_some() { HTCLIENT } else { HTCAPTION }
    }
    fn cursor(&self) -> bool {
        let mut q = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut q);
            let _ = ScreenToClient(self.hwnd, &mut q);
        }
        let m = self.m.borrow();
        let p = (q.x as f32 / m.scale, q.y as f32 / m.scale);
        let id = match (&m.panel, m.tool) {
            _ if matches!(m.draft, Some(Draft::Pan(_))) => IDC_SIZEALL,
            _ if !m.well().contains(p.0, p.1) => IDC_ARROW,
            (Panel::Text { .. }, _) | (Panel::Tools, Tool::Text) => IDC_IBEAM,
            (Panel::Tools, _) => IDC_CROSS,
            _ => IDC_ARROW,
        };
        unsafe { SetCursor(LoadCursorW(None, id).ok()) };
        true
    }
}
fn corner(work: Zone, w: i32, h: i32) -> Zone {
    Zone::new(work.right() - w - 8, work.bottom() - h - 8, w, h)
}

impl View for Editor {
    fn message(&self, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match m {
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(h), None) };
                self.draw();
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            // Sin marco: el área cliente es toda la ventana. Maximizada, Windows la saca un borde de la pantalla.
            WM_NCCALCSIZE if w.0 != 0 => unsafe {
                if IsZoomed(h).as_bool() {
                    let (r, f) = (&mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0], self.frame());
                    (r.left, r.top, r.right, r.bottom) = (r.left + f, r.top + f, r.right - f, r.bottom - f);
                }
            },
            WM_NCHITTEST => return Some(LRESULT(self.part(l) as isize)),
            WM_NCACTIVATE => return Some(LRESULT(1)),
            WM_NCPAINT => {}
            WM_GETMINMAXINFO => unsafe {
                let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (MIN_SIZE.0 * k) as i32, y: (MIN_SIZE.1 * k) as i32 };
            },
            WM_SIZE => self.size_changed(),
            WM_DPICHANGED => unsafe {
                let r = Zone::from(*(l.0 as *const RECT));
                let _ = SetWindowPos(h, None, r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE);
                self.size_changed();
            },
            WM_DISPLAYCHANGE => self.repaint(),
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => return self.cursor().then_some(LRESULT(1)),
            WM_MOUSEMOVE => self.moved(self.point(l)),
            WM_MOUSELEAVE => {
                self.m.borrow_mut().hover = None;
                self.repaint();
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.down(self.point(l), false),
            WM_MBUTTONDOWN => self.down(self.point(l), true),
            WM_LBUTTONUP | WM_MBUTTONUP => self.up(self.point(l)),
            WM_CAPTURECHANGED => {
                let mut m = self.m.borrow_mut();
                (m.down, m.draft) = (None, None);
                drop(m);
                self.repaint();
            }
            WM_MOUSEWHEEL => {
                let mut q = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                let _ = unsafe { ScreenToClient(h, &mut q) };
                let mut m = self.m.borrow_mut();
                let (p, turns) = ((q.x as f32 / m.scale, q.y as f32 / m.scale), (w.0 >> 16) as i16 as f32 / 120.0);
                // Lo que se está escribiendo mide según el acercamiento: cambiarlo a medias lo agrandaría.
                if m.typing.is_none() && m.draft.is_none() {
                    m.zoom_at(p, 1.2f32.powf(turns));
                }
                drop(m);
                self.repaint();
            }
            WM_KEYDOWN => self.key(VIRTUAL_KEY(w.0 as u16)),
            WM_CHAR => {
                let unit = w.0 as u16;
                if (0xD800..0xDC00).contains(&unit) {
                    self.half.set(unit);
                } else {
                    let pair = [self.half.take(), unit];
                    let units = if pair[0] == 0 { &pair[1..] } else { &pair[..] };
                    char::decode_utf16(units.iter().copied()).flatten().for_each(|c| self.character(c));
                }
            }
            WM_TIMER if w.0 == TIMER_NOTICE => {
                let _ = unsafe { KillTimer(Some(h), TIMER_NOTICE) };
                self.m.borrow_mut().notice = None;
                self.repaint();
            }
            WM_CLOSE => self.close(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

#[cfg(test)]
impl Editor {
    fn physical(&self, (x, y): Pt) -> (i32, i32) {
        let k = self.m.borrow().scale;
        ((x * k).round() as i32, (y * k).round() as i32)
    }
    /// Centro de un botón, en píxeles de la ventana.
    pub fn spot(&self, b: Btn) -> (i32, i32) {
        let at = self.m.borrow().buttons().into_iter().find(|x| x.0 == b).expect("ese botón no está a la vista").1.center();
        self.physical(at)
    }
    /// De la imagen a la ventana.
    pub fn screen_of(&self, (x, y): Pt) -> (i32, i32) {
        let r = self.m.borrow().place().to_view(islet_gfx::Rect::new(x, y, 0.0, 0.0));
        self.physical((r.x, r.y))
    }
    pub fn reading(&self) -> bool {
        matches!(self.m.borrow().panel, Panel::Text { .. })
    }
}
