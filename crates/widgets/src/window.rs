//! El hilo de los widgets: una ventana por tarjeta, el panel de edición y cuándo se dibuja cada cosa.
use crate::{
    clip, desk,
    glass::{self, Shot},
    grid::{nearest, resolve, Home, Px, Screen},
    input::{self, Event, IBEAM, ORDERING, WM_WAKE},
    loopback::{Bands, Capture, Meter},
    model::{Action, Data, Kind, Size},
    panel::{self, Samples},
    picture::{self, Com, Dice},
    spectrum::BANDS,
    store::{self, Opts, Store, Widget},
    theme::Palette,
    time::{parse_date, Now},
    ui::{Cmd, Cx, Edit, Field, Hit, How, Live, Opt, RADIUS},
    views, Probe, Seen,
};
use islet_core::{Pixels, Spring};
use islet_gfx::{Canvas, Gfx, WindowTarget};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicIsize, Ordering}, mpsc::Sender, Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use windows::core::{w, Result, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows::Win32::System::{Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL}, LibraryLoader::GetModuleHandleW, Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY}, RemoteDesktop::*, SystemServices::GUID_CONSOLE_DISPLAY_STATE};
use windows::Win32::UI::{Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK}, HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2}, Input::KeyboardAndMouse::*, Shell::{Common::COMDLG_FILTERSPEC, *}, WindowsAndMessaging::*};

pub type Callback = Arc<dyn Fn(Action) + Send + Sync>;

