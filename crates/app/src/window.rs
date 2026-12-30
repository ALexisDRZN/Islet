//! Ventanas y bucle principal.
//!
//! Son dos: una **visual**, que dibuja y deja pasar todos los clics, y otra de **entrada**, invisible, recortada en
//! cada cuadro a la silueta exacta. Así los clics de fuera llegan siempre a lo que haya debajo, también a media
//! animación, y la sombra se dibuja sin estorbar.
//!
//! `wndproc` solo encola; el bucle procesa la cola, avanza y dibuja. Los menús y el arrastre traen su propio bucle:
//! mientras duran, un temporizador hace avanzar la isla.
use crate::{activity::Notice, app::{App, Key, Out}, clock::Now, drop, front, hub::HubOut, hud, os::{self, Ahead, Marks, Pick, Screen}, place::{self, Frame}, probe::Probe, services::{News, Post, Services}, shell::{CANVAS, COMPACT_H}, ui::Kind, views::View};
use islet_core::{config::Corner, Chord, Config, Shortcut, Shortcuts, Sink, Spring};
use islet_gfx::{Gfx, WindowTarget};
use islet_media::Media;
use islet_system::System;
use islet_web::ScreenRect;
use std::{cell::{Cell, RefCell}, collections::VecDeque, path::PathBuf, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, PoisonError}, thread::JoinHandle, time::{Duration, Instant}};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CreatePolyPolygonRgn, CreateRectRgn, DeleteObject, ScreenToClient, SetWindowRgn, WINDING};
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, Ole::{OleInitialize, OleUninitialize, RevokeDragDrop}, Power::*, RemoteDesktop::*, SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS}, Threading::{CreateMutexW, GetCurrentProcess, TerminateProcess}};
use windows::Win32::UI::{Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK}, Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, Shell::NIN_SELECT, WindowsAndMessaging::*};

#[path = "hub/main.rs"]
mod hub_main;
mod style;

pub enum Input {
    Move(i32, i32),
    Leave,
    Down(i32, i32, bool),
    Up(i32, i32),
    Cancel,
    Right,
    Wheel(i32, i32, f32),
    Key(Key, bool, bool),
    Text(String),
    Blur,
    HotKey(Shortcut),
    /// Combinación pulsada mientras se graba un atajo.
    Chord(Chord),
    /// Clic en el icono de la bandeja.
    Tray,
    Show,
    TrayMenu,
    DragEnter(Vec<PathBuf>),
    /// Coordenadas de pantalla.
    DragMove(i32, i32),
    DragLeave,
    Drop(i32, i32, Vec<PathBuf>),
    /// Resolución, DPI, monitores o barra de tareas.
    Display,
    /// Otra ventana pasó al frente.
    Front(HWND),
    /// Pantalla apagada o sesión bloqueada.
    Asleep(bool),
    /// Ahorro de batería de Windows.
    Saver(bool),
    Locked(bool),
    Settings,
    ExplorerRestarted,
    Quit,
}

thread_local! {
    static INPUT: RefCell<VecDeque<Input>> = const { RefCell::new(VecDeque::new()) };
    static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<Out>> = const { RefCell::new(Vec::new()) };
    static CURSOR: Cell<PCWSTR> = const { Cell::new(IDC_ARROW) };
    /// Se está grabando un atajo: las teclas son la combinación, no órdenes.
    static LEARNING: Cell<bool> = const { Cell::new(false) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static HIGH: Cell<u16> = const { Cell::new(0) };
    static NAMES: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}
pub fn post(i: Input) {
    // Puede llegar un mensaje síncrono mientras se vacía la cola; perderlo es mejor que un pánico en un callback.
    INPUT.with(|q| {
        if let Ok(mut q) = q.try_borrow_mut() {
            q.push_back(i)
        }
    });
}

const WM_EVENTS: u32 = WM_APP + 1;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const MODAL: usize = 1;
/// Seguir al ratón a otro monitor: basta con enterarse en un segundo.
const FOLLOW: Duration = Duration::from_secs(1);

/// Eventos de los servicios, que llegan de otros hilos.
#[derive(Default)]
struct Mail {
    queue: Mutex<Vec<News>>,
    rung: AtomicBool,
}
impl Mail {
    fn take(&self) -> Vec<News> {
        self.rung.store(false, Ordering::SeqCst);
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
    fn sink(self: &Arc<Self>, h: HWND) -> Sink {
        let post = self.post(h);
        Arc::new(move |e| post(News::Core(e)))
    }
    fn post(self: &Arc<Self>, h: HWND) -> Post {
        let (me, h) = (self.clone(), h.0 as isize);
        Arc::new(move |e| {
            me.queue.lock().unwrap_or_else(PoisonError::into_inner).push(e);
            if !me.rung.swap(true, Ordering::SeqCst) {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as _)), WM_EVENTS, WPARAM(0), LPARAM(0));
                }
            }
        })
    }
}

fn xy(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}
fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
fn key(vk: u16, ctrl: bool) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        VK_ESCAPE => Key::Esc,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Back,
        VK_DELETE => Key::Delete,
        VK_A if ctrl => Key::All,
        VK_C if ctrl => Key::Copy,
        VK_X if ctrl => Key::Cut,
        VK_V if ctrl => Key::Paste,
        VK_Z if ctrl => Key::Undo,
        _ => return None,
    })
}
/// Junta los pares suplentes (emojis) y descarta los códigos de control.
fn typed(c: u16) -> Option<String> {
    let high = HIGH.replace(0);
    if (0xD800..0xDC00).contains(&c) {
        HIGH.set(c);
        return None;
    }
    let s = if (0xDC00..0xE000).contains(&c) { String::from_utf16(&[high, c]).ok()? } else { String::from_utf16(&[c]).ok()? };
    (!s.chars().any(char::is_control)).then_some(s)
}

unsafe extern "system" fn input_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = xy(l);
    match m {
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            post(Input::Move(x, y));
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            post(Input::Leave);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(h);
            post(Input::Down(x, y, m == WM_LBUTTONDBLCLK));
        }
        WM_LBUTTONUP => {
            post(Input::Up(x, y));
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => post(Input::Cancel),
        WM_RBUTTONUP => post(Input::Right),
        WM_MOUSEWHEEL => {
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            post(Input::Wheel(p.x, p.y, (w.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSCHAR if LEARNING.get() => {
            let k = VIRTUAL_KEY(w.0 as u16);
            // De Impr Pant, Windows solo avisa cuando se suelta.
            let pressed = matches!(m, WM_KEYDOWN | WM_SYSKEYDOWN) || (m == WM_KEYUP && k == VK_SNAPSHOT);
            let modifier = [VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU, VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_LWIN, VK_RWIN, VK_CAPITAL].contains(&k);
            if pressed && !modifier && l.0 & (1 << 30) == 0 || m == WM_KEYUP && pressed {
                post(Input::Chord(Chord::new(held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT), k.0 as u8)));
            }
        }
        WM_KEYDOWN => {
            // AltGr llega como Ctrl+Alt: no es un atajo, es una letra.
            let ctrl = held(VK_CONTROL) && !held(VK_MENU);
            // Dejar apretado Entrar no debe repetir la acción de un botón.
            let repeated = l.0 & (1 << 30) != 0;
            match key(w.0 as u16, ctrl) {
                Some(Key::Enter | Key::Space) if repeated => {}
                Some(k) => post(Input::Key(k, ctrl, held(VK_SHIFT))),
                None => return DefWindowProcW(h, m, w, l),
            }
        }
        WM_CHAR => {
            if let Some(s) = typed(w.0 as u16) {
                post(Input::Text(s));
            }
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ACTIVATE => {
            if w.0 as u32 & 0xFFFF == WA_INACTIVE {
                post(Input::Blur);
            }
        }
        WM_SETCURSOR => {
            if let Ok(c) = LoadCursorW(None, CURSOR.get()) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        WM_HOTKEY => {
            if let Some(k) = Shortcut::ALL.get(w.0) {
                post(Input::HotKey(*k));
            }
        }
        os::WM_TRAY => match l.0 as u32 & 0xFFFF {
            NIN_SELECT | NIN_KEYSELECT => post(Input::Tray),
            WM_CONTEXTMENU => post(Input::TrayMenu),
            _ => {}
        },
        WM_DISPLAYCHANGE | WM_DPICHANGED => post(Input::Display),
        WM_SETTINGCHANGE => {
            post(Input::Settings);
            post(Input::Display);
        }
        WM_POWERBROADCAST => {
            if w.0 as u32 == PBT_POWERSETTINGCHANGE && l.0 != 0 {
                let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    post(Input::Asleep(s.Data[0] == 0));
                } else if s.PowerSetting == GUID_POWER_SAVING_STATUS {
                    post(Input::Saver(s.Data[0] != 0));
                }
            } else if w.0 as u32 == PBT_APMSUSPEND {
                // Al volver de aquí la PC se duerme.
                with_main(|m| m.services.extra.sleep());
            }
            return LRESULT(1);
        }
        WM_WTSSESSION_CHANGE => match w.0 as u32 {
            WTS_SESSION_LOCK => post(Input::Locked(true)),
            WTS_SESSION_UNLOCK => post(Input::Locked(false)),
            _ => {}
        },
        WM_TIMER if w.0 == MODAL => {
            // Dentro de un bucle modal. Lo que abra otro modal espera a que este termine.
            MAIN.with(|m| {
                if let Ok(mut m) = m.try_borrow_mut() {
                    if let Some(m) = m.as_mut() {
                        m.tick();
                    }
                }
            });
        }
        WM_CLOSE | WM_ENDSESSION => {
            if m == WM_CLOSE || w.0 != 0 {
                post(Input::Quit);
            }
            if m == WM_ENDSESSION && w.0 != 0 {
                // Al volver de aquí Windows puede terminar el proceso.
                with_main(|m| {
                    let video = m.services.extra.finish_capture();
                    m.save_pending();
                    m.hub_finish();
                    m.hub_let_go();
                    let _ = video.map(JoinHandle::join);
                });
            }
        }
        WM_EVENTS => {}
        _ => {
            let (show, taskbar) = NAMES.get();
            if m == show && m != 0 {
                post(Input::Show);
            } else if m == taskbar && m != 0 {
                post(Input::ExplorerRestarted);
            } else {
                return DefWindowProcW(h, m, w, l);
            }
        }
    }
    LRESULT(0)
}
unsafe extern "system" fn visual_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    DefWindowProcW(h, m, w, l)
}
unsafe extern "system" fn front_changed(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    post(Input::Front(h));
}

/// Qué se ve en la pantalla.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Island,
    /// Solo el contador de FPS, con un juego a pantalla completa.
    Hud,
    Hidden,
}

/// Dónde quedó la ventana y con qué se calculó: si nada cambia, no se toca.
#[derive(Clone, Debug, PartialEq)]
struct Layout {
    screen: Screen,
    scale: f32,
    corner: Option<Corner>,
    frame: Frame,
}
/// La isla en la mano. Todo en píxeles físicos.
struct Carry {
    /// Del ancla de la compacta al puntero.
    hold: (f32, f32),
    /// Por dónde ha pasado el ancla en el último instante, para saber con qué impulso se suelta.
    trail: VecDeque<(f64, f32, f32)>,
    from: (f32, f32),
    /// Imán del centro de arriba: cuánto jala, y hacia dónde.
    pull: Spring,
    home: (f32, f32),
}
impl Carry {
    const MEMORY: f64 = 0.09;
    fn note(&mut self, t: f64, at: (f32, f32)) {
        self.trail.push_back((t, at.0, at.1));
        while self.trail.len() > 2 && self.trail.front().is_some_and(|p| t - p.0 > Self::MEMORY) {
            self.trail.pop_front();
        }
    }
    /// Píxeles por segundo.
    fn speed(&self) -> (f32, f32) {
        match (self.trail.front(), self.trail.back()) {
            (Some(a), Some(b)) if (0.01..=2.0 * Self::MEMORY).contains(&(b.0 - a.0)) => {
                let dt = (b.0 - a.0) as f32;
                ((b.1 - a.1) / dt, (b.2 - a.2) / dt)
            }
            _ => (0.0, 0.0),
        }
    }
}

pub struct Main {
    pub app: App,
    gfx: Gfx,
    target: Option<WindowTarget>,
    visual: HWND,
    pub input: HWND,
    media: Option<Media>,
    system: Option<System>,
    pub services: Services,
    mail: Arc<Mail>,
    start: Instant,
    last: Instant,
    screens: Vec<Screen>,
    layout: Option<Layout>,
    /// Esquina de las ventanas ahora mismo, y la que les toca.
    pub origin: (i32, i32),
    base: (i32, i32),
    /// Lo que falta para llegar a ella.
    slide: [Spring; 2],
    carry: Option<Carry>,
    /// Monitor al que se fue siguiendo al ratón.
    visit: Option<String>,
    follow_at: Instant,
    pub scale: f32,
    mode: Mode,
    /// Hay algo a pantalla completa, o un programa ante el que ocultarse.
    hidden: bool,
    covered: bool,
    blocked: bool,
    /// Último programa que se miró: proceso y ruta.
    ahead: (u32, Option<PathBuf>),
    /// Atajos registrados, y si están en pausa porque se graba uno.
    keys: Option<(Shortcuts, bool)>,
    /// Si las ventanas están excluidas de las capturas.
    unseen: bool,
    /// Lo último que se pidió a los sensores de la GPU.
    gpu: bool,
    asleep: bool,
    locked: bool,
    /// Último programa del usuario que tuvo el teclado: a él se le devuelve.
    outside: Option<HWND>,
    /// Lo que está a pantalla completa en el monitor de la isla.
    cover: Option<HWND>,
    /// Solo pruebas: como si hubiera algo a pantalla completa.
    pretend: bool,
    /// Configuración por guardar. Se espera a que termine la animación.
    save_at: Option<Instant>,
    save_failed: bool,
    dressed: style::Dressed,
    region: Vec<(i32, i32)>,
    visual_at: Instant,
    retry_at: Option<Instant>,
    stop_at: Option<Instant>,
    tray: os::Tray,
    quit: bool,
    probe: Option<Probe>,
}

impl Main {
    pub fn on_screen(&self) -> bool {
        self.mode == Mode::Island && !self.hidden
    }
    /// Para la prueba del contador: finge un juego a pantalla completa y dice cómo quedaron las ventanas.
    pub fn pretend_game(&mut self, on: bool) {
        self.pretend = on;
        self.check_front();
    }
    pub fn windows(&self) -> String {
        let mut r = RECT::default();
        let (shown, input, hit) = unsafe {
            let _ = GetWindowRect(self.visual, &mut r);
            let mid = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            (IsWindowVisible(self.visual).as_bool(), IsWindowVisible(self.input).as_bool(), WindowFromPoint(mid))
        };
        format!("dibujo {} en {},{} de {}x{}; entrada {}; un clic en su centro {}", if shown { "visible" } else { "oculto" }, r.left, r.top, r.right - r.left, r.bottom - r.top,
            if input { "visible" } else { "oculta" }, if hit == self.visual || hit == self.input { "lo recibe la isla" } else { "pasa a lo de abajo" })
    }
    pub fn stop(&mut self) {
        self.stop_at = Some(Instant::now());
    }
    fn mark(&mut self, what: &str) {
        if let Some(p) = &mut self.probe {
            p.mark(what, self.start.elapsed());
        }
    }
    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        ((x as f32 + 0.5) / self.scale, (y as f32 + 0.5) / self.scale)
    }
    pub fn screen_point(&self, x: i32, y: i32) -> (f32, f32) {
        let mut p = POINT { x, y };
        unsafe {
            let _ = ScreenToClient(self.input, &mut p);
        }
        self.point(p.x, p.y)
    }
    /// Tamaño lógico del lienzo.
    fn canvas(&self) -> (f32, f32) {
        if self.mode == Mode::Hud { hud::SIZE } else { CANVAS }
    }
    /// Pone las ventanas donde toca. `glide`: la isla se desliza hasta allí en vez de aparecer.
    fn place(&mut self, glide: bool) {
        if self.carry.is_some() {
            return;
        }
        self.screens = os::screens();
        let c = &self.app.s.config;
        let named = |id: &str| self.screens.iter().find(|s| s.id == id);
        let visit = self.visit.as_deref().filter(|_| c.follow_mouse);
        let Some(s) = visit.and_then(named).or_else(|| named(&c.screen)).or_else(|| self.screens.iter().find(|s| s.primary)).or(self.screens.first()).cloned() else { return };
        let corner = (self.mode == Mode::Hud).then_some(c.fps_corner);
        let scale = self.scale_on(&s);
        let px = |n: f32| (n * scale).round() as i32;
        let size = self.canvas();
        let (w, h) = (px(size.0), px(size.1));
        let (base, frame) = match corner {
            None => {
                let area = s.area(scale);
                let ((x, y), f) = place::frame(&area, c.top_margin, place::anchor(&area, c.top_margin, c.spot(&s.id)), c.tucked);
                ((s.work.left + px(x), s.work.top + px(y)), f)
            }
            Some(c) => {
                let room = s.full.right - s.full.left - w;
                let x = match c {
                    Corner::Left => 0,
                    Corner::Center => room / 2,
                    Corner::Right => room,
                };
                ((s.full.left + x, s.work.top), Frame::default())
            }
        };
        let new = Layout { screen: s, scale, corner, frame };
        if self.layout.as_ref() == Some(&new) && self.base == base && (corner.is_some() || *self.app.shell.frame() == frame) {
            return;
        }
        let glide = glide && !self.app.ui.instant && self.mode == Mode::Island && self.layout.as_ref().is_some_and(|l| l.corner.is_none() && l.scale == scale);
        for (s, d) in self.slide.iter_mut().zip([self.origin.0 - base.0, self.origin.1 - base.1]) {
            s.snap(if glide { d as f32 } else { 0.0 });
            s.to(0.0);
        }
        if corner.is_none() {
            self.app.shell.reframe(frame, glide);
        }
        (self.base, self.scale, self.app.s.screen) = (base, scale, new.screen.id.clone());
        self.layout = Some(new);
        self.origin = self.shown_at();
        unsafe {
            for h_wnd in [self.visual, self.input] {
                let _ = SetWindowPos(h_wnd, Some(HWND_TOPMOST), self.origin.0, self.origin.1, w, h, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
        }
        if let Some(t) = &mut self.target {
            let _ = t.resize(w as u32, h as u32);
        }
        self.region.clear();
        self.app.dirty = true;
    }
    /// Píxeles físicos por cada uno lógico: la escala de Windows y el tamaño que eligió el usuario.
    fn scale_on(&self, s: &Screen) -> f32 {
        let size = if self.mode == Mode::Hud { 1.0 } else { self.app.s.config.size as f32 / 100.0 };
        s.dpi as f32 / 96.0 * size
    }
    pub fn screen(&self) -> Option<&Screen> {
        self.layout.as_ref().map(|l| &l.screen)
    }
    fn shown_at(&self) -> (i32, i32) {
        (self.base.0 + self.slide[0].value.round() as i32, self.base.1 + self.slide[1].value.round() as i32)
    }
    fn move_to(&mut self, at: (i32, i32)) {
        if at == self.origin {
            return;
        }
        self.origin = at;
        for h in [self.visual, self.input] {
            unsafe {
                let _ = SetWindowPos(h, None, at.0, at.1, 0, 0, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER | SWP_NOSIZE);
            }
        }
    }
    fn sliding(&self) -> bool {
        self.slide.iter().any(|s| !s.at_rest())
    }
    pub fn moving(&self) -> bool {
        self.app.moving() || self.sliding() || self.carry.as_ref().is_some_and(|c| !c.pull.at_rest())
    }
    /// Un paso de lo que mueve a las ventanas mismas.
    fn drift(&mut self, dt: f32) {
        if self.carry.is_some() {
            self.follow_hand(dt);
        } else if self.sliding() {
            self.slide.iter_mut().for_each(|s| s.step(dt));
            self.move_to(self.shown_at());
            // Dibujar es lo que marca el ritmo del monitor.
            self.app.dirty = true;
        }
    }

    // --- Arrastrar la isla ---

    /// Dónde está el ancla de la compacta en la pantalla.
    pub fn anchor_px(&self) -> (f32, f32) {
        let f = self.app.shell.frame();
        (self.origin.0 as f32 + f.x * self.scale, self.origin.1 as f32 + f.top() * self.scale)
    }
    fn grab(&mut self) {
        let Some(p) = os::cursor() else {
            self.app.cancel();
            return;
        };
        let at = ((p.0 - self.origin.0) as f32 / self.scale, (p.1 - self.origin.1) as f32 / self.scale);
        self.app.shell.hold(at);
        self.slide.iter_mut().for_each(|s| s.snap(0.0));
        self.base = self.origin;
        let from = self.anchor_px();
        let hold = (p.0 as f32 - from.0, p.1 as f32 - from.1);
        self.carry = Some(Carry { hold, trail: VecDeque::new(), from, pull: Spring::new(0.0, 0.16, 1.0), home: from });
    }
    /// El monitor donde está ese punto físico.
    fn screen_at(&self, x: f32, y: f32) -> Option<&Screen> {
        let m = os::monitor_at(x as i32, y as i32);
        self.screens.iter().find(|s| s.handle == m)
    }
    fn follow_hand(&mut self, dt: f32) {
        let (Some(p), Some(mut k)) = (os::cursor(), self.carry.take()) else { return };
        let free = (p.0 as f32 - k.hold.0, p.1 as f32 - k.hold.1);
        k.note(self.start.elapsed().as_secs_f64(), free);
        let margin = self.app.s.config.top_margin;
        let mut pulled = false;
        if let Some(s) = self.screen_at(free.0, free.1 + COMPACT_H / 2.0 * self.scale) {
            let (scale, x, y) = (self.scale_on(s), s.work.left as f32, s.work.top as f32);
            let area = s.area(scale);
            if place::pulls(&area, margin, ((free.0 - x) / scale, (free.1 - y) / scale)) {
                let h = place::anchor(&area, margin, None);
                (k.home, pulled) = ((x + h.0 * scale, y + h.1 * scale), true);
            }
        }
        k.pull.to(pulled as u32 as f32);
        if !k.pull.at_rest() {
            k.pull.step(dt);
            self.app.dirty = true;
        }
        let at = (free.0 + (k.home.0 - free.0) * k.pull.value, free.1 + (k.home.1 - free.1) * k.pull.value);
        let now = self.anchor_px();
        self.carry = Some(k);
        self.base = (self.origin.0 + (at.0 - now.0).round() as i32, self.origin.1 + (at.1 - now.1).round() as i32);
        self.move_to(self.base);
    }
    /// Se soltó la isla: se queda ahí, se pega al centro de arriba o, si la lanzaron contra el borde, se esconde.
    fn let_go(&mut self, calm: bool) {
        self.follow_hand(0.0);
        let Some(k) = self.carry.take() else { return };
        let v = if calm { (0.0, 0.0) } else { k.speed() };
        let mut at = self.anchor_px();
        let Some(s) = self.screen_at(at.0, at.1 + COMPACT_H / 2.0 * self.scale).or(self.screen()).cloned() else { return };
        let scale = self.scale_on(&s);
        let (area, margin) = (s.area(scale), self.app.s.config.top_margin);
        let top = (at.1 - s.work.top as f32) / scale;
        let thrown = !calm && v.1 / scale < -900.0 && top + v.1 / scale * 0.12 <= 0.0 && k.from.1 - at.1 >= 15.0 * scale;
        let tuck = !calm && (thrown || top < -12.0);
        if !tuck && k.pull.target == 0.0 {
            // Un poco de inercia: se suelta como algo que pesa.
            at = (at.0 + v.0 * 0.06, at.1 + v.1 * 0.06);
        }
        let local = |at: (f32, f32)| ((at.0 - s.work.left as f32) / scale, (at.1 - s.work.top as f32) / scale);
        let c = &mut self.app.s.config;
        // La tira queda donde la lanzaron, y al sacarla vuelve a la altura que tenía.
        let spot = if tuck { (local(at).0, place::anchor(&area, margin, c.spot(&s.id)).1) } else { local(at) };
        c.set_spot(&s.id, place::settle(&area, margin, spot));
        c.screen = if s.primary { String::new() } else { s.id.clone() };
        self.visit = Some(s.id);
        if tuck {
            self.app.tuck(true);
        }
        self.app.out.push(Out::Config);
        self.place(true);
    }
    /// Se va al monitor donde está el ratón, entrando desde arriba.
    fn follow_mouse(&mut self) {
        let Some(s) = os::cursor().and_then(|p| self.screen_at(p.0 as f32, p.1 as f32)) else { return };
        if self.screen().is_none_or(|n| n.handle == s.handle) {
            return;
        }
        self.visit = Some(s.id.clone());
        self.place(false);
        if !self.app.ui.instant {
            let y = self.app.shell.frame().top() * self.scale + (self.base.1 - self.screen().map_or(0, |s| s.work.top)) as f32;
            self.slide[1].snap(-(y + 60.0 * self.scale));
            self.slide[1].to(0.0);
            self.move_to(self.shown_at());
        }
    }
    fn follows(&self) -> bool {
        self.app.s.config.follow_mouse && self.screens.len() > 1 && self.mode == Mode::Island && self.visible() && !self.app.shell.open && self.carry.is_none()
    }

    fn visible(&self) -> bool {
        self.mode != Mode::Hidden && !self.asleep && !self.locked
    }
    fn update_shown(&mut self) {
        let mode = mode(self.hidden, self.app.s.fps.game().is_some(), self.app.s.extra.recording.is_some());
        if mode == self.mode {
            return;
        }
        let show = |h: HWND, on: bool| unsafe {
            let _ = ShowWindow(h, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        };
        // Se esconde mientras cambia de tamaño y de sitio: nunca se ve la isla en la esquina ni el contador estirado.
        show(self.input, false);
        show(self.visual, false);
        self.mode = mode;
        if mode != Mode::Island {
            self.app.listen(false, false);
        }
        self.app.dirty = true;
        if mode == Mode::Hidden {
            return;
        }
        self.place(false);
        self.draw(&Now::read(self.start));
        show(self.visual, true);
        // El contador no recibe clics: la ventana de entrada sigue oculta.
        show(self.input, mode == Mode::Island);
    }
    /// Qué hay delante, y si ante eso la isla se quita de en medio.
    fn check_front(&mut self) {
        let Some(s) = self.screen().cloned() else { return };
        self.covered = os::fullscreen(self.input, &s, &mut self.cover) || self.pretend;
        let list = &self.app.s.config.hide_apps;
        if list.is_empty() {
            self.blocked = false;
        } else {
            match os::ahead(self.input, &s) {
                Ahead::Same => {}
                Ahead::Nothing => self.blocked = false,
                Ahead::App(h) => {
                    let pid = os::process(h);
                    if self.ahead.0 != pid {
                        self.ahead = (pid, os::program(pid));
                    }
                    self.blocked = self.ahead.1.as_ref().is_some_and(|p| front::matches(list, p));
                }
            }
        }
        self.hidden = front::hides(self.blocked, self.covered && self.app.s.config.hide_in_fullscreen, self.app.insists());
        if self.hidden {
            self.app.cancel();
            self.app.close();
        }
        self.update_shown();
    }
    /// El puntero acaba de llegar: ¿va de paso hacia lo que hay debajo?
    fn passing_by(&self) -> bool {
        let Some((x, y)) = os::cursor().filter(|_| self.app.s.config.give_way && self.app.may_yield()) else { return false };
        self.covered || (os::pointer_speed() > front::RUSH && os::app_under(self.input, x, y))
    }
    /// Registra los atajos como dice la configuración. Mientras se graba uno, ninguno.
    fn sync_keys(&mut self) {
        let now = (self.app.s.config.shortcuts.clone(), self.app.ui.learning.is_some());
        if self.keys.as_ref() == Some(&now) {
            return;
        }
        LEARNING.set(now.1);
        for (i, _) in Shortcut::ALL.iter().enumerate() {
            os::unregister_key(self.input, i as i32);
        }
        if !now.1 {
            let taken = |(i, k): (usize, Shortcut)| now.0.get(k).is_some_and(|c| !os::register_key(self.input, i as i32, c)).then_some(k);
            self.app.s.busy_keys = Shortcut::ALL.into_iter().enumerate().filter_map(taken).collect();
            self.app.dirty = true;
            if self.keys.as_ref().is_none_or(|k| k.0 != now.0) {
                let open = now.0.get(Shortcut::Open).filter(|_| !self.app.s.busy_keys.contains(&Shortcut::Open));
                self.tray.tell(&open.map_or("Islet".into(), |c| format!("Islet · {}", c.label())));
            }
        }
        self.keys = Some(now);
    }
    fn sync_capture(&mut self) {
        let on = self.app.s.config.hide_in_capture;
        // Mientras se graba manda la grabación: ya la dejó fuera y al terminar repone lo que había. Entonces se aplica.
        if on != self.unseen && self.app.s.extra.recording.is_none() {
            let done = [self.visual, self.input].map(|h| os::hide_from_capture(h, on)) == [true; 2];
            self.app.s.capture_refused = on && !done;
            self.unseen = on;
            self.app.dirty = true;
        }
    }
    pub fn hidden_from_capture(&self) -> bool {
        [self.visual, self.input].into_iter().all(os::hidden_from_capture)
    }
    /// Dónde está la isla compacta, en píxeles físicos: de ahí cuelga el navegador.
    fn island(&self) -> ScreenRect {
        let (x, y) = self.anchor_px();
        let px = |n: f32| (n * self.scale).round() as i32;
        ScreenRect::new(x as i32 - px(85.0), y as i32, x as i32 + px(85.0), y as i32 + px(COMPACT_H))
    }
    /// Enciende solo lo que se está mirando y resuelve lo que el convertidor tardó en saber.
    fn attend(&mut self) {
        self.update_shown();
        self.dress();
        self.tend_widgets();
        self.sync_capture();
        let on = self.visible() && ((self.app.shell.open && self.app.shell.view == View::Stats) || self.app.s.fps.game().is_some());
        if on != self.gpu {
            self.gpu = on;
            if self.services.gpu(on) {
                self.app.s.gpu = None;
            }
        }
        self.hub_attend();
        let s = &mut self.app.s;
        let new: Vec<PathBuf> = s.base.config.favorites.iter().filter(|p| !s.icons.contains_key(*p)).cloned().collect();
        if !new.is_empty() {
            s.icons.extend(new.iter().map(|p| (p.clone(), None)));
            let post = self.mail.post(self.input);
            os::load_icons(new, move |v| post(News::Icons(v)));
        }
        let Some(files) = self.app.unknown().map(<[PathBuf]>::to_vec) else { return };
        if let Some(t) = if self.services.warm() { self.services.targets(&files) } else { Some(Vec::new()) } {
            self.app.known_targets(&files, t);
        }
    }

    fn take_input(&mut self) {
        while let Some(i) = INPUT.with(|q| q.borrow_mut().pop_front()) {
            let a = &mut self.app;
            match i {
                Input::Move(..) | Input::Leave if a.yielding() => {}
                Input::Move(x, y) => {
                    let p = self.point(x, y);
                    if self.passing_by() {
                        self.app.give_way(p.0, p.1);
                    } else {
                        self.app.pointer(Some(p));
                    }
                }
                Input::Leave => a.pointer(None),
                Input::Down(x, y, double) => {
                    let (x, y) = self.point(x, y);
                    self.app.pointer(Some((x, y)));
                    self.app.press(x, y, double);
                }
                Input::Up(x, y) => {
                    let (x, y) = self.point(x, y);
                    self.app.release(x, y);
                }
                Input::Cancel => a.cancel(),
                Input::Right | Input::TrayMenu => a.out.push(Out::Menu),
                Input::Wheel(x, y, n) => {
                    let (x, y) = self.point(x, y);
                    self.app.wheel(x, y, n);
                }
                Input::Key(k, ctrl, shift) => a.key(k, ctrl, shift),
                Input::Text(s) => a.insert(&s),
                Input::Blur => a.blur(),
                Input::Tray => {
                    if self.mode == Mode::Island {
                        self.app.tray();
                    }
                }
                Input::HotKey(k) => {
                    // En pantalla completa la isla está escondida: el atajo no debe abrir algo que no se ve, ni el micrófono
                    // sin su punto rojo.
                    if self.mode == Mode::Island || !matches!(k, Shortcut::Open | Shortcut::Tuck | Shortcut::Voice | Shortcut::Command) {
                        self.app.shortcut(k);
                    }
                }
                Input::Chord(c) => a.learn(c, os::altgr_char(c)),
                Input::Show => {
                    if self.mode == Mode::Island {
                        self.app.show();
                    }
                }
                Input::DragEnter(f) => a.drag_enter(f),
                Input::DragMove(x, y) => {
                    let (x, y) = self.screen_point(x, y);
                    self.app.drag_move(x, y);
                }
                Input::DragLeave => a.drag_leave(),
                Input::Drop(x, y, f) => {
                    let (x, y) = self.screen_point(x, y);
                    self.app.drop_files(x, y, f);
                }
                Input::Display => {
                    self.app.cancel();
                    self.let_go(true);
                    self.place(false);
                    self.check_front();
                }
                Input::Front(h) => {
                    self.note_front(h);
                    // Si Windows no llegó a darle el teclado a la isla, tampoco avisa de que lo perdió.
                    if self.app.shell.open && unsafe { GetForegroundWindow() } != self.input {
                        self.app.blur();
                    }
                    self.check_front();
                }
                Input::Asleep(b) => {
                    (self.asleep, self.app.dirty) = (b, true);
                    self.app.listen(false, false);
                    self.app.freshen_sky();
                }
                Input::Saver(b) => (a.s.saver, a.dirty) = (b, true),
                Input::Locked(b) => {
                    (self.locked, self.app.dirty) = (b, true);
                    self.app.listen(false, false);
                    if b {
                        self.app.locked();
                    }
                }
                Input::Settings => a.ui.instant = os::reduce_motion(),
                Input::ExplorerRestarted => self.tray.add(),
                Input::Quit => self.quit = true,
            }
        }
        for e in self.mail.take() {
            self.app.news(e);
        }
        if self.app.s.extra.voice.key && !self.talk_key_held() {
            self.app.listen(false, true);
        }
    }

    /// ¿Sigue pulsado el atajo de hablar? Windows avisa cuando se pulsa, no cuando se suelta.
    fn talk_key_held(&self) -> bool {
        self.app.s.config.shortcuts.get(Shortcut::Voice).is_some_and(|c| unsafe { GetAsyncKeyState(c.key as i32) } < 0)
    }

    fn obey(&mut self) {
        for o in std::mem::take(&mut self.app.out) {
            match o {
                Out::Act(a) => {
                    let done = self.media.as_ref().is_some_and(|m| m.handle(&a)) || self.system.as_ref().is_some_and(|s| s.handle(&a));
                    debug_assert!(done, "acción sin dueño: {a:?}");
                }
                Out::Focus(on) => self.focus(on),
                Out::Snip => os::launch("ms-screenclip:"),
                Out::OpenFolder => os::open_folder(&islet_core::config::data_dir()),
                Out::Autostart(on) => {
                    // Se muestra lo que de verdad quedó en el registro.
                    let _ = os::set_autostart(on);
                    self.app.ui.autostart = os::autostart();
                    self.app.dirty = true;
                }
                Out::Copy(s) => {
                    let _ = os::set_clipboard_text(self.input, &s);
                }
                Out::Cut(s) => {
                    if os::set_clipboard_text(self.input, &s).is_ok() {
                        self.app.cut_done(&s);
                    }
                }
                Out::Paste => {
                    if let Some(s) = os::clipboard_text(self.input) {
                        self.app.insert(&s);
                    }
                }
                Out::Trim => self.gfx.trim(),
                Out::Beep => unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                },
                Out::StatsActive(on) => islet_system::set_stats_active(on),
                Out::Warm => {
                    self.services.warm();
                }
                Out::Convert(files, target) => {
                    let id = self.services.enqueue(files.clone(), target);
                    self.app.job_started(id, files, target);
                }
                Out::CancelJob(id) => self.services.cancel(id),
                Out::OpenFile(p) => islet_system::open_file(p),
                Out::RevealFile(p) => islet_system::reveal_file(p),
                Out::SearchCity(name) => {
                    self.app.s.sky.waiting = self.services.search_city(&name);
                    self.app.dirty = true;
                }
                Out::RefreshWeather => self.services.refresh_weather(),
                Out::Web(what) => {
                    if !self.services.browse(self.island(), what) {
                        self.app.say(Notice::NoBrowser);
                    }
                }
                Out::AskAccess => {
                    if let Some(n) = self.services.notes() {
                        let _ = n.request_access();
                    }
                }
                Out::AccessSettings => Services::open_notification_settings(),
                Out::OpenNote(id) => self.services.notes().into_iter().for_each(|n| n.launch(id)),
                Out::RemoveNote(id) => self.services.notes().into_iter().for_each(|n| n.dismiss(id)),
                Out::ClearNotes => self.services.notes().into_iter().for_each(|n| n.clear()),
                Out::Fps(true) => {
                    if let Err(code) = self.services.start_fps(self.input.0 as isize) {
                        self.app.fps_failed(code);
                    }
                }
                Out::Fps(false) => self.services.stop_fps(),
                Out::Config => {
                    self.services.sync(&self.app.s.config);
                    self.save_at = Some(Instant::now() + Duration::from_millis(200));
                    self.place(true);
                    self.sync_keys();
                    self.sync_capture();
                    self.check_front();
                }
                Out::Learning => self.sync_keys(),
                Out::Grab => self.grab(),
                Out::LetGo { calm } => self.let_go(calm),
                Out::Themes => self.save_at = Some(Instant::now() + Duration::from_millis(400)),
                Out::PasteTheme => {
                    let line = os::clipboard_text(self.input);
                    self.app.pasted_theme(line.as_deref());
                }
                Out::Desk(o) => self.order_widgets(o),
                Out::HideFront => {
                    if let Some(p) = self.outside.map(os::process).and_then(os::program) {
                        self.app.hide_from(p.to_string_lossy().into_owned());
                    }
                }
                Out::OpenLink(url) => os::launch(&url),
                Out::Extra(o) => {
                    let own = [self.visual, self.input].map(|h| h.0 as isize);
                    if let Some(n) = self.services.extra.obey(o, self.island(), own) {
                        self.app.news(News::Extra(n));
                    }
                }
                Out::Hub(o) => {
                    let alarm = matches!(o, HubOut::Ring(_));
                    self.hub_obey(o);
                    if alarm {
                        // Empieza o deja de sonar: que se vea ya, aunque estuviera escondida.
                        self.check_front();
                    }
                }
                Out::Quit => self.quit = true,
                o @ (Out::Menu | Out::Drag(_) | Out::Choose(_)) => LATER.with(|l| l.borrow_mut().push(o)),
            }
        }
    }
    fn save(&mut self) {
        match self.app.s.base.config.save().and_then(|_| self.app.s.looks.save()) {
            Ok(()) => {
                (self.save_at, self.save_failed) = (None, false);
                if let Some(m) = self.app.s.looks.warn_lost() {
                    self.app.sorry(format!("{m}."));
                }
            }
            Err(_) => {
                if !std::mem::replace(&mut self.save_failed, true) {
                    self.app.say(Notice::Unsaved);
                }
                self.save_at = Some(Instant::now() + Duration::from_secs(5));
            }
        }
    }
    fn save_pending(&mut self) {
        if self.save_at.is_some() {
            self.save();
        }
    }
    fn note_front(&mut self, h: HWND) {
        if os::is_app(h, self.input) {
            self.outside = Some(h);
        }
    }
    /// Toma el teclado, o lo devuelve a quien lo tenía.
    fn focus(&mut self, on: bool) {
        let front = unsafe { GetForegroundWindow() };
        if on && front != self.input {
            self.note_front(front);
            unsafe {
                let _ = SetForegroundWindow(self.input);
                let _ = SetFocus(Some(self.input));
            }
        } else if !on && front == self.input {
            os::give_focus(self.outside);
        }
    }
    fn watch_pointer(&mut self) {
        if self.mode == Mode::Island && self.app.yielding() {
            let at = os::cursor().map(|(x, y)| self.screen_point(x, y));
            return self.app.passing(at);
        }
        if self.mode != Mode::Island || !self.app.watches_pointer() || self.app.ui.pressed.is_some() || self.carry.is_some() {
            return;
        }
        if let Some((x, y)) = os::cursor() {
            let over = unsafe { WindowFromPoint(POINT { x, y }) } == self.input;
            let at = self.screen_point(x, y);
            self.app.pointer(over.then_some(at));
        }
    }

    fn draw(&mut self, now: &Now) {
        let px = |n: f32| (n * self.scale).round() as u32;
        let size = self.canvas();
        if self.target.is_none() {
            self.target = self.gfx.window_target(self.visual, px(size.0), px(size.1)).ok();
        }
        let (app, only_fps) = (&mut self.app, self.mode == Mode::Hud);
        let side = match app.s.config.fps_corner {
            Corner::Left => -1.0,
            Corner::Center => 0.0,
            Corner::Right => 1.0,
        };
        let ok = self.target.as_mut().is_some_and(|t| t.draw(self.scale, |c| if only_fps { hud::draw(c, &app.s, &app.palette(), side) } else { app.draw(c, now) }).is_ok());
        if !ok {
            // Tarjeta de video ocupada o reiniciándose: se intenta otra vez en un momento.
            // Mientras no se vea nada, tampoco debe estorbar.
            self.target = None;
            no_region(self.input);
            self.region.clear();
            self.retry_at = Some(Instant::now() + Duration::from_millis(700));
            self.app.dirty = false;
            return;
        }
        if only_fps {
            self.app.dirty = false;
            self.visual_at = Instant::now() + Duration::from_secs(60);
            return;
        }
        self.cut();
        let shell = &mut self.app.shell;
        if let Some(mut l) = shell.look.take() {
            l.follow(shell.silhouettes(), self.scale, shell.fade.value.clamp(0.0, 1.0));
            shell.look = Some(l);
        }
        self.app.drawn();
        self.visual_at = Instant::now() + Duration::from_secs_f32(self.app.next_visual(now));
        let over = self.app.ui.hover.and_then(|h| self.app.ui.hits.iter().find(|k| k.id == h));
        CURSOR.set(match over.map(|h| &h.kind) {
            Some(Kind::Field(..)) => IDC_IBEAM,
            Some(Kind::Edge(..)) => IDC_SIZEWE,
            Some(Kind::Area(..)) => IDC_CROSS,
            _ => IDC_ARROW,
        });
    }
    /// Recorta la ventana de entrada a lo que se acaba de dibujar.
    fn cut(&mut self) {
        if self.app.yielding() {
            if self.region != YIELDED {
                no_region(self.input);
                self.region = YIELDED.into();
            }
            return;
        }
        let (mut points, mut counts) = (Vec::new(), Vec::new());
        for i in self.app.shell.silhouettes() {
            let p = i.polygon();
            counts.push(p.len() as i32);
            points.extend(p.iter().map(|q| ((q.0 * self.scale).round() as i32, (q.1 * self.scale).round() as i32)));
        }
        if points == self.region || points.is_empty() {
            return;
        }
        let pts: Vec<POINT> = points.iter().map(|p| POINT { x: p.0, y: p.1 }).collect();
        unsafe {
            let r = CreatePolyPolygonRgn(pts.as_ptr(), &counts, WINDING);
            // Si se acepta, la región pasa a ser de Windows.
            if r.is_invalid() {
                return;
            }
            if SetWindowRgn(self.input, Some(r), false) == 0 {
                let _ = DeleteObject(r.into());
                return;
            }
        }
        self.region = points;
    }

    /// Una vuelta: entrada, tiempo, dibujo. Devuelve cuánto se puede dormir.
    pub fn tick(&mut self) -> Duration {
        self.app.wake(self.start.elapsed().as_secs_f64());
        self.take_input();
        self.watch_pointer();
        let now = Now::read(self.start);
        // Tras dormir, la animación arranca de cero en vez de saltar.
        let dt = if self.moving() { now.inst.duration_since(self.last).as_secs_f32().min(0.034) } else { 1.0 / 120.0 };
        let real = now.inst.duration_since(self.last).as_secs_f32();
        self.last = now.inst;
        self.app.update(&now, dt);
        // Dejó de ceder el paso: recibe clics desde ya, sin esperar a que se dibuje.
        if self.region == YIELDED && !self.app.yielding() {
            self.cut();
        }
        let look = islet_look::Status { open: self.app.shell.open, busy: self.app.moving() || self.app.ui.hover.is_some(), visible: self.on_screen(), still: self.app.ui.instant, saving: self.app.s.saving() };
        if self.app.shell.look.as_mut().is_some_and(|l| l.step(real, look)) {
            self.app.dirty = true;
        }
        if let Some(mut p) = self.probe.take() {
            p.step(self, &now);
            self.probe = Some(p);
        }
        self.obey();
        self.drift(dt);
        if self.follows() && now.inst >= self.follow_at {
            self.follow_at = now.inst + FOLLOW;
            self.follow_mouse();
        }
        self.attend();
        if self.save_at.is_some_and(|t| now.inst >= t) && !self.app.moving() {
            self.save();
        }
        if self.stop_at.is_some_and(|t| now.inst >= t) {
            self.quit = true;
        }
        if self.retry_at.is_some_and(|t| now.inst >= t) {
            (self.retry_at, self.app.dirty) = (None, true);
        }
        let visible = self.visible();
        if visible && self.retry_at.is_none() {
            let lost = self.target.as_ref().is_some_and(WindowTarget::needs_redraw);
            if self.app.dirty || lost || now.inst >= self.visual_at {
                let began = Instant::now();
                self.draw(&now);
                if let Some(p) = &mut self.probe {
                    p.frame(began.elapsed());
                }
            }
        }
        if self.quit {
            return Duration::ZERO;
        }
        let after = Instant::now();
        let mut wait = Duration::from_secs(2);
        if visible {
            if (self.moving() && self.mode == Mode::Island) || self.app.dirty {
                // El ritmo lo pone Present; el milisegundo evita girar en vacío si no llegara a esperar.
                return Duration::from_millis(if self.retry_at.is_some() { 50 } else { 1 });
            }
            wait = wait.min(self.visual_at.saturating_duration_since(after));
            if let Some(d) = self.app.shell.look.as_ref().and_then(islet_look::Look::next) {
                wait = wait.min(d);
            }
        } else if self.app.moving() {
            wait = Duration::from_millis(60);
        }
        if self.app.unknown().is_some() {
            wait = wait.min(Duration::from_millis(60));
        }
        let logic = self.app.next_logic();
        if logic.is_finite() {
            wait = wait.min(Duration::from_secs_f32(logic));
        }
        if let Some(s) = self.probe.as_ref().and_then(Probe::next) {
            wait = wait.min(Duration::from_secs_f32((s - self.start.elapsed().as_secs_f32()).max(0.001)));
        }
        // Lo que espera a que termine una animación no apura: si ya venció, pondría la espera en cero y giraría en vacío.
        let save_at = self.save_at.filter(|_| !self.app.moving());
        for t in [self.stop_at, self.retry_at, save_at, self.follows().then_some(self.follow_at)].into_iter().flatten() {
            wait = wait.min(t.saturating_duration_since(after));
        }
        wait
    }
}
/// Lo que vale `Main::region` mientras cede el paso y no recibe nada: un punto imposible.
const YIELDED: [(i32, i32); 1] = [(-1, -1)];
/// Deja la ventana sin un solo punto que reciba clics.
fn no_region(h: HWND) {
    unsafe {
        let r = CreateRectRgn(0, 0, 0, 0);
        if !r.is_invalid() && SetWindowRgn(h, Some(r), false) == 0 {
            let _ = DeleteObject(r.into());
        }
    }
}
impl Main {
    /// Pone o quita el tema propio. El anterior se suelta antes: en una ventana cabe un solo vidrio.
    pub fn wear(&mut self, t: Option<&islet_look::Theme>) {
        self.app.shell.look = None;
        let h = self.input.0 as isize;
        self.app.shell.look = t.map(|t| islet_look::Look::new(t, self.visual, move || unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_EVENTS, WPARAM(0), LPARAM(0));
        }));
        self.app.dirty = true;
    }
    /// Quita la isla de la pantalla y suelta todo. Devuelve los hilos que siguen cerrando servicios.
    fn close(mut self) -> Vec<JoinHandle<()>> {
        unsafe {
            for h in [self.input, self.visual] {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        self.hub_finish();
        let empty = Services::new(Arc::new(|_| {}));
        let threads = std::mem::replace(&mut self.services, empty).close();
        drop(self);
        threads
    }
}
/// Espera a que terminen ffmpeg, Office, WebView2 y el medidor de FPS para no dejarlos huérfanos. Mientras, este hilo
/// sigue atendiendo mensajes: alguno puede venir de ellos.
fn wait_for(threads: Vec<JoinHandle<()>>) {
    let end = Instant::now() + Duration::from_secs(15);
    while threads.iter().any(|t| !t.is_finished()) && Instant::now() < end {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            MsgWaitForMultipleObjectsEx(None, 15, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}
impl Drop for Main {
    fn drop(&mut self) {
        // Los servicios primero: sus hilos escriben a la ventana.
        self.save_pending();
        (self.media, self.system) = (None, None);
        self.target = None;
        self.app.shell.look = None;
        unsafe {
            let _ = RevokeDragDrop(self.input);
            for (i, _) in Shortcut::ALL.iter().enumerate() {
                os::unregister_key(self.input, i as i32);
            }
            let _ = WTSUnRegisterSessionNotification(self.input);
            let _ = DestroyWindow(self.input);
            let _ = DestroyWindow(self.visual);
        }
    }
}

fn later(input: HWND) {
    for o in LATER.with(|l| std::mem::take(&mut *l.borrow_mut())) {
        unsafe { SetTimer(Some(input), MODAL, 15, None) };
        match o {
            Out::Menu => {
                let mut marks = Marks { autostart: os::autostart(), ..Default::default() };
                let front = unsafe { GetForegroundWindow() };
                with_main(|m| {
                    m.note_front(front);
                    let c = &m.app.s.config;
                    (marks.tucked, marks.locked, marks.moved) = (c.tucked, c.locked, c.spot(&m.app.s.screen).is_some());
                });
                let pick = os::menu(input, marks);
                match pick {
                    Some(Pick::Open) => post(Input::Show),
                    Some(Pick::Tuck) => with_main(|m| m.app.tuck(!marks.tucked)),
                    Some(Pick::Center) => with_main(|m| m.app.center()),
                    Some(Pick::Lock) => with_main(|m| {
                        m.app.s.config.locked = !marks.locked;
                        m.app.out.push(Out::Config);
                    }),
                    Some(Pick::Autostart) => with_main(|m| m.app.out.push(Out::Autostart(!marks.autostart))),
                    Some(Pick::Folder) => with_main(|m| m.app.out.push(Out::OpenFolder)),
                    Some(Pick::Quit) => post(Input::Quit),
                    None => {}
                }
                // El menú se quedó con el teclado. Abrir lo necesita, y la carpeta lo recibe al aparecer.
                if front != input && !matches!(pick, Some(Pick::Open | Pick::Folder)) {
                    with_main(|m| m.focus(false));
                }
            }
            Out::Drag(p) => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let _ = drop::drag_out(input, &p);
            }
            Out::Choose(what) => {
                // El diálogo cuelga de esta ventana: si no es la activa, podría abrirse detrás de otras.
                with_main(|m| m.focus(true));
                let files = os::pick_files(input, what);
                with_main(|m| {
                    m.focus(false);
                    m.app.chosen(what, files);
                });
            }
            _ => {}
        }
        unsafe {
            let _ = KillTimer(Some(input), MODAL);
        }
    }
}
/// Qué se enseña. Un punto rojo no se esconde: si la isla se quita de en medio, la grabación queda en la cápsula del contador.
fn mode(hidden: bool, game: bool, recording: bool) -> Mode {
    match hidden {
        false => Mode::Island,
        true if game || recording => Mode::Hud,
        true => Mode::Hidden,
    }
}
fn with_main(f: impl FnOnce(&mut Main)) {
    MAIN.with(|m| {
        if let Some(m) = m.try_borrow_mut().ok().as_mut().and_then(|m| m.as_mut()) {
            f(m)
        }
    });
}

/// Distinto por carpeta de datos: una prueba con `ISLET_DATA` no choca con la isla del usuario.
fn suffix() -> String {
    match std::env::var("ISLET_DATA") {
        Ok(d) => format!("-{:x}", crate::ui::id(&d, 0)),
        Err(_) => String::new(),
    }
}

pub struct Options {
    pub exit_after: Option<f32>,
    pub probe: Option<PathBuf>,
}

/// Abre la isla y no vuelve hasta que se cierra.
pub fn run(o: Options) -> Result<()> {
    unsafe {
        // El manifiesto ya lo dice; esto cubre un ejecutable al que se lo quitaran.
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let title = HSTRING::from(format!("Islet{}", suffix()));
        let show = RegisterWindowMessageW(w!("Islet.Mostrar"));
        let one = CreateMutexW(None, false, &HSTRING::from(format!("Local\\Islet.Unica{}", suffix())))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(w!("IsletEntrada"), &title) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(h), show, WPARAM(0), LPARAM(0));
            }
            let _ = CloseHandle(one);
            return Ok(());
        }
        NAMES.set((show, RegisterWindowMessageW(w!("TaskbarCreated"))));
        OleInitialize(None)?;
        let r = open(o, &title);
        // Suelta ventanas, servicios e icono antes de cerrar COM.
        let left = MAIN.with(|m| m.borrow_mut().take()).map(Main::close).unwrap_or_default();
        // Desde aquí se puede volver a abrir: a la vista ya no queda nada.
        let _ = CloseHandle(one);
        wait_for(left);
        OleUninitialize();
        r
    }
}