pub enum Msg {
    Data(Box<Data>),
    Theme(Box<Palette>),
    Offer(Vec<Kind>),
    Add(Kind),
    Clear,
    Edit(bool),
    Shown(bool),
    Glass(Vec<Shot>),
    Photo { id: u64, turn: u32, list: Vec<PathBuf>, at: usize, image: Option<Pixels> },
    Picked(u64, PathBuf),
    Probe(Sender<Probe>),
    /// Solo pruebas: como si nada las tapara.
    Pretend(bool),
    Quit,
}
/// Lo que otros hilos dejan para este.
#[derive(Default)]
pub struct Mail {
    queue: Mutex<Vec<Msg>>,
    hwnd: AtomicIsize,
    called: AtomicBool,
}
impl Mail {
    pub fn send(&self, m: Msg) {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).push(m);
        self.wake();
    }
    fn wake(&self) {
        let h = self.hwnd.load(Ordering::Acquire);
        // Un aviso pendiente vale por todos.
        if h != 0 && !self.called.swap(true, Ordering::AcqRel) {
            // SAFETY: si la ventana ya no existe, falla y no pasa nada.
            let _ = unsafe { PostMessageW(Some(HWND(h as _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
    fn take(&self) -> Vec<Msg> {
        self.called.store(false, Ordering::Release);
        std::mem::take(&mut self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Presentación de fotos de un widget.
#[derive(Default)]
struct Album {
    list: Vec<PathBuf>,
    at: usize,
    next: Option<Instant>,
    busy: bool,
    /// Cambia al elegir otra carpeta o tamaño: descarta lo que venía en camino.
    turn: u32,
}
struct Card {
    w: Widget,
    h: HWND,
    target: Option<WindowTarget>,
    live: Live,
    album: Album,
    glass: Option<Arc<Pixels>>,
    /// Dónde está la ventana y dónde le toca.
    at: Px,
    slot: Px,
    scale: f32,
    fly: Option<(Spring, Spring)>,
    hits: Vec<Hit>,
    dirty: bool,
    wake: Option<Instant>,
    /// Alguien puede verlo ahora.
    seen: bool,
    shown: bool,
}
struct Panel {
    h: HWND,
    target: Option<WindowTarget>,
    live: Live,
    samples: Samples,
    at: Px,
    scale: f32,
    hits: Vec<Hit>,
    dirty: bool,
    wake: Option<Instant>,
    full: bool,
}
struct Ghost {
    h: HWND,
    target: Option<WindowTarget>,
    at: Px,
}
enum Hold {
    /// Botón pulsado.
    Press(Cmd),
    Slide(String, islet_gfx::Rect),
    Text,
    /// Ventana agarrada, desde este punto de su esquina.
    Drag(i32, i32),
}
struct Hooks {
    events: Vec<HWINEVENTHOOK>,
    power: Option<HPOWERNOTIFY>,
    wallpaper: Option<HANDLE>,
}

const CLASS: PCWSTR = w!("IsletWidget");
const EX: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
const MOVE: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);
/// Si el fondo tarda, las tarjetas salen lisas y se cambian después.
const GLASS_WAIT: Duration = Duration::from_millis(1500);
/// Con algo por dibujar y tapado, cada cuánto se comprueba si se destapó sin aviso (una ventana que se cerró sola).
const LOOK: Duration = Duration::from_secs(5);

struct Main {
    mail: Arc<Mail>,
    call: Callback,
    path: PathBuf,
    /// El archivo de disposición se puede sobrescribir.
    can_save: bool,
    save_at: Option<Instant>,
    data: Data,
    palette: Palette,
    /// Lo que se puede agregar.
    offered: Vec<Kind>,
    water: store::Water,
    gfx: Option<Gfx>,
    /// Ventana oculta: recibe los avisos del sistema y marca la altura del escritorio.
    ctl: HWND,
    hooks: Option<Hooks>,
    screens: Vec<Screen>,
    shots: Vec<Shot>,
    /// Hasta cuándo esperar el fondo antes de enseñar nada.
    glass_by: Option<Instant>,
    glass_at: Option<Instant>,
    screens_at: Option<Instant>,
    cards: Vec<Card>,
    panel: Option<Panel>,
    ghost: Option<Ghost>,
    editing: bool,
    chosen: Option<u64>,
    shown: bool,
    locked: bool,
    asleep: bool,
    raised: bool,
    still: bool,
    pretend: bool,
    mouse: Option<(HWND, (f32, f32))>,
    hold: Option<(HWND, Hold)>,
    /// Ventana donde se escribe y a quién devolver el foco.
    focus: Option<(HWND, HWND)>,
    looked: Instant,
    looks: Vec<Instant>,
    kinds: Vec<Kind>,
    bands: Bands,
    capture: Option<Capture>,
    listen_at: Instant,
    last: Instant,
    drawn: u64,
    quit: bool,
}

fn animations_off() -> bool {
    let mut on = BOOL(1);
    // SAFETY: Windows escribe un BOOL.
    let r = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    r.is_ok() && !on.as_bool()
}
fn create(title: PCWSTR, ex: WINDOW_EX_STYLE) -> Result<HWND> {
    // SAFETY: clase registrada en `run`.
    unsafe { CreateWindowExW(ex, CLASS, title, WS_POPUP, 0, 0, 10, 10, None, None, Some(GetModuleHandleW(None)?.into()), None) }
}
/// Recorta la ventana a la silueta de la tarjeta: en las esquinas, los clics pasan al escritorio.
fn shape(h: HWND, w: i32, t: i32, scale: f32) {
    // Un poco más abierta que el dibujo, para no morder su borde suavizado.
    let d = ((RADIUS * scale - 2.0) * 2.0) as i32;
    // SAFETY: si Windows acepta la región, pasa a ser suya.
    unsafe {
        let r = CreateRoundRectRgn(0, 0, w + 1, t + 1, d, d);
        if !r.is_invalid() && SetWindowRgn(h, Some(r), false) == 0 {
            let _ = DeleteObject(r.into());
        }
    }
}
/// Avisa cuando cambia el fondo de pantalla.
fn watch_wallpaper() -> Option<HANDLE> {
    // SAFETY: solo se pasa una ruta; quien lo recibe lo cierra.
    unsafe { FindFirstChangeNotificationW(&HSTRING::from(glass::themes_dir().as_path()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME) }.ok()
}
fn ordering(f: impl FnOnce()) {
    ORDERING.set(true);
    f();
    ORDERING.set(false);
}
fn wake_at(now: Instant, s: f64) -> Option<Instant> {
    (s < 1e8).then(|| now + Duration::from_secs_f64(s))
}
/// Encima del todo gana lo último dibujado.
fn hit_at(hits: &[Hit], p: (f32, f32)) -> Option<&Hit> {
    hits.iter().rev().find(|h| h.rect.contains(p.0, p.1))
}
/// Lo que hay bajo el puntero; si no cambia, moverlo no obliga a dibujar.
fn under(hits: &[Hit], p: Option<(f32, f32)>) -> Vec<usize> {
    let Some(p) = p else { return Vec::new() };
    std::iter::once(usize::MAX).chain(hits.iter().enumerate().filter(|h| h.1.rect.contains(p.0, p.1)).map(|h| h.0)).collect()
}

/// Cuerpo del hilo.
pub fn run(path: PathBuf, palette: Palette, call: Callback, mail: Arc<Mail>) -> Result<()> {
    // SAFETY: ventanas, avisos y bucle de mensajes propios de este hilo.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _com = Com::new();
        // Si ya estaba registrada, sirve la misma.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(input::proc), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: CLASS, ..Default::default() });
        input::watch_taskbar();
        let ctl = create(w!("Islet · Widgets"), WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)?;
        let (Store { widgets, water }, can_save) = store::load(&path);
        let now = Instant::now();
        let mut m = Main {
            mail: mail.clone(),
            call,
            path,
            can_save,
            save_at: None,
            data: Data::default(),
            palette,
            offered: Kind::ALL.to_vec(),
            water,
            gfx: None,
            ctl,
            hooks: None,
            screens: desk::screens(),
            shots: Vec::new(),
            glass_by: None,
            glass_at: None,
            screens_at: None,
            cards: Vec::new(),
            panel: None,
            ghost: None,
            editing: false,
            chosen: None,
            shown: true,
            locked: false,
            asleep: false,
            raised: false,
            still: animations_off(),
            pretend: false,
            mouse: None,
            hold: None,
            focus: None,
            looked: now,
            looks: Vec::new(),
            kinds: Vec::new(),
            bands: Arc::new(Mutex::new([0.0; BANDS])),
            capture: None,
            listen_at: now,
            last: now,
            drawn: 0,
            quit: false,
        };
        if !can_save {
            m.emit(Action::Failed("No se pudo leer la disposición de los widgets. Los cambios de hoy no se guardarán.".into()));
        }
        for w in widgets {
            m.insert(w);
        }
        m.placed();
        m.refresh();
        mail.hwnd.store(ctl.0 as isize, Ordering::Release);
        mail.wake();
        while !m.quit {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let wait = m.tick();
            if m.quit {
                break;
            }
            // Hacia arriba: despertar un pelo antes obligaría a dar otra vuelta.
            let ms = wait.map_or(INFINITE, |w| w.as_micros().div_ceil(1000).min(3_600_000) as u32);
            let watch = m.hooks.as_ref().and_then(|h| h.wallpaper);
            let r = MsgWaitForMultipleObjectsEx(watch.as_ref().map(std::slice::from_ref), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if let (WAIT_OBJECT_0, Some(h)) = (r, watch) {
                m.glass_at = Some(Instant::now() + Duration::from_millis(700));
                if FindNextChangeNotification(h).is_err() {
                    // Se quedaría avisando sin parar: se suelta y se empieza de nuevo.
                    let _ = FindCloseChangeNotification(h);
                    if let Some(k) = &mut m.hooks {
                        k.wallpaper = watch_wallpaper();
                    }
                }
            }
        }
        mail.hwnd.store(0, Ordering::Release);
        m.close();
    }
    Ok(())
}
const INFINITE: u32 = u32::MAX;

// SAFETY de todo el bloque: ventanas y objetos propios, usados solo en su hilo.
impl Main {
    fn emit(&self, a: Action) {
        (self.call)(a);
    }
    fn placed(&self) {
        self.emit(Action::Placed(Kind::ALL.into_iter().filter(|k| self.cards.iter().any(|c| c.w.kind == *k)).collect()));
    }
    fn save_soon(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(500));
    }
    fn save(&mut self) {
        self.save_at = None;
        if !self.can_save {
            return;
        }
        let s = Store { widgets: self.cards.iter().map(|c| c.w.clone()).collect(), water: self.water.clone() };
        if store::save(&self.path, &s).is_err() {
            self.emit(Action::Failed("No se pudo guardar la disposición de los widgets".into()));
        }
    }
    fn active(&self) -> bool {
        self.shown && !self.locked && !self.asleep
    }
    fn index(&self, h: HWND) -> Option<usize> {
        self.cards.iter().position(|c| c.h == h)
    }
    fn chosen(&self) -> Option<usize> {
        self.chosen.and_then(|id| self.cards.iter().position(|c| c.w.id == id))
    }

    // --- Ventanas ---

    /// Con el primer widget se enciende todo lo que cuesta; sin ninguno, el hilo solo duerme.
    fn hook(&mut self) {
        if self.hooks.is_some() {
            return;
        }
        unsafe {
            let on = |a, b| SetWinEventHook(a, b, None, Some(input::front), 0, 0, WINEVENT_OUTOFCONTEXT);
            let events = vec![on(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), on(EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND), on(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)];
            let _ = WTSRegisterSessionNotification(self.ctl, NOTIFY_FOR_THIS_SESSION);
            let power = RegisterPowerSettingNotification(HANDLE(self.ctl.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE).ok();
            self.hooks = Some(Hooks { events, power, wallpaper: watch_wallpaper() });
        }
        self.glass_by = Some(Instant::now() + GLASS_WAIT);
        self.glass_at = Some(Instant::now());
        ordering(|| desk::sink(self.ctl));
    }
    fn unhook(&mut self) {
        let Some(h) = self.hooks.take() else { return };
        unsafe {
            for e in h.events {
                let _ = UnhookWinEvent(e);
            }
            let _ = WTSUnRegisterSessionNotification(self.ctl);
            if let Some(p) = h.power {
                let _ = UnregisterPowerSettingNotification(p);
            }
            if let Some(w) = h.wallpaper {
                let _ = FindCloseChangeNotification(w);
            }
        }
        (self.locked, self.asleep) = (false, false);
    }
    fn insert(&mut self, w: Widget) -> bool {
        self.hook();
        let Ok(h) = create(w!("Islet · Widget"), EX) else {
            self.emit(Action::Failed("Windows no dejó crear la ventana del widget".into()));
            return false;
        };
        let lifted = self.editing || self.raised;
        ordering(|| if lifted { desk::lift(h) } else { desk::sink(h) });
        self.cards.push(Card {
            w, h, target: None, live: Live::default(), album: Album::default(), glass: None, at: Px::default(), slot: Px::default(), scale: 1.0, fly: None, hits: Vec::new(), dirty: true, wake: None, seen: false, shown: false,
        });
        true
    }
    fn remove(&mut self, id: u64) {
        let Some(i) = self.cards.iter().position(|c| c.w.id == id) else { return };
        let c = self.cards.remove(i);
        self.forget(c.h);
        if self.chosen == Some(id) {
            self.choose(None);
        }
        drop(c.target);
        let _ = unsafe { DestroyWindow(c.h) };
        if self.cards.is_empty() && !self.editing {
            self.unhook();
            self.gfx = None;
        }
        self.placed();
        self.save_soon();
        self.refresh();
    }
    /// Nada debe seguir apuntando a una ventana que se va.
    fn forget(&mut self, h: HWND) {
        self.mouse = self.mouse.filter(|m| m.0 != h);
        self.hold = self.hold.take().filter(|x| x.0 != h);
        if self.focus.is_some_and(|f| f.0 == h) {
            self.blur(true);
        }
    }
    /// Coloca cada tarjeta en su sitio según las pantallas de ahora.
    fn refresh(&mut self) {
        let items: Vec<_> = self.cards.iter().map(|c| (c.w.home.clone(), c.w.size)).collect();
        if self.screens.is_empty() {
            return;
        }
        for (i, s) in resolve(&items, &self.screens).into_iter().enumerate() {
            let screen = &self.screens[s.screen];
            let c = &mut self.cards[i];
            let (slot, scale) = (screen.rect(s.cell, c.w.size), screen.scale);
            if (slot, scale) == (c.slot, c.scale) {
                continue;
            }
            let fresh = c.slot == Px::default();
            let sized = fresh || (slot.w(), slot.h(), scale) != (c.at.w(), c.at.h(), c.scale);
            (c.slot, c.scale, c.dirty) = (slot, scale, true);
            if fresh || !self.editing || self.still {
                c.fly = None;
                c.at = slot;
            } else {
                // En edición se desliza hasta su sitio; el tamaño cambia de una vez.
                c.at = Px::new(c.at.l, c.at.t, c.at.l + slot.w(), c.at.t + slot.h());
                let s = |from: i32, to: i32| { let mut s = Spring::new(from as f32, 0.32, 0.86); s.to(to as f32); s };
                c.fly = Some((s(c.at.l, slot.l), s(c.at.t, slot.t)));
            }
            let _ = unsafe { SetWindowPos(c.h, None, c.at.l, c.at.t, c.at.w(), c.at.h(), MOVE) };
            if sized {
                shape(c.h, slot.w(), slot.h(), scale);
                if let Some(t) = &mut c.target {
                    let _ = t.resize(slot.w() as u32, slot.h() as u32);
                }
                if c.w.kind == Kind::Photos {
                    self.album(i, true);
                }
            }
            self.glaze(i);
        }
        self.looks.push(Instant::now());
    }
    fn glaze(&mut self, i: usize) {
        let c = &mut self.cards[i];
        let (x, y) = c.slot.center();
        c.glass = self.shots.iter().find(|s| s.screen.contains(x, y)).map(|s| Arc::new(s.card(c.slot, &self.palette)));
        c.dirty = true;
    }
    fn order(&self) {
        let up = self.editing || self.raised;
        ordering(|| {
            for c in &self.cards {
                if up { desk::lift(c.h) } else { desk::sink(c.h) }
            }
            if let Some(p) = &self.panel {
                desk::lift(p.h);
            }
        });
    }

    // --- Quién se ve ---

    fn look(&mut self) {
        self.looked = Instant::now();
        let raised = !self.cards.is_empty() && desk::raised(self.ctl);
        if raised != self.raised {
            self.raised = raised;
            self.order();
        }
        let active = self.active();
        let free = self.editing || self.raised || self.pretend;
        let mine: Vec<HWND> = self.cards.iter().map(|c| c.h).collect();
        let above = if active && !free && !mine.is_empty() { desk::above(&mine) } else { Vec::new() };
        for c in &mut self.cards {
            let seen = active && (free || !c.at.covered(&above));
            if seen && !c.seen {
                // Lo que mostraba puede ser de hace horas.
                c.dirty = true;
            }
            c.seen = seen;
        }
        self.tell();
    }
    fn tell(&mut self) {
        let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| self.cards.iter().any(|c| c.seen && c.w.kind == *k)).collect();
        if kinds != self.kinds {
            self.emit(Action::Visible(kinds.clone()));
            if kinds.is_empty() {
                if let Some(g) = &self.gfx {
                    g.trim();
                }
            }
            self.kinds = kinds;
        }
    }
    /// Varias miradas: las animaciones de Windows tardan en dejar cada ventana en su sitio.
    fn look_soon(&mut self) {
        let now = Instant::now();
        self.looks = [30, 180, 450].map(|ms| now + Duration::from_millis(ms)).to_vec();
    }

    // --- Una vuelta ---

    /// Devuelve cuánto se puede dormir; `None`, hasta que pase algo.
    fn tick(&mut self) -> Option<Duration> {
        while let Some((h, e)) = input::next() {
            self.event(h, e);
        }
        for m in self.mail.take() {
            self.receive(m);
        }
        if self.quit {
            return None;
        }
        let now = Instant::now();
        let due = |t: &mut Option<Instant>| t.take_if(|t| *t <= now).is_some();
        if due(&mut self.screens_at) {
            self.still = animations_off();
            let s = desk::screens();
            // Al apagarse un monitor puede no quedar ninguno por un momento.
            if !s.is_empty() && s != self.screens {
                self.screens = s;
                self.refresh();
                self.glass_at = Some(now + Duration::from_millis(400));
            }
        }
        if due(&mut self.glass_at) {
            let mail = self.mail.clone();
            let _ = std::thread::Builder::new().name("islet-widgets-fondo".into()).spawn(move || {
                let _com = Com::new();
                mail.send(Msg::Glass(std::panic::catch_unwind(glass::read).unwrap_or_default()));
            });
        }
        if due(&mut self.glass_by) {
            self.looks.push(now);
        }
        if due(&mut self.save_at) {
            self.save();
        }
        if let Some((h, _)) = self.focus.filter(|_| self.note_due().is_some_and(|t| t <= now)) {
            self.keep_note(h, false);
        }
        for i in 0..self.cards.len() {
            let c = &mut self.cards[i];
            c.dirty |= due(&mut c.wake);
            if c.seen && c.w.kind == Kind::Photos && due(&mut c.album.next) {
                self.album(i, false);
            }
        }
        if let Some(p) = &mut self.panel {
            p.dirty |= due(&mut p.wake);
        }
        self.step(now);
        self.listen(now);

        let before = self.looks.len();
        self.looks.retain(|t| *t > now);
        // Antes de dibujar se comprueba que alguien mire, como mucho una vez por segundo.
        let pending = self.cards.iter().any(|c| c.dirty);
        let hidden = self.cards.iter().any(|c| c.dirty && !c.seen);
        if before != self.looks.len() || self.active() && (pending && self.looked.elapsed() > Duration::from_secs(1) && !hidden || hidden && self.looked.elapsed() >= LOOK) {
            self.look();
        }
        self.draw();
        self.wait(now)
    }
    fn wait(&self, now: Instant) -> Option<Duration> {
        let moving = self.cards.iter().any(|c| c.fly.is_some());
        let mut at: Vec<Instant> = self.looks.clone();
        at.extend([self.save_at, self.glass_at, self.glass_by, self.screens_at, self.note_due()].into_iter().flatten());
        for c in &self.cards {
            if c.seen {
                at.extend([c.wake, c.album.next].into_iter().flatten());
                if c.dirty {
                    // Tarjeta de video ocupada: otra vez en un momento.
                    at.push(now + Duration::from_millis(500));
                }
            } else if c.dirty && self.active() {
                at.push(self.looked + LOOK);
            }
        }
        if let Some(p) = &self.panel {
            at.extend(p.wake);
        }
        if self.wants_sound() && self.capture.is_none() {
            at.push(self.listen_at);
        }
        if moving {
            at.push(now);
        }
        at.into_iter().min().map(|t| t.saturating_duration_since(Instant::now()))
    }
    fn step(&mut self, now: Instant) {
        let dt = now.duration_since(self.last).as_secs_f32().min(0.034);
        self.last = now;
        for c in &mut self.cards {
            let Some((x, y)) = &mut c.fly else { continue };
            x.step(dt);
            y.step(dt);
            c.at = c.at.at(x.value.round() as i32, y.value.round() as i32);
            if x.at_rest() && y.at_rest() {
                c.at = c.slot;
                c.fly = None;
            }
            let _ = unsafe { SetWindowPos(c.h, None, c.at.l, c.at.t, 0, 0, MOVE | SWP_NOSIZE) };
            // Marca el paso del monitor mientras se mueve.
            c.dirty = true;
        }
    }

    // --- Sonido ---

    fn wants_sound(&self) -> bool {
        let playing = self.data.media.as_ref().is_some_and(|m| m.playing);
        playing && !self.still && self.cards.iter().any(|c| c.seen && c.w.kind == Kind::Music && c.w.size != Size::S && c.w.opts.visualizer)
    }
    fn listen(&mut self, now: Instant) {
        if !self.wants_sound() {
            if self.capture.take().is_some() {
                self.show_bands();
            }
            self.listen_at = now;
            return;
        }
        match &self.capture {
            Some(c) if c.done() => {
                // Dos segundos de silencio: se apaga y basta con preguntar de vez en cuando si volvió.
                self.capture = None;
                self.listen_at = now + Duration::from_secs(1);
                self.show_bands();
            }
            Some(_) => self.show_bands(),
            None if self.listen_at <= now => {
                self.listen_at = now + Duration::from_secs(1);
                if Meter::new().and_then(|m| m.heard()) == Some(true) {
                    let mail = self.mail.clone();
                    self.capture = Some(Capture::start(self.bands.clone(), move || mail.wake()));
                }
            }
            None => {}
        }
    }
    fn show_bands(&mut self) {
        let b = *self.bands.lock().unwrap_or_else(PoisonError::into_inner);
        for c in self.cards.iter_mut().filter(|c| c.w.kind == Kind::Music && c.live.bands.0 != b) {
            c.live.bands.0 = b;
            c.dirty |= c.w.size != Size::S && c.w.opts.visualizer;
        }
    }

    // --- Dibujo ---

    fn draw(&mut self) {
        // El primer cuadro espera al fondo para no salir liso y cambiar enseguida.
        let hold = self.glass_by.is_some();
        let any = self.panel.as_ref().is_some_and(|p| p.dirty) || self.cards.iter().any(|c| c.seen && c.dirty) && !hold;
        if !any {
            return;
        }
        if self.gfx.is_none() {
            self.gfx = Gfx::new().ok();
        }
        let Some(g) = &self.gfx else { return };
        let now = Now::read();
        let place = |mouse: Option<(HWND, (f32, f32))>, h: HWND| mouse.filter(|m| m.0 == h).map(|m| m.1);
        let down = |hold: &Option<(HWND, Hold)>, h: HWND| match hold {
            Some((k, Hold::Press(c))) if *k == h => Some(c.clone()),
            _ => None,
        };
        for c in self.cards.iter_mut().filter(|c| c.seen && c.dirty && !hold) {
            if c.target.is_none() {
                c.target = g.window_target(c.h, c.at.w() as u32, c.at.h() as u32).ok();
            }
            let (mouse, pressed) = (place(self.mouse, c.h), down(&self.hold, c.h));
            let (hits, live, w, glass) = (&mut c.hits, &mut c.live, &c.w, &c.glass);
            let (editing, chosen, mut wake) = (self.editing, self.chosen == Some(w.id), f64::MAX);
            let paint = |cv: &Canvas| {
                hits.clear();
                let mut x = Cx { p: &self.palette, d: &self.data, o: &w.opts, size: w.size, water: &self.water, now: &now, live, hits, mouse, down: pressed.as_ref(), still: self.still, wake: f64::MAX };
                views::card(cv, &mut x, w.kind, cv.bounds(), glass.as_ref());
                if editing {
                    panel::over(cv, &mut x, cv.bounds(), chosen);
                }
                wake = x.wake;
            };
            match c.target.as_mut().map(|t| t.draw(c.scale, paint)) {
                Some(Ok(())) => {
                    self.drawn += 1;
                    c.dirty = false;
                    c.wake = wake_at(now.inst, wake);
                    if c.live.photo.changed.is_some_and(|t| t.elapsed().as_secs_f32() > views::PHOTO_FADE) {
                        c.live.photo.before = None;
                    }
                    if !c.shown {
                        c.shown = true;
                        let _ = unsafe { ShowWindow(c.h, SW_SHOWNOACTIVATE) };
                    }
                }
                _ => c.target = None,
            }
        }
        if let Some(p) = self.panel.as_mut().filter(|p| p.dirty) {
            if p.target.is_none() {
                p.target = g.window_target(p.h, p.at.w() as u32, p.at.h() as u32).ok();
            }
            let (mouse, pressed) = (place(self.mouse, p.h), down(&self.hold, p.h));
            let chosen = self.chosen.and_then(|id| self.cards.iter().find(|c| c.w.id == id)).map(|c| &c.w);
            let (none, full, mut wake) = (Opts::default(), p.full, f64::MAX);
            let (hits, live, samples) = (&mut p.hits, &mut p.live, &mut p.samples);
            let paint = |cv: &Canvas| {
                hits.clear();
                let mut x = Cx { p: &self.palette, d: &self.data, o: chosen.map_or(&none, |w| &w.opts), size: Size::S, water: &self.water, now: &now, live, hits, mouse, down: pressed.as_ref(), still: self.still, wake: f64::MAX };
                panel::draw(cv, &mut x, cv.bounds(), chosen, full, &self.offered, samples);
                wake = x.wake;
            };
            match p.target.as_mut().map(|t| t.draw(p.scale, paint)) {
                Some(Ok(())) => {
                    p.dirty = false;
                    p.wake = wake_at(now.inst, wake);
                    let _ = unsafe { ShowWindow(p.h, SW_SHOWNOACTIVATE) };
                }
                _ => {
                    p.target = None;
                    p.wake = Some(now.inst + Duration::from_millis(500));
                }
            }
        }
    }
    fn dirty(&mut self, h: HWND) {
        if let Some(i) = self.index(h) {
            self.cards[i].dirty = true;
        } else if let Some(p) = self.panel.as_mut().filter(|p| p.h == h) {
            p.dirty = true;
        }
    }

    // --- Correo ---

    fn receive(&mut self, m: Msg) {
        match m {
            Msg::Data(d) => {
                let old = std::mem::replace(&mut self.data, *d);
                for i in 0..self.cards.len() {
                    let c = &mut self.cards[i];
                    c.dirty |= c.w.kind.changed(&old, &self.data);
                    // La nota nueva ya tiene id: este widget se queda con ella.
                    if let Some((draft, id)) = c.live.draft.as_ref().and_then(|d| self.data.made.iter().find(|m| m.0 == d.0)).copied().filter(|m| self.data.notes.iter().any(|n| n.id == m.1)) {
                        c.live.draft = None;
                        if let Some(e) = c.live.edit.as_mut().filter(|e| e.draft == draft) {
                            e.note = Some(id);
                        }
                        c.w.opts.note = Some(id);
                        self.save_soon();
                    }
                }
            }
            Msg::Theme(t) => {
                self.palette = *t;
                (0..self.cards.len()).for_each(|i| self.glaze(i));
                if let Some(p) = &mut self.panel {
                    p.dirty = true;
                }
            }
            Msg::Offer(k) => {
                self.offered = k;
                self.stale_panel();
            }
            Msg::Add(k) => {
                self.edit(true, None);
                if self.editing {
                    self.choose(None);
                    self.add(k);
                }
            }
            Msg::Clear => {
                self.edit(false, None);
                for id in self.cards.iter().map(|c| c.w.id).collect::<Vec<_>>() {
                    self.remove(id);
                }
            }
            Msg::Edit(on) => self.edit(on, None),
            Msg::Shown(on) => {
                if on != self.shown {
                    self.shown = on;
                    if !on {
                        self.edit(false, None);
                    }
                    for c in &mut self.cards {
                        // Al volver aparecen con su próximo cuadro.
                        if !on && std::mem::take(&mut c.shown) {
                            let _ = unsafe { ShowWindow(c.h, SW_HIDE) };
                        }
                        c.dirty = true;
                    }
                    self.look();
                }
            }
            Msg::Glass(s) => {
                self.glass_by = None;
                if s != self.shots {
                    self.shots = s;
                    (0..self.cards.len()).for_each(|i| self.glaze(i));
                }
            }
            Msg::Photo { id, turn, list, at, image } => {
                let Some(c) = self.cards.iter_mut().find(|c| c.w.id == id && c.album.turn == turn) else { return };
                let many = list.len() > 1;
                (c.album.list, c.album.at, c.album.busy) = (list, at, false);
                c.album.next = many.then(|| Instant::now() + Duration::from_secs(c.w.opts.every.max(5) as u64));
                match image {
                    Some(p) => {
                        c.live.photo.before = c.live.photo.now.replace(Arc::new(p));
                        c.live.photo.changed = c.live.photo.before.is_some().then(Instant::now);
                        c.live.photo.missing = false;
                    }
                    None => {
                        c.live.photo = Default::default();
                        c.live.photo.missing = true;
                    }
                }
                c.dirty = true;
            }
            Msg::Picked(id, path) => {
                let Some(i) = self.cards.iter().position(|c| c.w.id == id) else { return };
                self.cards[i].w.opts.path = Some(path);
                self.cards[i].live.photo = Default::default();
                self.album(i, true);
                self.save_soon();
                self.stale_panel();
            }
            Msg::Probe(to) => {
                let cards = self.cards.iter().map(|c| Seen { kind: c.w.kind, size: c.w.size, hwnd: c.h.0 as isize, rect: [c.at.l, c.at.t, c.at.r, c.at.b], seen: c.seen, glass: c.glass.is_some() }).collect();
                let _ = to.send(Probe { cards, drawn: self.drawn, editing: self.editing, raised: self.raised, listening: self.capture.is_some(), active: self.active(), panel: self.panel.as_ref().map(|p| p.h.0 as isize) });
            }
            Msg::Pretend(on) => {
                self.pretend = on;
                self.look();
            }
            Msg::Quit => self.quit = true,
        }
    }
    fn stale_panel(&mut self) {
        if let Some(p) = &mut self.panel {
            p.dirty = true;
        }
    }

    // --- Fotos ---

    /// Pide la siguiente foto; `again`: volver a leer la carpeta desde el principio.
    fn album(&mut self, i: usize, again: bool) {
        let (mail, c) = (self.mail.clone(), &mut self.cards[i]);
        c.dirty = true;
        let Some(path) = c.w.opts.path.clone() else { return };
        if c.album.busy && !again {
            return;
        }
        c.album.busy = true;
        c.album.turn += u32::from(again);
        c.album.next = None;
        // Al terminar la vuelta se relee: puede haber fotos nuevas.
        let again = again || c.album.at + 1 >= c.album.list.len();
        let (mut list, mut at) = if again { (Vec::new(), 0) } else { (c.album.list.clone(), c.album.at + 1) };
        let (id, turn, shuffle, size) = (c.w.id, c.album.turn, c.w.opts.shuffle, (c.slot.w() as u32, c.slot.h() as u32));
        let spawned = std::thread::Builder::new().name("islet-widgets-fotos".into()).spawn(move || {
            let _com = Com::new();
            let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if list.is_empty() {
                    list = picture::list(&path);
                    if shuffle {
                        Dice::new(Now::read().unix as u64).shuffle(&mut list);
                    }
                }
                // Una foto dañada se salta; con cinco seguidas ya no se insiste.
                for _ in 0..5.min(list.len()) {
                    if let Ok(p) = picture::load(&list[at], |w, h| picture::cover(w, h, size.0, size.1)) {
                        return Some(p);
                    }
                    at = (at + 1) % list.len();
                }
                None
            })).unwrap_or(None);
            mail.send(Msg::Photo { id, turn, list, at, image });
        });
        if spawned.is_err() {
            self.cards[i].album.busy = false;
        }
    }
    fn pick(&mut self, h: HWND, folder: bool) {
        let Some(id) = self.index(h).map(|i| self.cards[i].w.id).or(self.chosen) else { return };
        let mail = self.mail.clone();
        // El selector tiene su propio bucle de mensajes: en este hilo congelaría a los demás widgets.
        let _ = std::thread::Builder::new().name("islet-widgets-elegir".into()).spawn(move || {
            let _com = Com::apartment();
            if let Ok(p) = choose_path(folder) {
                mail.send(Msg::Picked(id, p));
            }
        });
    }

    // --- Entrada ---

    fn event(&mut self, h: HWND, e: Event) {
        match e {
            Event::Move(at, screen) => self.moved(h, at, screen),
            Event::Leave => {
                if self.mouse.is_some_and(|m| m.0 == h) {
                    self.mouse = None;
                    IBEAM.set(false);
                    self.dirty(h);
                }
            }
            Event::Down(at, screen, shift) => self.pressed(h, at, screen, shift),
            Event::Up(at) => self.released(h, at),
            Event::Cancel => {
                if self.hold.is_some() {
                    self.drop_card(h);
                    self.dirty(h);
                }
            }
            Event::Right => {
                if let Some(i) = self.index(h) {
                    let id = self.cards[i].w.id;
                    self.edit(true, Some(id));
                }
            }
            Event::Wheel(d) => {
                let live = match self.index(h) {
                    Some(i) => Some(&mut self.cards[i].live),
                    None => self.panel.as_mut().filter(|p| p.h == h).map(|p| &mut p.live),
                };
                if let Some(l) = live.filter(|l| l.scroll_max > 0.0) {
                    l.scroll = (l.scroll - d * 56.0).clamp(0.0, l.scroll_max);
                    self.dirty(h);
                }
            }
            Event::Key(k, shift, ctrl) => self.key(h, VIRTUAL_KEY(k), shift, ctrl),
            Event::Text(s) => self.typing(h, |e| e.insert(&s)),
            Event::Blur => {
                if self.focus.is_some_and(|f| f.0 == h) {
                    // El foco ya se fue a donde el usuario quiso: no se le quita.
                    self.focus = None;
                    self.commit(h, true);
                }
            }
            Event::Paint => self.dirty(h),
            Event::Locked(on) => {
                self.locked = on;
                self.look_soon();
            }
            Event::Asleep(on) => {
                self.asleep = on;
                self.look_soon();
            }
            Event::Clock => self.cards.iter_mut().for_each(|c| c.dirty = true),
            Event::Screens => self.screens_at = Some(Instant::now() + Duration::from_millis(300)),
            Event::Wallpaper => self.glass_at = Some(Instant::now() + Duration::from_millis(700)),
            Event::Taskbar => {
                ordering(|| desk::sink(self.ctl));
                self.order();
                self.screens_at = Some(Instant::now() + Duration::from_secs(1));
                self.glass_at = Some(Instant::now() + Duration::from_secs(2));
            }
            Event::Front => self.look_soon(),
        }
    }
    fn place_of(&self, h: HWND) -> Option<(f32, &[Hit])> {
        match self.index(h) {
            Some(i) => Some((self.cards[i].scale, &self.cards[i].hits)),
            None => self.panel.as_ref().filter(|p| p.h == h).map(|p| (p.scale, &p.hits[..])),
        }
    }
    fn moved(&mut self, h: HWND, at: (i32, i32), screen: (i32, i32)) {
        let Some((scale, hits)) = self.place_of(h) else { return };
        let p = (at.0 as f32 / scale, at.1 as f32 / scale);
        let old = self.mouse.filter(|m| m.0 == h).map(|m| m.1);
        let changed = under(hits, old) != under(hits, Some(p));
        let ibeam = hit_at(hits, p).is_some_and(|h| h.how == How::Text);
        let before = self.mouse.replace((h, p)).filter(|m| m.0 != h);
        if let Some((b, _)) = before {
            self.dirty(b);
        }
        IBEAM.set(ibeam);
        if changed {
            self.dirty(h);
        }
        match self.hold.take_if(|x| x.0 == h) {
            Some((_, Hold::Drag(dx, dy))) => {
                self.hold = Some((h, Hold::Drag(dx, dy)));
                self.drag(h, screen.0 - dx, screen.1 - dy);
            }
            Some((_, Hold::Slide(id, track))) => {
                self.slide(h, &id, track, p.0);
                self.hold = Some((h, Hold::Slide(id, track)));
            }
            Some((_, Hold::Text)) => {
                self.hold = Some((h, Hold::Text));
                self.point(h, p, true);
            }
            other => self.hold = other,
        }
    }
    fn pressed(&mut self, h: HWND, at: (i32, i32), screen: (i32, i32), shift: bool) {
        let Some((scale, hits)) = self.place_of(h) else { return };
        let p = (at.0 as f32 / scale, at.1 as f32 / scale);
        let hit = hit_at(hits, p).cloned();
        self.mouse = Some((h, p));
        // Un clic fuera del texto termina de escribir.
        let stays = matches!(&hit, Some(x) if x.how == How::Text && self.edited(h).is_some_and(|e| x.cmd == Cmd::Edit(e.field)));
        if self.focus.is_some() && !stays {
            self.blur(true);
        }
        let Some(origin) = self.index(h).map(|i| self.cards[i].at).or(self.panel.as_ref().map(|p| p.at)) else { return };
        let grab = Hold::Drag(screen.0 - origin.l, screen.1 - origin.t);
        let hold = match hit {
            Some(Hit { cmd: Cmd::Grab, .. }) => grab,
            Some(Hit { cmd: Cmd::Volume(id), how: How::Slide(track), .. }) => {
                self.slide(h, &id, track, p.0);
                Hold::Slide(id, track)
            }
            Some(Hit { cmd: Cmd::Edit(f), how: How::Text, .. }) => {
                if !stays {
                    self.write(h, f);
                }
                self.point(h, p, shift && stays);
                Hold::Text
            }
            Some(x) => Hold::Press(x.cmd),
            None => match self.index(h) {
                Some(i) if self.editing => {
                    self.choose(Some(self.cards[i].w.id));
                    self.cards[i].fly = None;
                    ordering(|| desk::lift(h));
                    grab
                }
                _ => return,
            },
        };
        self.hold = Some((h, hold));
        self.dirty(h);
    }
    fn released(&mut self, h: HWND, at: (i32, i32)) {
        let cmd = match &self.hold {
            Some((k, Hold::Press(c))) if *k == h => Some(c.clone()),
            _ => None,
        };
        self.drop_card(h);
        self.dirty(h);
        let Some((scale, hits)) = self.place_of(h) else { return };
        let p = (at.0 as f32 / scale, at.1 as f32 / scale);
        if let Some(c) = cmd.filter(|c| hit_at(hits, p).is_some_and(|x| x.cmd == *c)) {
            self.run(h, c);
        }
    }
    fn slide(&mut self, h: HWND, id: &str, track: islet_gfx::Rect, x: f32) {
        let v = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
        let v = (v * 100.0).round() / 100.0;
        let Some(i) = self.index(h) else { return };
        if self.cards[i].live.slide.as_ref().is_some_and(|s| s.1 == v) {
            return;
        }
        self.cards[i].live.slide = Some((id.to_owned(), v));
        self.cards[i].dirty = true;
        // Hasta que la app conteste, se enseña lo pedido.
        if let Some(c) = self.data.channels.iter_mut().find(|c| c.id == id) {
            c.volume = v;
        }
        self.emit(Action::SetVolume { channel: id.to_owned(), volume: v });
    }

    // --- Mover y cambiar de tamaño ---

    /// Pantalla y celda libre más cercanas a una esquina.
    fn landing(&self, i: usize, l: i32, t: i32) -> Option<(usize, (i32, i32))> {
        let c = &self.cards[i];
        let (x, y) = c.at.at(l, t).center();
        let far = |s: &Screen| { let (cx, cy) = (x.clamp(s.full.l, s.full.r), y.clamp(s.full.t, s.full.b)); (cx - x).pow(2) + (cy - y).pow(2) };
        let n = (0..self.screens.len()).min_by_key(|n| far(&self.screens[*n]))?;
        let s = &self.screens[n];
        nearest(s, s.snap(l, t, c.w.size), c.w.size, &self.taken(n, Some(c.w.id))).map(|cell| (n, cell))
    }
    /// Celdas ocupadas en una pantalla, sin contar `except`.
    fn taken(&self, screen: usize, except: Option<u64>) -> Vec<((i32, i32), Size)> {
        let s = &self.screens[screen];
        self.cards.iter().filter(|c| Some(c.w.id) != except && s.full.contains(c.slot.center().0, c.slot.center().1)).map(|c| (s.snap(c.slot.l, c.slot.t, c.w.size), c.w.size)).collect()
    }
    fn drag(&mut self, h: HWND, l: i32, t: i32) {
        if let Some(p) = self.panel.as_mut().filter(|p| p.h == h) {
            p.at = p.at.at(l, t);
            let _ = unsafe { SetWindowPos(h, None, l, t, 0, 0, MOVE | SWP_NOSIZE) };
            return;
        }
        let Some(i) = self.index(h) else { return };
        self.cards[i].at = self.cards[i].at.at(l, t);
        let _ = unsafe { SetWindowPos(h, None, l, t, 0, 0, MOVE | SWP_NOSIZE) };
        if let Some((n, cell)) = self.landing(i, l, t) {
            let (r, scale) = (self.screens[n].rect(cell, self.cards[i].w.size), self.screens[n].scale);
            self.ghost(Some((r, scale)), h);
        }
    }
    /// Suelta lo que se arrastraba, si algo se arrastraba.
    fn drop_card(&mut self, h: HWND) {
        let held = self.hold.take();
        self.ghost(None, h);
        let Some(i) = self.index(h) else { return };
        self.cards[i].live.slide = None;
        if !matches!(held, Some((_, Hold::Drag(..)))) {
            return;
        }
        let at = self.cards[i].at;
        if let Some((n, cell)) = self.landing(i, at.l, at.t) {
            self.settle(i, n, cell);
        }
    }
    fn settle(&mut self, i: usize, n: usize, (col, row): (i32, i32)) {
        let s = &self.screens[n];
        let (cols, rows) = s.cells();
        let home = Home { screen: s.key.clone(), col, row, cols, rows };
        let c = &mut self.cards[i];
        if c.w.home != home {
            c.w.home = home;
            self.save_soon();
        }
        // Obliga a colocarla aunque vuelva a la misma celda.
        self.cards[i].slot = Px { l: i32::MIN, ..self.cards[i].slot };
        self.refresh();
    }
    fn ghost(&mut self, at: Option<(Px, f32)>, below: HWND) {
        let Some((r, scale)) = at else {
            if let Some(g) = self.ghost.take() {
                drop(g.target);
                let _ = unsafe { DestroyWindow(g.h) };
            }
            return;
        };
        if self.ghost.is_none() {
            let Ok(h) = create(PCWSTR::null(), EX | WS_EX_TRANSPARENT | WS_EX_LAYERED) else { return };
            self.ghost = Some(Ghost { h, target: None, at: Px::default() });
        }
        let (Some(g), Some(gfx)) = (&mut self.ghost, &self.gfx) else { return };
        if g.at == r {
            return;
        }
        let sized = (g.at.w(), g.at.h()) != (r.w(), r.h());
        g.at = r;
        ordering(|| {
            let _ = unsafe { SetWindowPos(g.h, Some(below), r.l, r.t, r.w(), r.h(), SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        });
        if sized {
            g.target = None;
            g.target = gfx.window_target(g.h, r.w() as u32, r.h() as u32).ok();
            if let Some(t) = &mut g.target {
                let _ = t.draw(scale, |c| panel::ghost(c, &self.palette, c.bounds()));
            }
            let _ = unsafe { ShowWindow(g.h, SW_SHOWNOACTIVATE) };
        }
    }
    fn add(&mut self, kind: Kind) {
        let size = Size::S;
        // Primero la pantalla donde está el panel, desde su esquina superior derecha.
        let near = self.panel.as_ref().map_or((0, 0), |p| p.at.center());
        let mut order: Vec<usize> = (0..self.screens.len()).collect();
        order.sort_by_key(|n| !self.screens[*n].full.contains(near.0, near.1));
        let spot = order.into_iter().find_map(|n| { let s = &self.screens[n]; nearest(s, (s.cells().0, 0), size, &self.taken(n, None)).map(|c| (n, c)) });
        let Some((n, (col, row))) = spot else { return self.full(true) };
        let s = &self.screens[n];
        let (cols, rows) = s.cells();
        let id = self.cards.iter().map(|c| c.w.id).max().unwrap_or(0) + 1;
        let today = Now::read().local.date;
        let mut opts = Opts::default();
        if kind == Kind::Countdown {
            opts = Opts { title: "Año nuevo".into(), date: panel::next_year(today).iso(), since: today.iso(), ..opts };
        }
        let home = Home { screen: s.key.clone(), col, row, cols, rows };
        if !self.insert(Widget { id, kind, size, home, opts }) {
            return;
        }
        self.full(false);
        self.refresh();
        self.order();
        self.look();
        self.placed();
        self.save_soon();
        // Lo que no sirve sin elegir algo abre sus opciones.
        if matches!(kind, Kind::Countdown | Kind::Photos) {
            self.choose(Some(id));
        }
    }
    fn resize(&mut self, i: usize, size: Size) {
        let c = &self.cards[i];
        if c.w.size == size {
            return;
        }
        let (x, y) = c.slot.center();
        let Some(n) = self.screens.iter().position(|s| s.full.contains(x, y)) else { return };
        let s = &self.screens[n];
        match nearest(s, s.snap(c.slot.l, c.slot.t, size), size, &self.taken(n, Some(c.w.id))) {
            Some(cell) => {
                self.cards[i].w.size = size;
                self.full(false);
                self.settle(i, n, cell);
                self.save_soon();
                self.stale_panel();
            }
            None => self.full(true),
        }
    }
    fn full(&mut self, on: bool) {
        if let Some(p) = self.panel.as_mut().filter(|p| p.full != on) {
            (p.full, p.dirty) = (on, true);
        }
        if on {
            self.choose(None);
        }
    }

    // --- Modo edición ---

    fn edit(&mut self, on: bool, id: Option<u64>) {
        if on && !self.shown {
            return;
        }
        if on != self.editing {
            self.blur(true);
            self.editing = on;
            self.hold = None;
            if on {
                self.hook();
                self.open_panel();
            } else {
                self.chosen = None;
                self.ghost(None, HWND::default());
                if let Some(p) = self.panel.take() {
                    self.forget(p.h);
                    drop(p.target);
                    let _ = unsafe { DestroyWindow(p.h) };
                }
                if self.cards.is_empty() {
                    self.unhook();
                    self.gfx = None;
                }
            }
            self.order();
            self.cards.iter_mut().for_each(|c| c.dirty = true);
            self.look();
            self.emit(Action::Editing(on));
        }
        if on && id.is_some() {
            self.choose(id);
        }
    }
    fn choose(&mut self, id: Option<u64>) {
        if self.chosen == id {
            return;
        }
        if let Some(h) = self.panel.as_ref().map(|p| p.h).filter(|h| self.focus.is_some_and(|f| f.0 == *h)) {
            self.blur(true);
            self.dirty(h);
        }
        let old = std::mem::replace(&mut self.chosen, id);
        for c in self.cards.iter_mut().filter(|c| Some(c.w.id) == old || Some(c.w.id) == id) {
            c.dirty = true;
        }
        if let Some(p) = &mut self.panel {
            p.live = Live::default();
            p.dirty = true;
            if old.is_some() != id.is_some() {
                // Cambia de alto sin moverse de su esquina.
                p.at.b = p.at.t + (panel::height(id.is_some()) * p.scale).round() as i32;
                let _ = unsafe { SetWindowPos(p.h, None, 0, 0, p.at.w(), p.at.h(), MOVE | SWP_NOMOVE) };
                shape(p.h, p.at.w(), p.at.h(), p.scale);
                if let Some(t) = &mut p.target {
                    let _ = t.resize(p.at.w() as u32, p.at.h() as u32);
                }
            }
        }
    }
    fn open_panel(&mut self) {
        let Some(s) = self.screens.first() else { return };
        let Ok(h) = create(w!("Islet · Editar widgets"), EX) else { return };
        let (w, k) = ((panel::WIDTH * s.scale).round() as i32, ((panel::height(false) * s.scale).round() as i32).min(s.work.h() - 16));
        let (l, t) = (s.work.l + (s.work.w() - w) / 2, s.work.t + (s.work.h() - k) / 2);
        let at = Px::new(l, t, l + w, t + k);
        let _ = unsafe { SetWindowPos(h, None, l, t, w, k, MOVE) };
        shape(h, w, k, s.scale);
        self.panel = Some(Panel { h, target: None, live: Live::default(), samples: Samples::new(&Now::read()), at, scale: s.scale, hits: Vec::new(), dirty: true, wake: None, full: false });
    }

    // --- Escribir ---

    fn live(&mut self, h: HWND) -> Option<&mut Live> {
        match self.index(h) {
            Some(i) => Some(&mut self.cards[i].live),
            None => self.panel.as_mut().filter(|p| p.h == h).map(|p| &mut p.live),
        }
    }
    fn edited(&self, h: HWND) -> Option<&Edit> {
        match self.index(h) {
            Some(i) => self.cards[i].live.edit.as_ref(),
            None => self.panel.as_ref().filter(|p| p.h == h).and_then(|p| p.live.edit.as_ref()),
        }
    }
    fn point(&mut self, h: HWND, p: (f32, f32), select: bool) {
        if let Some(e) = self.live(h).and_then(|l| l.edit.as_mut()) {
            e.point = Some((p.0, p.1, select));
            e.typed = Instant::now();
        }
        self.dirty(h);
    }
    /// Empieza a escribir en un campo: es lo único que toma el foco.
    fn write(&mut self, h: HWND, field: Field) {
        let opts = self.chosen().map(|i| self.cards[i].w.opts.clone()).unwrap_or_default();
        let (text, note) = match field {
            Field::Note => {
                let own = self.index(h).and_then(|i| self.cards[i].w.opts.note);
                let n = self.data.notes.iter().find(|n| Some(n.id) == own).or(self.data.notes.first());
                if let Some(id) = n.filter(|n| !crate::editor::Editor::fits(&n.text)).map(|n| n.id) {
                    self.blur(true);
                    return self.emit(Action::OpenNote(id));
                }
                (n.map_or(String::new(), |n| n.text.clone()), n.map(|n| n.id))
            }
            Field::Todo => (String::new(), None),
            Field::Title => (opts.title, None),
            Field::Date => (opts.target().map_or(String::new(), |d| d.short()), None),
        };
        self.begin(h, Edit::new(field, &text, note));
    }
    fn begin(&mut self, h: HWND, e: Edit) {
        self.blur(true);
        let Some(l) = self.live(h) else { return };
        l.edit = Some(e);
        unsafe {
            let previous = GetForegroundWindow();
            // Windows lo concede porque el último clic fue en esta ventana.
            let _ = SetForegroundWindow(h);
            let _ = SetFocus(Some(h));
            self.focus = Some((h, previous));
        }
        self.dirty(h);
    }
    /// Deja de escribir y devuelve el foco a quien lo tenía.
    fn blur(&mut self, keep: bool) {
        let Some((h, previous)) = self.focus.take() else { return };
        self.commit(h, keep);
        unsafe {
            if GetForegroundWindow() == h && previous != h && IsWindow(Some(previous)).as_bool() {
                let _ = SetForegroundWindow(previous);
            }
        }
    }
    /// Cierra el campo. Una nota se guarda siempre; lo demás, solo si `keep`.
    fn commit(&mut self, h: HWND, keep: bool) {
        self.dirty(h);
        self.keep_note(h, true);
        let Some(e) = self.live(h).and_then(|l| l.edit.take()) else { return };
        let text = e.ed.text();
        match e.field {
            Field::Note => {}
            Field::Todo => {
                if keep && !text.trim().is_empty() {
                    self.emit(Action::AddTodo(text.trim().to_owned()));
                }
            }
            Field::Title | Field::Date if keep => {
                let Some(i) = self.chosen() else { return };
                let (today, o) = (Now::read().local.date, &mut self.cards[i].w.opts);
                if e.field == Field::Title {
                    o.title = text.trim().to_owned();
                } else if let Some(d) = parse_date(&text, today).filter(|d| Some(*d) != o.target()) {
                    (o.date, o.since) = (d.iso(), today.iso());
                }
                self.cards[i].dirty = true;
                self.save_soon();
            }
            _ => {}
        }
    }
    /// Manda a guardar la nota que se escribe, si cambió.
    fn keep_note(&mut self, h: HWND, closing: bool) {
        let ids: Vec<u64> = self.data.notes.iter().map(|n| n.id).collect();
        let Some(a) = self.live(h).and_then(|l| l.edit.as_mut()).filter(|e| e.field == Field::Note).and_then(|e| e.save(closing, |id| ids.contains(&id))) else { return };
        if let Action::SaveNote { id, draft, text } = &a {
            match self.data.notes.iter_mut().find(|n| Some(n.id) == *id) {
                Some(n) => n.text = text.clone(),
                None => {
                    if let Some(l) = self.live(h) {
                        l.draft = (!text.trim().is_empty()).then(|| (*draft, text.clone()));
                    }
                }
            }
        }
        self.cards.iter_mut().filter(|c| c.w.kind == Kind::Note).for_each(|c| c.dirty = true);
        self.emit(a);
    }
    /// Cuándo hay que guardar lo que se está escribiendo.
    fn note_due(&self) -> Option<Instant> {
        self.edited(self.focus?.0)?.due()
    }
    fn typing(&mut self, h: HWND, f: impl FnOnce(&mut crate::editor::Editor)) {
        if let Some(e) = self.live(h).and_then(|l| l.edit.as_mut()) {
            f(&mut e.ed);
            (e.changed, e.typed) = (e.changed.or(Some(Instant::now())), Instant::now());
            self.dirty(h);
        }
    }
    fn key(&mut self, h: HWND, k: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        use crate::editor::Move;
        let Some(field) = self.edited(h).map(|e| e.field) else {
            if k == VK_ESCAPE {
                self.edit(false, None);
            }
            return;
        };
        let step = |a: Move, b: Move| if ctrl { b } else { a };
        let go = |m: &mut Self, to: Move| {
            if let Some(e) = m.live(h).and_then(|l| l.edit.as_mut()) {
                e.ed.step(to, shift);
                e.typed = Instant::now();
            }
            m.dirty(h);
        };
        match k {
            VK_ESCAPE => self.blur(false),
            VK_RETURN if field == Field::Note => self.typing(h, |e| e.insert("\n")),
            VK_RETURN if field == Field::Todo => {
                // Se queda listo para el siguiente.
                let text = self.edited(h).map_or(String::new(), |e| e.ed.text());
                if text.trim().is_empty() {
                    return self.blur(false);
                }
                self.emit(Action::AddTodo(text.trim().to_owned()));
                self.typing(h, |e| *e = crate::editor::Editor::new("", false));
            }
            VK_RETURN | VK_TAB => self.blur(true),
            VK_LEFT => go(self, step(Move::Left, Move::WordLeft)),
            VK_RIGHT => go(self, step(Move::Right, Move::WordRight)),
            VK_HOME => go(self, Move::Home),
            VK_END => go(self, Move::End),
            VK_UP | VK_DOWN if field == Field::Note => {
                if let Some(e) = self.live(h).and_then(|l| l.edit.as_mut()) {
                    e.vertical = Some((if k == VK_UP { -1 } else { 1 }, shift));
                    e.typed = Instant::now();
                }
                self.dirty(h);
            }
            VK_BACK => self.typing(h, |e| e.delete(step(Move::Left, Move::WordLeft))),
            VK_DELETE => self.typing(h, |e| e.delete(step(Move::Right, Move::WordRight))),
            VK_A if ctrl => {
                if let Some(e) = self.live(h).and_then(|l| l.edit.as_mut()) {
                    e.ed.select_all();
                }
                self.dirty(h);
            }
            VK_C | VK_X if ctrl => {
                let s = self.edited(h).map_or(String::new(), |e| e.ed.selected());
                if !s.is_empty() {
                    clip::copy(h, &s);
                    if k == VK_X {
                        self.typing(h, |e| { e.erase(); });
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(s) = clip::paste(h) {
                    self.typing(h, |e| e.insert(&s));
                }
            }
            _ => {}
        }
    }

    // --- Órdenes ---

    fn run(&mut self, h: HWND, c: Cmd) {
        let own = self.index(h);
        // En el panel, lo que se cambia es el widget elegido.
        let Some(i) = own.or(self.chosen()) else {
            match c {
                Cmd::Add(k) => self.add(k),
                Cmd::Done => self.edit(false, None),
                _ => {}
            }
            return;
        };
        let today = Now::read().local.date;
        let id = self.cards[i].w.id;
        match c {
            Cmd::Act(a) => {
                self.guess(&a);
                self.emit(a);
            }
            Cmd::Calc(k) => self.cards[i].live.calc.press(k),
            Cmd::Month(n) => self.cards[i].live.month += n,
            Cmd::ThisMonth => self.cards[i].live.month = 0,
            Cmd::Note(d) => {
                let n = self.data.notes.len() as i32;
                if n > 0 {
                    let at = self.data.notes.iter().position(|x| Some(x.id) == self.cards[i].w.opts.note).unwrap_or(0) as i32;
                    self.cards[i].w.opts.note = Some(self.data.notes[(at + d).rem_euclid(n) as usize].id);
                    self.cards[i].live.scroll = 0.0;
                    self.save_soon();
                }
            }
            Cmd::NewNote => self.begin(h, Edit::new(Field::Note, "", None)),
            Cmd::Edit(f) => self.write(h, f),
            Cmd::Water(n) => {
                self.water.add(today, n);
                self.wet();
            }
            Cmd::Goal(n) => {
                self.water.goal = (self.water.goal as i32 + n).clamp(1, 20) as u8;
                self.wet();
            }
            Cmd::Breathe => {
                let l = &mut self.cards[i].live;
                l.breathe = if l.breathe.is_some() { None } else { Some(Instant::now()) };
            }
            Cmd::NextPhoto => self.album(i, false),
            Cmd::PickPhoto => self.pick(h, false),
            Cmd::PickFolder => self.pick(h, true),
            Cmd::Configure => self.edit(true, Some(id)),
            Cmd::Remove => self.remove(id),
            Cmd::Resize(s) => {
                self.choose(Some(id));
                self.resize(i, s);
            }
            Cmd::Add(k) => self.add(k),
            Cmd::Palette => self.choose(None),
            Cmd::Done => self.edit(false, None),
            Cmd::Set(o) => {
                let w = &mut self.cards[i].w.opts;
                match o {
                    Opt::Digital(v) => w.digital = v,
                    Opt::Seconds(v) => w.seconds = v,
                    Opt::Visualizer(v) => w.visualizer = v,
                    Opt::Metric(v) => w.metric = v,
                    Opt::Shuffle(v) => w.shuffle = v,
                    Opt::Every(v) => w.every = v,
                    Opt::South(v) => w.south = v,
                    Opt::Rhythm(v) => w.rhythm = v,
                }
                match o {
                    Opt::Rhythm(_) => self.cards[i].live.breathe = None,
                    Opt::Shuffle(_) | Opt::Every(_) => self.album(i, true),
                    _ => {}
                }
                self.save_soon();
            }
            // Se resuelven al pulsar, no al soltar.
            Cmd::Volume(_) | Cmd::Grab => {}
        }
        if let Some(i) = self.cards.iter().position(|c| c.w.id == id) {
            self.cards[i].dirty = true;
        }
        self.stale_panel();
    }
    fn wet(&mut self) {
        self.cards.iter_mut().filter(|c| c.w.kind == Kind::Water).for_each(|c| c.dirty = true);
        self.save_soon();
    }
    /// Lo que es seguro que va a cambiar se enseña ya, sin esperar la vuelta de la app.
    fn guess(&mut self, a: &Action) {
        match a {
            Action::ToggleTodo(id) => self.data.todos.iter_mut().filter(|t| t.id == *id).for_each(|t| t.done = !t.done),
            Action::RemoveTodo(id) => self.data.todos.retain(|t| t.id != *id),
            Action::ToggleMute(id) => self.data.channels.iter_mut().filter(|c| c.id == *id).for_each(|c| c.muted = !c.muted),
            _ => return,
        }
        self.cards.iter_mut().filter(|c| matches!(c.w.kind, Kind::Todo | Kind::Mixer)).for_each(|c| c.dirty = true);
    }

    fn close(mut self) {
        self.blur(true);
        if self.save_at.is_some() {
            self.save();
        }
        self.capture = None;
        self.unhook();
        self.ghost(None, HWND::default());
        for h in self.cards.drain(..).map(|c| c.h).chain(self.panel.take().map(|p| p.h)).collect::<Vec<_>>() {
            let _ = unsafe { DestroyWindow(h) };
        }
        let _ = unsafe { DestroyWindow(self.ctl) };
    }
}

fn choose_path(folder: bool) -> Result<PathBuf> {
    // SAFETY: diálogo del sistema en un hilo propio; el texto se libera tras copiarlo.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        let base = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        if folder {
            d.SetOptions(base | FOS_PICKFOLDERS)?;
            d.SetTitle(w!("Carpeta de fotos"))?;
        } else {
            d.SetOptions(base | FOS_FILEMUSTEXIST)?;
            d.SetTitle(w!("Elegir una foto"))?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Fotos"), pszSpec: w!("*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.heic;*.heif;*.tif;*.tiff") }])?;
        }
        d.Show(None)?;
        let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = Path::new(&p.to_string().unwrap_or_default()).to_owned();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(path)
    }
}