/// Termina el proceso con todo ya guardado, soltado y esperado. No se vuelve de `main`: si se convirtió un PDF a
/// imagen, el motor de PDF de Windows falla al descargarse (código 0x87A) y parecería que Islet se cayó.
pub fn end() -> ! {
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}

unsafe fn open(o: Options, title: &HSTRING) -> Result<()> {
    let inst: HINSTANCE = GetModuleHandleW(None)?.into();
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(visual_proc), hInstance: inst, lpszClassName: w!("IsletVisual"), ..Default::default() });
    let icon = LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default();
    RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(input_proc), hInstance: inst, hIcon: icon, lpszClassName: w!("IsletEntrada"), ..Default::default() });
    let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let visual = CreateWindowExW(base | WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("IsletVisual"), w!("Islet"), WS_POPUP, 0, 0, 10, 10, None, None, Some(inst), None)?;
    // Con la visual de dueña, la de entrada queda siempre justo encima.
    let input = CreateWindowExW(base, w!("IsletEntrada"), title, WS_POPUP, 0, 0, 10, 10, Some(visual), None, Some(inst), None)?;
    no_region(input);

    let mut config = Config::load();
    // El atajo de fábrica de la barra no puede costarle una letra a quien la escribe con AltGr. El elegido a mano ya lo miró.
    if config.shortcuts.get(Shortcut::Command).is_some_and(|c| Shortcut::Command.default_chord() == Some(c) && os::altgr_char(c).is_some()) {
        config.shortcuts.set(Shortcut::Command, None);
    }
    let mail = Arc::new(Mail::default());
    let mut app = App::new(config.clone(), os::reduce_motion());
    app.ui.autostart = os::autostart();
    app.s.looks = crate::style::Looks::load();
    app.s.desk.placed = islet_widgets::Widgets::saved();
    let start = Instant::now();
    let screens = os::screens();
    let tray = os::Tray::new(input, screens.iter().find(|s| s.primary).map_or(96, |s| s.dpi), "Islet");
    let mut main = Main {
        app,
        gfx: Gfx::new()?,
        target: None,
        visual,
        input,
        media: None,
        system: None,
        services: Services::new(mail.post(input)),
        mail: mail.clone(),
        start,
        last: start,
        screens,
        layout: None,
        origin: (0, 0),
        base: (0, 0),
        slide: [Spring::new(0.0, 0.34, 0.9); 2],
        carry: None,
        visit: None,
        follow_at: start,
        scale: 1.0,
        mode: Mode::Hidden,
        hidden: false,
        covered: false,
        blocked: false,
        ahead: (0, None),
        keys: None,
        unseen: false,
        gpu: false,
        asleep: false,
        locked: false,
        outside: None,
        cover: None,
        pretend: false,
        save_at: None,
        save_failed: false,
        dressed: Default::default(),
        region: Vec::new(),
        visual_at: start,
        retry_at: None,
        stop_at: o.exit_after.map(|s| start + Duration::from_secs_f32(s)),
        tray,
        quit: false,
        probe: o.probe.map(Probe::new),
    };
    main.mark("dispositivo de dibujo");
    main.sync_capture();
    main.place(false);
    main.dress();
    // El primer cuadro sale antes de mostrar nada: ni un parpadeo, ni un instante sin silueta que robe clics.
    main.app.update(&Now::read(start), 0.0);
    main.draw(&Now::read(start));
    main.mark("primer cuadro");
    main.media = Some(Media::start(mail.sink(input)));
    main.system = Some(System::start(mail.sink(input), &config));
    main.services.sync(&config);
    main.check_front();
    main.mark("servicios");
    if !config.welcomed && !main.hidden {
        main.app.open(View::Welcome, false);
    }

    let _ = drop::register(input);
    // Si otro programa ya usa un atajo, la isla sigue sin él y Ajustes lo dice.
    main.sync_keys();
    let _ = WTSRegisterSessionNotification(input, NOTIFY_FOR_THIS_SESSION);
    let power = RegisterPowerSettingNotification(HANDLE(input.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
    let saver = RegisterPowerSettingNotification(HANDLE(input.0), &GUID_POWER_SAVING_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE);
    let sleep = RegisterSuspendResumeNotification(HANDLE(input.0), DEVICE_NOTIFY_WINDOW_HANDLE);
    let front = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(front_changed), 0, 0, WINEVENT_OUTOFCONTEXT);

    MAIN.with(|m| *m.borrow_mut() = Some(main));
    let mut fullscreen_at = Instant::now();
    loop {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                post(Input::Quit);
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let (wait, quit) = MAIN.with(|m| {
            m.borrow_mut().as_mut().map_or((Duration::ZERO, true), |m| {
                // Pasar a pantalla completa sin cambiar de ventana (F11) no avisa: se mira cada par de segundos.
                if fullscreen_at.elapsed() > Duration::from_secs(2) {
                    fullscreen_at = Instant::now();
                    m.check_front();
                }
                (m.tick(), m.quit)
            })
        });
        if quit {
            break;
        }
        later(input);
        // Se redondea hacia arriba: despertar un pelo antes obligaría a dar otra vuelta.
        let ms = wait.as_micros().div_ceil(1000).min(60_000) as u32;
        MsgWaitForMultipleObjectsEx(None, if wait.as_millis() <= 1 { 0 } else { ms }, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    for p in [power, saver].into_iter().flatten() {
        let _ = UnregisterPowerSettingNotification(p);
    }
    if let Ok(p) = sleep {
        let _ = UnregisterSuspendResumeNotification(p);
    }
    let _ = UnhookWinEvent(front);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grabando_nunca_queda_oculta() {
        let all = [(false, false), (true, false), (false, true), (true, true)];
        assert!(all.iter().all(|(g, r)| mode(false, *g, *r) == Mode::Island));
        assert_eq!(all.map(|(g, r)| mode(true, g, r)), [Mode::Hidden, Mode::Hud, Mode::Hud, Mode::Hud]);
        // Con un programa de la lista delante: la alarma trae la isla, y al callarla vuelve la cápsula con el punto.
        assert_eq!([true, false].map(|alarm| mode(front::hides(true, false, alarm), false, true)), [Mode::Island, Mode::Hud]);
    }
    #[test]
    fn letras_y_emojis() {
        assert_eq!(typed('ñ' as u16), Some("ñ".into()));
        assert_eq!(typed(0xD83D), None);
        assert_eq!(typed(0xDE00), Some("😀".into()));
        assert_eq!(typed(0xDE00), None);
        assert_eq!((typed(8), typed(13), typed(27)), (None, None, None));
    }
    #[test]
    fn coordenadas_negativas() {
        assert_eq!(xy(LPARAM((-3i16 as u16 as isize) | ((-7i16 as u16 as isize) << 16))), (-3, -7));
    }
    #[test]
    fn impulso_al_soltar() {
        let mut k = Carry { hold: (0.0, 0.0), trail: VecDeque::new(), from: (0.0, 0.0), pull: Spring::new(0.0, 0.1, 1.0), home: (0.0, 0.0) };
        assert_eq!(k.speed(), (0.0, 0.0));
        for i in 0..30 {
            k.note(i as f64 * 0.008, (i as f32 * 8.0, 0.0));
        }
        assert!((k.speed().0 - 1000.0).abs() < 1.0 && k.trail.len() < 14);
        // Quien se detiene antes de soltar no la lanza.
        k.note(1.0, (232.0, 0.0));
        k.note(1.01, (232.0, 0.0));
        assert_eq!(k.speed().0, 0.0);
    }
    #[test]
    fn atajos_solo_con_ctrl() {
        assert_eq!((key(b'V' as u16, true), key(b'V' as u16, false)), (Some(Key::Paste), None));
    }
}
