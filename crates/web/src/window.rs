//! Hilo, ventana y estado del navegador. Todo ocurre en un solo hilo; las órdenes y los avisos de WebView2 se
//! encolan y se atienden desde el bucle de mensajes, nunca dentro de otra llamada.
use crate::{
    address::{self, Address, SearchEngine, Shown},
    layout::{self, Bar, Button, ScreenRect, Shortcut},
    paint::{self, Chrome, Panel, PromptText, Style},
    profile::{self, Process},
    view::{self, Ask, Permission, View, ViewEvent, ViewOptions, ViewSink},
    site::{self, Site},
    Options, Probe, WebError, WebEvent,
};
use islet_core::Theme;
use islet_gfx::{Color, Gfx, Icon, Rect, WindowTarget};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::{atomic::{AtomicIsize, Ordering}, Arc, Mutex, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{w, BOOL, HRESULT, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Ole::{OleInitialize, OleUninitialize}},
        UI::{Controls::{EM_SETSEL, WM_MOUSELEAVE}, HiDpi::*, Input::KeyboardAndMouse::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};

pub type Callback = Arc<dyn Fn(WebEvent) + Send + Sync>;

pub enum Command {
    Show { island: ScreenRect, input: Option<String> },
    Toggle(ScreenRect),
    Hide,
    Close,
    SetEngine(SearchEngine),
    SetTheme(Theme),
    SetStyle(Option<Style>),
    SetOffline(bool),
    Probe(Box<dyn FnOnce(Probe) + Send>),
    Capture(PathBuf, Box<dyn FnOnce(bool) + Send>),
    Quit,
}

/// Lo que comparten la app y el hilo.
#[derive(Default)]
pub struct Mailbox {
    queue: Mutex<VecDeque<Command>>,
    hwnd: AtomicIsize,
}
impl Mailbox {
    pub fn send(&self, c: Command) {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).push_back(c);
        // SAFETY: si la ventana ya no existe, falla y no pasa nada.
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd.load(Ordering::Acquire) as _)), WM_COMMANDS, WPARAM(0), LPARAM(0)) };
    }
    fn next(&self) -> Option<Command> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
    }
}

const WM_COMMANDS: u32 = WM_APP + 1;
const WM_VIEW: u32 = WM_APP + 2;
const TIMER_SPIN: usize = 1;
const TIMER_DESTROY: usize = 2;
const TIMER_SUSPEND: usize = 3;
const TIMER_PROMPT: usize = 4;
const TIMER_START: usize = 5;
const TIMER_HINT: usize = 6;
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_THICKFRAME.0 | WS_CLIPCHILDREN.0);
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
/// Un aviso recién aparecido no acepta clics: alguien podría estar pulsando justo ahí.
const PROMPT_GUARD: Duration = Duration::from_millis(500);
/// Cuánto se espera al salir. Menos que el plazo de `Browser::drop`.
const FINISH_LIMIT: Duration = Duration::from_secs(9);
const PROMPT_LIMIT: Duration = Duration::from_secs(30);
/// Avisos en espera a la vez; una página no puede apilar cientos.
const MAX_PROMPTS: usize = 4;
/// Si WebView2 no contesta en este plazo, se da por fallido en vez de quedarse en "Abriendo…".
const START_LIMIT: Duration = Duration::from_secs(30);
/// La barra sigue a la vista un momento al pasar a pantalla completa: una página podría dibujar una barra falsa.
const HINT: Duration = Duration::from_secs(3);
const RUNTIME_PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

struct Session {
    dir: PathBuf,
    browser: Rc<RefCell<Option<Process>>>,
}
enum Prompt {
    Permission(Ask),
    /// Cerrar cancelaría una descarga.
    Download,
}

struct State {
    theme: Theme,
    /// Los de un tema propio del usuario.
    own: Option<Style>,
    engine: SearchEngine,
    offline: bool,
    pinned: bool,
    visible: bool,
    /// Ya tiene posición; al cerrar se vuelve a colocar bajo la isla.
    placed: bool,
    active: bool,
    scale: f32,
    /// Tamaño en píxeles lógicos.
    size: (f32, f32),
    previous: HWND,
    view: Option<Rc<View>>,
    /// Inicio de sesión de un sitio, encima de su página.
    popup: Option<Rc<View>>,
    creating: bool,
    /// Cambia cada vez que se descarta la vista: distingue avisos de una anterior.
    generation: u32,
    session: Option<Session>,
    stale: Vec<(u32, Session)>,
    /// Página por abrir cuando la vista esté lista, o al volver después de liberarla. Solo en memoria.
    pending: Option<String>,
    url: String,
    /// `url` lista para dibujar. Se calcula al cambiar y no en cada cuadro: puede medir megas.
    shown: Shown,
    error: Option<WebError>,
    notice: Option<&'static str>,
    navigation: u64,
    loading: bool,
    back: bool,
    forward: bool,
    fullscreen: bool,
    /// Recién en pantalla completa: la barra se muestra encima.
    hint: bool,
    suspended: bool,
    editing: bool,
    hover: Option<Button>,
    down: Option<Button>,
    prompts: VecDeque<Prompt>,
    prompt_since: Instant,
    /// Permisos que el usuario ya negó; se olvidan cuando recarga o abre otra dirección.
    denied: Vec<(Permission, String)>,
}
impl State {
    fn style(&self) -> Style {
        self.own.unwrap_or_else(|| Style::of(self.theme))
    }
}
impl State {
    fn set_url(&mut self, url: String) {
        if url != self.url {
            self.shown = address::shown(&url);
            self.url = url;
        }
    }
}

struct App {
    hwnd: HWND,
    bar: Cell<HWND>,
    edit: Cell<HWND>,
    mailbox: Arc<Mailbox>,
    callback: Callback,
    root: PathBuf,
    site: Option<Site>,
    runtime: Option<PathBuf>,
    downloads: Option<PathBuf>,
    destroy_after: Duration,
    s: RefCell<State>,
    events: RefCell<VecDeque<(u32, ViewEvent)>>,
    gfx: RefCell<Option<(Gfx, WindowTarget)>>,
    font: Cell<HFONT>,
    brush: Cell<HBRUSH>,
    born: Instant,
    cleaners: RefCell<Vec<JoinHandle<()>>>,
}

thread_local!(static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) });
fn app() -> Option<Rc<App>> {
    APP.try_with(|a| a.try_borrow().ok()?.clone()).ok()?
}

/// Cuerpo del hilo. Avisa por `ready` cuando la ventana (oculta) existe.
pub fn run(o: Options, callback: Callback, mailbox: Arc<Mailbox>, ready: impl FnOnce(windows::core::Result<()>)) {
    // SAFETY: inicialización y bucle de mensajes propios de este hilo.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let ole = OleInitialize(None);
        match ole.clone().and_then(|()| setup(o, callback, mailbox)) {
            Ok(app) => {
                ready(Ok(()));
                message_loop(&app);
                app.finish();
                let _ = DestroyWindow(app.hwnd);
                APP.with(|a| a.borrow_mut().take());
            }
            Err(e) => ready(Err(e)),
        }
        if ole.is_ok() {
            OleUninitialize();
        }
    }
}

unsafe fn setup(o: Options, callback: Callback, mailbox: Arc<Mailbox>) -> windows::core::Result<Rc<App>> {
    let module: HINSTANCE = GetModuleHandleW(None)?.into();
    let cursor = LoadCursorW(None, IDC_ARROW)?;
    for (name, proc) in [(w!("IsletWeb"), main_proc as unsafe extern "system" fn(_, _, _, _) -> _), (w!("IsletWebBar"), bar_proc)] {
        // Si ya estaba registrada (segundo navegador en el mismo proceso), sirve la misma.
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: module, hCursor: cursor, lpszClassName: name, ..Default::default() });
    }
    let title = HSTRING::from(format!("Islet · {}", o.site.as_ref().map_or("Navegador", |s| &s.name)));
    let hwnd = CreateWindowExW(EX_STYLE, w!("IsletWeb"), &title, STYLE, 0, 0, 420, 620, None, None, Some(module), None)?;
    let corner = DWMWCP_ROUND;
    // En Windows 10 no existe y la ventana queda con esquinas rectas.
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), size_of_val(&corner) as u32);
    let app = Rc::new(App {
        hwnd,
        bar: Cell::default(),
        edit: Cell::default(),
        mailbox,
        callback,
        // La de un sitio es fija y se conserva; `site::folder` la vuelve a comprobar al borrarla.
        root: o.site.as_ref().and_then(|s| site::folder(&o.data_dir, &s.id)).unwrap_or_else(|| o.data_dir.join("web")),
        site: o.site,
        runtime: o.runtime_folder,
        downloads: o.download_folder,
        destroy_after: o.destroy_after,
        s: RefCell::new(State {
            theme: o.theme,
            own: None,
            engine: o.engine,
            offline: o.offline,
            pinned: true,
            visible: false,
            placed: false,
            active: false,
            scale: 1.0,
            size: layout::DEFAULT_SIZE,
            previous: HWND::default(),
            view: None,
            popup: None,
            creating: false,
            generation: 0,
            session: None,
            stale: Vec::new(),
            pending: None,
            url: String::new(),
            shown: Shown::default(),
            error: None,
            notice: None,
            navigation: 0,
            loading: false,
            back: false,
            forward: false,
            fullscreen: false,
            hint: false,
            suspended: false,
            editing: false,
            hover: None,
            down: None,
            prompts: VecDeque::new(),
            prompt_since: Instant::now(),
            denied: Vec::new(),
        }),
        events: RefCell::default(),
        gfx: RefCell::default(),
        font: Cell::default(),
        brush: Cell::default(),
        born: Instant::now(),
        cleaners: RefCell::default(),
    });
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    let children = (|| {
        app.bar.set(CreateWindowExW(WINDOW_EX_STYLE(0), w!("IsletWebBar"), None, WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(hwnd), None, Some(module), None)?);
        let style = WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        app.edit.set(CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), None, style, 0, 0, 10, 10, Some(app.bar.get()), None, Some(module), None)?);
        windows::core::Result::Ok(())
    })();
    if let Err(e) = children {
        APP.with(|a| a.borrow_mut().take());
        let _ = DestroyWindow(hwnd);
        return Err(e);
    }
    app.restyle();
    app.mailbox.hwnd.store(hwnd.0 as isize, Ordering::Release);
    // Restos de una ejecución que se cortó. Fuera de este hilo: puede tardar.
    if app.site.is_none() {
        let root = app.root.clone();
        app.cleaners.borrow_mut().push(std::thread::spawn(move || profile::purge(&root)));
    }
    Ok(app)
}

unsafe fn message_loop(app: &Rc<App>) {
    let mut m = MSG::default();
    // 0 = salir, -1 = error.
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        if (m.message == WM_KEYDOWN || m.message == WM_SYSKEYDOWN) && app.key(m.hwnd, m.wParam.0 as u16) {
            continue;
        }
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

fn low(v: isize) -> i32 {
    v as i16 as i32
}
fn high(v: isize) -> i32 {
    (v >> 16) as i16 as i32
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(app) = app().filter(|a| a.hwnd == h) else { return DefWindowProcW(h, m, w, l) };
    match m {
        WM_COMMANDS => {
            while let Some(c) = app.mailbox.next() {
                app.command(c);
            }
        }
        WM_VIEW => loop {
            let next = app.events.borrow_mut().pop_front();
            let Some((generation, e)) = next else { break };
            app.on_view(generation, e);
        },
        // Bordes izquierdo, derecho e inferior: los invisibles de Windows, para cambiar el tamaño. Arriba, ninguno.
        WM_NCCALCSIZE if w.0 != 0 => {
            let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
            let f = frame(h);
            r.left += f;
            r.right -= f;
            r.bottom -= f;
        }
        // Según la escala, entre el borde de DWM y el área cliente queda un píxel que Windows pinta de blanco.
        WM_NCPAINT => app.paint_frame(),
        WM_NCHITTEST => return LRESULT(app.hit_test(w, l) as isize),
        WM_NCACTIVATE => return DefWindowProcW(h, m, w, LPARAM(-1)),
        WM_GETMINMAXINFO => {
            let (s, f) = (GetDpiForWindow(h) as f32 / 96.0, frame(h));
            let i = &mut *(l.0 as *mut MINMAXINFO);
            i.ptMinTrackSize = POINT { x: (layout::MIN_SIZE.0 * s) as i32 + 2 * f, y: (layout::MIN_SIZE.1 * s) as i32 + f };
        }
        WM_SIZE => app.resized(),
        WM_MOVE => {
            for v in app.views() {
                v.moved();
            }
        }
        WM_DPICHANGED => {
            app.set_scale((w.0 & 0xFFFF) as f32 / 96.0);
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            app.layout();
        }
        WM_DISPLAYCHANGE => app.repaint(),
        WM_ACTIVATE => app.activated(w.0 as u32 & 0xFFFF != WA_INACTIVE),
        WM_SETFOCUS => app.focus_content(),
        WM_TIMER => app.timer(w.0),
        WM_CLOSE => app.close(false),
        WM_ERASEBKGND => {
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            let brush = CreateSolidBrush(colorref(app.style().bg));
            FillRect(HDC(w.0 as _), &r, brush);
            let _ = DeleteObject(brush.into());
            return LRESULT(1);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

unsafe extern "system" fn bar_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(app) = app().filter(|a| a.bar.get() == h) else { return DefWindowProcW(h, m, w, l) };
    match m {
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            app.draw();
        }
        WM_ERASEBKGND => return LRESULT(1),
        // Donde no hay botón, la ventana de abajo decide: arrastrar o cambiar el tamaño.
        WM_NCHITTEST => {
            let mut p = POINT { x: low(l.0), y: high(l.0) };
            let _ = ScreenToClient(h, &mut p);
            return LRESULT(if app.button_at(p.x, p.y).is_some() { HTCLIENT as isize } else { HTTRANSPARENT as isize });
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            app.set_hover(app.button_at(low(l.0), high(l.0)));
        }
        WM_MOUSELEAVE => app.set_hover(None),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let b = app.button_at(low(l.0), high(l.0));
            app.s.borrow_mut().down = b;
            SetCapture(h);
            app.repaint();
        }
        WM_LBUTTONUP => {
            let b = app.button_at(low(l.0), high(l.0));
            let down = app.s.borrow_mut().down.take();
            let _ = ReleaseCapture();
            app.repaint();
            if let Some(b) = b.filter(|_| b == down) {
                app.press(b);
            }
        }
        WM_CAPTURECHANGED => {
            app.s.borrow_mut().down = None;
            app.repaint();
        }
        WM_COMMAND if (w.0 >> 16) as u32 == EN_KILLFOCUS && HWND(l.0 as _) == app.edit.get() => {
            // Al ir a otra ventana (por ejemplo, a copiar algo) se conserva lo escrito.
            if app.s.borrow().active {
                app.end_edit();
            }
        }
        WM_CTLCOLOREDIT => {
            let s = app.style();
            SetTextColor(HDC(w.0 as _), colorref(s.text));
            SetBkColor(HDC(w.0 as _), colorref(s.field));
            return LRESULT(app.brush.get().0 as isize);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

fn colorref(c: Color) -> COLORREF {
    let [r, g, b] = paint::rgb(c);
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}
/// Grosor del borde invisible, en píxeles físicos.
fn frame(h: HWND) -> i32 {
    // SAFETY: consultas simples.
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}
fn animations_on() -> bool {
    let mut on = BOOL(1);
    // SAFETY: Windows escribe un BOOL.
    let r = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    r.is_err() || on.as_bool()
}
/// Abre en el navegador predeterminado. Solo http y https: nada de ejecutar archivos ni otros protocolos.
fn open_external(url: &str) {
    if address::is_web(url) {
        // SAFETY: los textos viven durante la llamada.
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    }
}

// SAFETY de todo el bloque: ventanas y objetos propios, usados solo en su hilo. Nunca se llama a Windows ni a WebView2
// con `s` prestado: ambos pueden volver a entrar en `main_proc`.
impl App {
    fn view(&self) -> Option<Rc<View>> {
        self.s.borrow().view.clone()
    }
    /// La que se ve y recibe las órdenes: la emergente, si hay.
    fn top(&self) -> Option<Rc<View>> {
        let s = self.s.borrow();
        s.popup.clone().or_else(|| s.view.clone())
    }
    fn views(&self) -> Vec<Rc<View>> {
        let s = self.s.borrow();
        s.view.iter().chain(&s.popup).cloned().collect()
    }
    fn downloading(&self) -> u32 {
        self.views().iter().map(|v| v.downloads()).sum()
    }
    fn notify(&self, text: &'static str) {
        self.s.borrow_mut().notice = Some(text);
        self.repaint();
    }
    fn style(&self) -> Style {
        self.s.borrow().style()
    }
    fn emit(&self, e: WebEvent) {
        (self.callback)(e)
    }
    fn repaint(&self) {
        let _ = unsafe { InvalidateRect(Some(self.bar.get()), None, false) };
    }
    fn set_timer(&self, id: usize, after: Duration) {
        unsafe { SetTimer(Some(self.hwnd), id, after.as_millis().clamp(10, i32::MAX as u128) as u32, None) };
    }
    fn stop_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.hwnd), id) };
    }

    fn command(&self, c: Command) {
        match c {
            Command::Show { island, input } => self.show(island, input),
            Command::Toggle(island) => {
                // Sin fijar puede estar tapada por otra ventana: entonces se trae al frente.
                let on_view = {
                    let s = self.s.borrow();
                    s.visible && (s.pinned || s.active)
                };
                if on_view { self.hide() } else { self.show(island, None) }
            }
            Command::Hide => self.hide(),
            Command::Close => self.close(false),
            Command::SetEngine(e) => self.s.borrow_mut().engine = e,
            c @ (Command::SetTheme(_) | Command::SetStyle(_)) => {
                match c {
                    Command::SetTheme(t) => self.s.borrow_mut().theme = t,
                    Command::SetStyle(o) => self.s.borrow_mut().own = o,
                    _ => {}
                }
                self.restyle();
                if let Some(v) = self.view() {
                    v.set_dark(self.style().dark);
                }
            }
            Command::SetOffline(on) => {
                self.s.borrow_mut().offline = on;
                if on {
                    self.close(true);
                }
            }
            Command::Probe(f) => {
                let s = self.s.borrow();
                let p = Probe {
                    hwnd: self.hwnd.0 as isize,
                    visible: s.visible,
                    url: s.url.clone(),
                    loading: s.loading,
                    has_page: s.view.is_some(),
                    suspended: s.suspended,
                    editing: s.editing,
                    session: s.session.as_ref().map(|x| x.dir.clone()),
                    drawing: self.gfx.borrow().is_some(),
                    can_go_back: s.back,
                    fullscreen: s.fullscreen,
                    prompt: !s.prompts.is_empty(),
                    downloads: s.view.iter().chain(&s.popup).map(|v| v.downloads()).sum(),
                    popup: s.popup.is_some(),
                    notice: s.notice,
                    browser: s.view.as_ref().map(|v| v.browser),
                };
                drop(s);
                f(p);
            }
            Command::Capture(path, f) => match self.top() {
                Some(v) => v.capture(&path, f),
                None => f(false),
            },
            Command::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    // --- Mostrar, ocultar y cerrar ---

    fn show(&self, island: ScreenRect, input: Option<String>) {
        if self.s.borrow().offline {
            return self.emit(WebEvent::Offline);
        }
        let was_visible = self.s.borrow().visible;
        unsafe {
            let front = GetForegroundWindow();
            if front != self.hwnd {
                self.s.borrow_mut().previous = front;
            }
            if !self.s.borrow().placed {
                self.place(island);
            }
            self.s.borrow_mut().visible = true;
            self.stop_timer(TIMER_DESTROY);
            self.stop_timer(TIMER_SUSPEND);
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let after = if self.s.borrow().pinned { HWND_TOPMOST } else { HWND_TOP };
            let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            // Windows solo lo concede si el clic fue en Islet, que es el caso normal.
            let _ = SetForegroundWindow(self.hwnd);
        }
        if let Some(v) = self.top() {
            v.set_visible(true);
        }
        self.s.borrow_mut().suspended = false;
        self.layout();
        if !was_visible {
            if self.s.borrow().loading {
                self.spin();
            }
            self.emit(WebEvent::Shown);
        }
        let resume = self.s.borrow_mut().pending.take();
        let input = match &self.site {
            // Un sitio siempre abre el suyo; no hay nada que escribir.
            Some(x) => {
                let empty = self.s.borrow().view.is_none() && !self.s.borrow().creating && self.s.borrow().error.is_none();
                if resume.is_none() && empty {
                    self.go(x.url.clone());
                }
                None
            }
            None => input,
        };
        match input {
            Some(i) => self.navigate(&i),
            None => {
                if let Some(u) = resume {
                    self.go(u);
                }
            }
        }
        let empty = self.s.borrow().view.is_none() && !self.s.borrow().creating;
        if empty { self.start_edit() } else { self.focus_content() }
    }

    fn place(&self, i: ScreenRect) {
        unsafe {
            let monitor = MonitorFromRect(&RECT { left: i.left, top: i.top, right: i.right, bottom: i.bottom }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            let w = info.rcWork;
            let (scale, size) = (dx as f32 / 96.0, self.s.borrow().size);
            let r = layout::place(i, ScreenRect::new(w.left, w.top, w.right, w.bottom), size, scale);
            // Primero se lleva al monitor: el borde invisible depende de su escala.
            let _ = SetWindowPos(self.hwnd, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let f = frame(self.hwnd);
            let _ = SetWindowPos(self.hwnd, None, r.left - f, r.top, r.width() + 2 * f, r.height() + f, SWP_NOZORDER | SWP_NOACTIVATE);
            self.set_scale(scale);
        }
        self.s.borrow_mut().placed = true;
    }

    /// Oculta la ventana y devuelve el foco a donde estaba.
    fn vanish(&self) {
        let (was, previous) = {
            let mut s = self.s.borrow_mut();
            (std::mem::replace(&mut s.visible, false), std::mem::take(&mut s.previous))
        };
        if was {
            unsafe {
                let mine = GetForegroundWindow() == self.hwnd;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                if mine && IsWindow(Some(previous)).as_bool() {
                    let _ = SetForegroundWindow(previous);
                }
            }
        }
        self.end_edit();
        self.stop_timer(TIMER_SPIN);
    }

    fn hide(&self) {
        if !self.s.borrow().visible {
            return;
        }
        self.drop_prompts(true);
        self.vanish();
        self.sleep();
        self.emit(WebEvent::Hidden);
    }
    /// Oculta: congela la página y programa liberarla.
    fn sleep(&self) {
        for v in self.views() {
            v.set_visible(false);
        }
        if let Some(v) = self.view() {
            v.suspend(&self.sink());
        }
        self.set_timer(TIMER_DESTROY, self.destroy_after);
    }

    /// Cierra y borra todo. Con una descarga en curso pregunta antes, salvo `force`.
    fn close(&self, force: bool) {
        if self.downloading() > 0 && !force {
            // Oculta también pregunta: hay que mostrarla. Ya tiene posición, así que la isla no cuenta.
            if !self.s.borrow().visible {
                self.show(ScreenRect::default(), None);
            }
            if !self.s.borrow().prompts.iter().any(|p| matches!(p, Prompt::Download)) {
                self.push_prompt(Prompt::Download);
            }
            return;
        }
        let open = {
            let s = self.s.borrow();
            s.visible || s.view.is_some() || s.creating || s.pending.is_some()
        };
        self.stop_timer(TIMER_DESTROY);
        self.vanish();
        self.discard();
        {
            let mut s = self.s.borrow_mut();
            s.pending = None;
            s.error = None;
            s.notice = None;
            s.placed = false;
        }
        let _ = unsafe { SetWindowTextW(self.edit.get(), None) };
        self.gfx.borrow_mut().take();
        if open {
            self.emit(WebEvent::Closed);
        }
    }

    /// Termina la sesión del navegador y borra su carpeta en otro hilo.
    fn discard(&self) {
        self.drop_prompts(true);
        let (views, session) = {
            let mut s = self.s.borrow_mut();
            let (old, creating) = (s.generation, std::mem::take(&mut s.creating));
            s.generation = old.wrapping_add(1);
            s.loading = false;
            s.back = false;
            s.forward = false;
            s.fullscreen = false;
            s.hint = false;
            s.suspended = false;
            s.set_url(String::new());
            s.denied.clear();
            let mut session = s.session.take();
            if creating {
                // Aún está arrancando: se limpia cuando WebView2 conteste.
                s.stale.extend(session.take().map(|x| (old, x)));
            }
            ((s.popup.take(), s.view.take()), session)
        };
        self.stop_timer(TIMER_SPIN);
        self.stop_timer(TIMER_SUSPEND);
        self.stop_timer(TIMER_START);
        self.stop_timer(TIMER_HINT);
        drop(views);
        self.clean(session);
    }
    fn clean(&self, session: Option<Session>) {
        let Some(s) = session else { return };
        let browser = s.browser.borrow_mut().take();
        let mut c = self.cleaners.borrow_mut();
        c.retain(|t| !t.is_finished());
        let keep = self.site.is_some();
        c.push(std::thread::spawn(move || {
            if keep {
                // Las cookies se escriben al cerrar: al salir de Islet hay que darle tiempo.
                if let Some(p) = browser {
                    p.wait(FINISH_LIMIT);
                }
            } else {
                profile::remove_session(&s.dir, browser);
            }
        }));
    }
    /// Al salir de Islet: cierra y espera un poco a que se borre la carpeta; lo que falte se recoge al arrancar.
    fn finish(&self) {
        self.s.borrow_mut().visible = false;
        self.discard();
        self.gfx.borrow_mut().take();
        // Si WebView2 aún arrancaba, su respuesta llega por el bucle de mensajes: sin atenderla quedarían vivos el
        // proceso (para siempre) y la carpeta. Lo normal es menos de un segundo; con la PC muy cargada, varios.
        let until = Instant::now() + FINISH_LIMIT;
        while Instant::now() < until && (!self.s.borrow().stale.is_empty() || self.cleaners.borrow().iter().any(|t| !t.is_finished())) {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
            }
        }
        unsafe {
            let _ = DeleteObject(self.font.take().into());
            let _ = DeleteObject(self.brush.take().into());
        }
    }

    // --- Navegar ---

    fn navigate(&self, input: &str) {
        let engine = self.s.borrow().engine;
        match address::resolve(input, engine) {
            Address::Url(u) | Address::Search(u) => self.go(u),
            Address::Blocked => {
                self.s.borrow_mut().notice = Some("Aquí solo se abren páginas web");
                self.repaint();
            }
            Address::Empty => {}
        }
    }
    /// Abre una dirección que pidió el usuario: se muestra ya; al llegar la página manda la dirección real.
    fn go(&self, url: String) {
        {
            let mut s = self.s.borrow_mut();
            if s.offline || !address::is_allowed(&url) {
                return;
            }
            s.error = None;
            s.set_url(url.clone());
            s.denied.clear();
        }
        self.load(url);
    }
    /// Abre sin tocar la dirección mostrada. Para lo que pide una página: si no, podría lucir la dirección de otro
    /// sitio mientras ella sigue a la vista.
    fn load(&self, url: String) {
        {
            let mut s = self.s.borrow_mut();
            if s.offline || !address::is_allowed(&url) {
                return;
            }
            s.notice = None;
        }
        match self.view() {
            Some(v) => v.navigate(&url),
            None => {
                self.s.borrow_mut().pending = Some(url);
                self.open_view();
            }
        }
        self.layout();
    }
    fn open_view(&self) {
        let style = self.style();
        let dir = if self.site.is_some() { self.root.clone() } else { profile::session_dir(&self.root) };
        let session = Session { dir, browser: Rc::default() };
        let (dir, browser) = (session.dir.clone(), session.browser.clone());
        {
            let mut s = self.s.borrow_mut();
            if s.creating || s.view.is_some() {
                return;
            }
            s.creating = true;
            s.loading = true;
            s.session = Some(session);
        }
        self.spin();
        self.set_timer(TIMER_START, START_LIMIT);
        let o = ViewOptions {
            data: dir,
            runtime: self.runtime.clone(),
            downloads: self.downloads.clone(),
            dark: style.dark,
            site: self.site.clone(),
            on_browser: Rc::new(move |pid| *browser.borrow_mut() = Process::open(pid)),
        };
        if !profile::fits(&o.data) || std::fs::create_dir_all(&self.root).is_err() {
            return self.sink()(ViewEvent::Failed(WebError::DataFolder));
        }
        view::create(self.hwnd, o, self.sink());
    }
    /// Encola los avisos de la vista actual y despierta la ventana.
    fn sink(&self) -> ViewSink {
        let (generation, hwnd) = (self.s.borrow().generation, self.hwnd);
        Rc::new(move |e| {
            if let Some(app) = app() {
                app.events.borrow_mut().push_back((generation, e));
                let _ = unsafe { PostMessageW(Some(hwnd), WM_VIEW, WPARAM(0), LPARAM(0)) };
            }
        })
    }

    fn on_view(&self, generation: u32, e: ViewEvent) {
        if generation != self.s.borrow().generation {
            if matches!(e, ViewEvent::Ready(_) | ViewEvent::Failed(_)) {
                drop(e);
                let mut s = self.s.borrow_mut();
                let old = s.stale.iter().position(|(g, _)| *g == generation).map(|i| s.stale.remove(i).1);
                drop(s);
                self.clean(old);
            }
            return;
        }
        match e {
            ViewEvent::Ready(v) => {
                let (visible, pending) = {
                    let mut s = self.s.borrow_mut();
                    s.creating = false;
                    s.view = Some(v.clone());
                    (s.visible, s.pending.take())
                };
                self.stop_timer(TIMER_START);
                self.layout();
                v.set_visible(visible);
                if let Some(u) = pending {
                    v.navigate(&u);
                }
                if !visible {
                    self.sleep();
                } else if !self.s.borrow().editing {
                    self.focus_content();
                }
            }
            ViewEvent::Failed(e) => {
                // Ya no está en marcha: la carpeta se puede limpiar enseguida.
                self.s.borrow_mut().creating = false;
                self.start_failed(e);
            }
            ViewEvent::Started(id) => {
                {
                    let mut s = self.s.borrow_mut();
                    s.navigation = id;
                    s.loading = true;
                    s.notice = None;
                }
                // Un permiso pedido por la página anterior ya no tiene sentido. Lo de la descarga sí: lo preguntó el usuario.
                self.drop_prompts(false);
                self.spin();
            }
            ViewEvent::Finished(id) => {
                let last = self.s.borrow().navigation == id;
                if last {
                    self.s.borrow_mut().loading = false;
                    self.stop_timer(TIMER_SPIN);
                }
                self.refresh();
            }
            ViewEvent::Changed => self.refresh(),
            ViewEvent::Open(u) => self.load(u),
            ViewEvent::Key(k) => self.shortcut(k),
            ViewEvent::FocusOut => self.start_edit(),
            ViewEvent::Permission(a) => {
                let ask = {
                    let s = self.s.borrow();
                    s.visible && s.prompts.len() < MAX_PROMPTS && !s.denied.iter().any(|(k, o)| *k == a.kind && *o == a.origin)
                };
                // Si no se pregunta, al soltarlo queda negado.
                if ask {
                    self.push_prompt(Prompt::Permission(a));
                }
            }
            ViewEvent::Crashed => {
                let url = self.s.borrow().url.clone();
                self.discard();
                {
                    let mut s = self.s.borrow_mut();
                    s.error = Some(WebError::Crashed);
                    s.pending = Some(url.clone());
                    s.set_url(url);
                }
                self.layout();
                self.emit(WebEvent::Failed(WebError::Crashed));
            }
            ViewEvent::Popup(v) => {
                let visible = {
                    let mut s = self.s.borrow_mut();
                    s.popup = Some(v.clone());
                    s.visible
                };
                self.layout();
                v.set_visible(visible);
                // Debajo sigue viva y recibe la respuesta, pero no se ve: así no compiten por quedar encima.
                if let Some(page) = self.view() {
                    page.set_visible(false);
                }
                self.refresh();
                self.focus_content();
            }
            ViewEvent::PopupClosed => self.close_popup(),
            ViewEvent::Outside(url, asked) => {
                if asked && url.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
                    open_external(&url);
                } else {
                    self.notify("Se bloqueó una página de otro sitio");
                }
            }
            ViewEvent::NoDownload => self.notify("No se descargan programas aquí"),
            ViewEvent::Suspended(ok) => {
                let hidden = !self.s.borrow().visible;
                self.s.borrow_mut().suspended = ok && hidden;
                if !ok && hidden {
                    self.set_timer(TIMER_SUSPEND, Duration::from_secs(5));
                }
            }
        }
    }
    fn close_popup(&self) {
        let popup = {
            let mut s = self.s.borrow_mut();
            s.loading = false;
            s.popup.take()
        };
        if popup.is_some() {
            drop(popup);
            let visible = self.s.borrow().visible;
            if let Some(page) = self.view() {
                page.set_visible(visible);
            }
            self.drop_prompts(false);
            self.stop_timer(TIMER_SPIN);
            self.refresh();
            self.focus_content();
        }
    }
    fn start_failed(&self, e: WebError) {
        let url = self.s.borrow().pending.clone();
        self.discard();
        {
            let mut s = self.s.borrow_mut();
            s.error = Some(e);
            s.set_url(url.unwrap_or_default());
        }
        self.layout();
        self.emit(WebEvent::Failed(e));
    }
    fn refresh(&self) {
        let Some(v) = self.top() else { return };
        // En una emergente, «atrás» sin historial la cierra.
        let popup = self.s.borrow().popup.is_some();
        let (url, back, forward, full) = (v.url(), popup || v.can_go_back(), v.can_go_forward(), v.is_fullscreen());
        let relayout = {
            let mut s = self.s.borrow_mut();
            s.set_url(url);
            (s.back, s.forward) = (back, forward);
            let changed = std::mem::replace(&mut s.fullscreen, full) != full;
            if changed {
                s.hint = full;
            }
            changed
        };
        if relayout {
            if full { self.set_timer(TIMER_HINT, HINT) } else { self.stop_timer(TIMER_HINT) }
            self.layout();
        } else {
            self.repaint();
        }
    }
    fn spin(&self) {
        if animations_on() && self.s.borrow().visible {
            self.set_timer(TIMER_SPIN, Duration::from_millis(33));
        }
        self.repaint();
    }

    fn timer(&self, id: usize) {
        match id {
            TIMER_SPIN => self.repaint(),
            TIMER_PROMPT => self.answer(false),
            TIMER_HINT => {
                self.stop_timer(TIMER_HINT);
                self.s.borrow_mut().hint = false;
                self.layout();
            }
            TIMER_START => {
                self.stop_timer(TIMER_START);
                // `creating` sigue puesto: si WebView2 contesta tarde, entonces se limpia.
                if self.s.borrow().creating {
                    self.start_failed(WebError::Start(HRESULT::from(ERROR_TIMEOUT).0));
                }
            }
            TIMER_SUSPEND => {
                self.stop_timer(TIMER_SUSPEND);
                let hidden = !self.s.borrow().visible;
                if let Some(v) = self.view().filter(|_| hidden) {
                    v.suspend(&self.sink());
                }
            }
            TIMER_DESTROY => {
                // Una descarga en curso se deja terminar; se vuelve a mirar en otro plazo igual.
                if self.downloading() > 0 {
                    return;
                }
                self.stop_timer(TIMER_DESTROY);
                let had = self.view().is_some();
                let url = {
                    let s = self.s.borrow();
                    if had { Some(s.url.clone()).filter(|u| address::is_web(u)) } else { s.pending.clone() }
                };
                self.discard();
                self.s.borrow_mut().pending = url;
                self.gfx.borrow_mut().take();
                if had {
                    self.emit(WebEvent::Unloaded);
                }
            }
            _ => {}
        }
    }

    // --- Avisos ---

    fn push_prompt(&self, p: Prompt) {
        let first = {
            let mut s = self.s.borrow_mut();
            s.prompts.push_back(p);
            s.prompts.len() == 1
        };
        if first {
            self.next_prompt();
        }
    }
    fn next_prompt(&self) {
        let any = {
            let mut s = self.s.borrow_mut();
            s.prompt_since = Instant::now();
            !s.prompts.is_empty()
        };
        if any { self.set_timer(TIMER_PROMPT, PROMPT_LIMIT) } else { self.stop_timer(TIMER_PROMPT) }
        self.layout();
    }
    fn answer(&self, allow: bool) {
        let p = self.s.borrow_mut().prompts.pop_front();
        match p {
            Some(Prompt::Permission(a)) => {
                if !allow {
                    self.s.borrow_mut().denied.push((a.kind, a.origin.clone()));
                }
                a.answer(allow);
            }
            Some(Prompt::Download) if allow => return self.close(true),
            Some(Prompt::Download) => {}
            None => return,
        }
        self.next_prompt();
    }
    /// Niega los permisos pendientes; con `all`, retira también el aviso de descarga.
    fn drop_prompts(&self, all: bool) {
        let gone = {
            let mut s = self.s.borrow_mut();
            let (keep, gone): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut s.prompts).into_iter().partition(|p| !all && matches!(p, Prompt::Download));
            s.prompts = keep;
            gone
        };
        if !gone.is_empty() {
            drop(gone);
            self.next_prompt();
        }
    }

    // --- Entrada ---

    fn press(&self, b: Button) {
        match b {
            Button::Back => self.shortcut(Shortcut::Back),
            Button::Forward => self.shortcut(Shortcut::Forward),
            Button::Reload => {
                let loading = self.s.borrow().loading;
                match self.top() {
                    Some(v) if loading => v.stop(),
                    _ => self.shortcut(Shortcut::Reload),
                }
            }
            Button::Address => self.start_edit(),
            Button::External => {
                let url = self.s.borrow().url.clone();
                open_external(&url);
            }
            Button::Pin => {
                let pinned = {
                    let mut s = self.s.borrow_mut();
                    s.pinned = !s.pinned;
                    s.pinned
                };
                let after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let _ = unsafe { SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                self.repaint();
            }
            Button::Close => self.close(false),
            Button::Choice(n) => {
                let (prompt, fresh, error) = {
                    let s = self.s.borrow();
                    (!s.prompts.is_empty(), s.prompt_since.elapsed() < PROMPT_GUARD, s.error)
                };
                if prompt {
                    if !fresh {
                        self.answer(n == 1);
                    }
                } else if let Some(WebError::RuntimeMissing | WebError::RuntimeOutdated) = error {
                    open_external(RUNTIME_PAGE);
                } else if error.is_some() {
                    self.retry();
                }
            }
        }
    }
    fn retry(&self) {
        let url = self.s.borrow().url.clone();
        if url.is_empty() {
            self.s.borrow_mut().error = None;
            self.layout();
        } else {
            self.go(url);
        }
    }
    fn shortcut(&self, k: Shortcut) {
        let view = self.top();
        let popup = self.s.borrow().popup.is_some();
        match k {
            Shortcut::FocusAddress => self.start_edit(),
            Shortcut::Back => match view {
                Some(v) if popup && !v.can_go_back() => self.close_popup(),
                Some(v) => v.back(),
                None => {}
            },
            Shortcut::Forward => {
                if let Some(v) = view {
                    v.forward();
                }
            }
            Shortcut::Reload => match view {
                Some(v) => {
                    self.s.borrow_mut().denied.clear();
                    v.reload();
                }
                None if self.s.borrow().error.is_some() => self.retry(),
                None => {}
            },
            Shortcut::Escape => {
                let prompt = !self.s.borrow().prompts.is_empty();
                match () {
                    () if prompt => self.answer(false),
                    () if popup => self.close_popup(),
                    // La sesión de un sitio sigue: se aparta, no se cierra.
                    () if self.site.is_some() => self.hide(),
                    () => self.close(false),
                }
            }
            Shortcut::Close if popup => self.close_popup(),
            Shortcut::Close => self.close(false),
        }
    }
    /// Tecla en nuestras ventanas (las de la página llegan como `ViewEvent::Key`). true = consumida.
    fn key(&self, h: HWND, vk: u16) -> bool {
        if h == self.edit.get() {
            let page = self.s.borrow().view.is_some();
            match VIRTUAL_KEY(vk) {
                VK_RETURN => {
                    let mut buf = vec![0u16; unsafe { GetWindowTextLengthW(h) }.max(0) as usize + 1];
                    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
                    let text = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
                    if !text.trim().is_empty() {
                        self.end_edit();
                        self.navigate(&text);
                        self.focus_content();
                    }
                    return true;
                }
                // El primer Esc deja de escribir; el siguiente cierra.
                VK_ESCAPE if page => {
                    self.end_edit();
                    self.focus_content();
                    return true;
                }
                VK_TAB => {
                    if page {
                        self.end_edit();
                        self.focus_content();
                    }
                    return true;
                }
                _ => {}
            }
        } else if h != self.hwnd && h != self.bar.get() {
            return false;
        }
        match view::pressed(vk) {
            Some(k) => {
                self.shortcut(k);
                true
            }
            None => false,
        }
    }
    fn start_edit(&self) {
        if self.site.is_some() {
            // Aquí la dirección no se escribe: el foco vuelve a la página.
            return self.focus_content();
        }
        let url = {
            let mut s = self.s.borrow_mut();
            if s.fullscreen {
                return;
            }
            s.notice = None;
            let already = std::mem::replace(&mut s.editing, true);
            (!already).then(|| if s.url == address::BLANK { String::new() } else { s.url.clone() })
        };
        let e = self.edit.get();
        unsafe {
            if let Some(u) = url {
                let _ = SetWindowTextW(e, &HSTRING::from(u));
            }
            self.layout();
            let _ = ShowWindow(e, SW_SHOWNOACTIVATE);
            let _ = SetFocus(Some(e));
            SendMessageW(e, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
    fn end_edit(&self) {
        if std::mem::replace(&mut self.s.borrow_mut().editing, false) {
            let _ = unsafe { ShowWindow(self.edit.get(), SW_HIDE) };
            self.repaint();
        }
    }
    fn activated(&self, on: bool) {
        self.s.borrow_mut().active = on;
        if on {
            self.focus_content();
        }
    }
    fn focus_content(&self) {
        let (visible, editing) = {
            let s = self.s.borrow();
            (s.visible && s.active, s.editing)
        };
        if !visible {
            return;
        }
        match self.top() {
            _ if editing => {
                let _ = unsafe { SetFocus(Some(self.edit.get())) };
            }
            Some(v) => v.focus(),
            None => {
                if unsafe { GetFocus() } != self.hwnd {
                    let _ = unsafe { SetFocus(Some(self.hwnd)) };
                }
            }
        }
    }
    fn set_hover(&self, b: Option<Button>) {
        if std::mem::replace(&mut self.s.borrow_mut().hover, b) != b {
            self.repaint();
        }
    }

    // --- Distribución y dibujo ---

    fn client(&self) -> (i32, i32) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        (r.right, r.bottom)
    }
    fn has_panel(&self) -> bool {
        self.s.borrow().view.is_none()
    }
    fn zones(&self) -> (Bar, f32, f32) {
        let (w, h) = self.client();
        let s = self.s.borrow();
        let (w, h) = (w as f32 / s.scale, h as f32 / s.scale);
        (layout::bar(w, !s.prompts.is_empty()), w, h)
    }
    /// `x`, `y` en píxeles físicos dentro de la barra.
    fn button_at(&self, x: i32, y: i32) -> Option<Button> {
        let scale = self.s.borrow().scale;
        let (x, y) = (x as f32 / scale, y as f32 / scale);
        let (bar, w, h) = self.zones();
        bar.hit(x, y).filter(|b| *b != Button::Address || self.site.is_none()).or_else(|| (self.panel().is_some_and(|p| p.button.is_some()) && layout::panel_button(w, h).contains(x, y)).then_some(Button::Choice(0)))
    }
    fn hit_test(&self, w: WPARAM, l: LPARAM) -> u32 {
        let r = unsafe { DefWindowProcW(self.hwnd, WM_NCHITTEST, w, l) }.0 as u32;
        let mut p = POINT { x: low(l.0), y: high(l.0) };
        let _ = unsafe { ScreenToClient(self.hwnd, &mut p) };
        let (width, _) = self.client();
        let s = self.s.borrow();
        let (x, y) = (p.x as f32, p.y as f32 / s.scale);
        if !(0.0..layout::bar_height(!s.prompts.is_empty())).contains(&y) || s.fullscreen {
            return r;
        }
        let corner = 10.0 * s.scale;
        match (y < layout::RESIZE, x < corner, x > width as f32 - corner) {
            (true, true, _) => HTTOPLEFT,
            (true, _, true) => HTTOPRIGHT,
            (true, ..) => HTTOP,
            _ if r == HTCLIENT => HTCAPTION,
            _ => r,
        }
    }
    fn set_scale(&self, scale: f32) {
        self.s.borrow_mut().scale = scale;
        let font = unsafe {
            // Negativo = alto de la letra, no de la línea.
            CreateFontW(-(13.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"))
        };
        unsafe {
            SendMessageW(self.edit.get(), WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            let _ = DeleteObject(self.font.replace(font).into());
        }
    }
    /// Colores nuevos.
    fn restyle(&self) {
        let st = self.style();
        let border = colorref(st.bg.mix(st.text, 0.16));
        unsafe {
            // Borde de 1 px discreto; en Windows 10 no existe y se ignora.
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_BORDER_COLOR, (&raw const border).cast(), size_of_val(&border) as u32);
            let new = CreateSolidBrush(colorref(st.field));
            let _ = DeleteObject(self.brush.replace(new).into());
            let _ = InvalidateRect(Some(self.edit.get()), None, true);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
            self.paint_frame();
        }
        self.repaint();
    }
    fn paint_frame(&self) {
        let (bg, f, (w, h)) = (colorref(self.style().bg), frame(self.hwnd), self.client());
        unsafe {
            let dc = GetWindowDC(Some(self.hwnd));
            ExcludeClipRect(dc, f, 0, f + w, h);
            let brush = CreateSolidBrush(bg);
            FillRect(dc, &RECT { left: 0, top: 0, right: w + 2 * f, bottom: h + f }, brush);
            let _ = DeleteObject(brush.into());
            ReleaseDC(Some(self.hwnd), dc);
        }
    }
    fn resized(&self) {
        let (w, h) = self.client();
        {
            let mut s = self.s.borrow_mut();
            if s.placed && w > 0 && h > 0 {
                s.size = (w as f32 / s.scale, h as f32 / s.scale);
            }
        }
        self.layout();
    }
    fn layout(&self) {
        let (w, h) = self.client();
        if w <= 0 || h <= 0 {
            return;
        }
        let (scale, prompt, full, hint) = {
            let s = self.s.borrow();
            (s.scale, !s.prompts.is_empty(), s.fullscreen, s.hint)
        };
        let bar_h = ((layout::bar_height(prompt) * scale).round() as i32).min(h);
        let page_top = if full { 0 } else { bar_h };
        let bar_h = if self.has_panel() { h } else { bar_h };
        // En pantalla completa solo aparece, sobre la página, para avisar de algo.
        let show_bar = !full || prompt || hint;
        let e = self.zones().0.edit;
        let px = |v: f32| (v * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(self.edit.get(), None, px(e.x), px(e.y), px(e.w), px(e.bottom()) - px(e.y), SWP_NOZORDER | SWP_NOACTIVATE);
            // La barra va encima para que un aviso nunca quede tapado por la página.
            let _ = SetWindowPos(self.bar.get(), Some(HWND_TOP), 0, 0, w, bar_h.max(1), SWP_NOACTIVATE | if show_bar { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW });
        }
        for v in self.views() {
            v.set_bounds(RECT { left: 0, top: page_top, right: w, bottom: h });
        }
        self.repaint();
    }

    fn panel(&self) -> Option<Panel> {
        let s = self.s.borrow();
        if s.view.is_some() {
            return None;
        }
        Some(panel_for(s.creating, s.error, self.site.as_ref().map(|x| x.name.as_str())))
    }
    fn prompt(&self) -> Option<PromptText> {
        Some(match self.s.borrow().prompts.front()? {
            Prompt::Permission(a) => permission_text(a.kind, &a.origin),
            Prompt::Download => PromptText { icon: Icon::ArrowDown, title: "Hay una descarga en curso".into(), detail: "Si cierras ahora, se cancela.", deny: "Seguir", allow: "Cerrar" },
        })
    }
    fn draw(&self) {
        if !self.s.borrow().visible {
            return;
        }
        let (panel, prompt, edit) = (self.panel(), self.prompt(), self.zones().0.edit);
        let mut size = RECT::default();
        let _ = unsafe { GetClientRect(self.bar.get(), &mut size) };
        let (w, h) = (size.right.max(1) as u32, size.bottom.max(1) as u32);
        let (chrome, scale) = {
            let s = self.s.borrow();
            let snap = |v: f32| (v * s.scale).round() / s.scale;
            let hole = Rect::new(snap(edit.x), snap(edit.y), snap(edit.right()) - snap(edit.x), snap(edit.bottom()) - snap(edit.y));
            let phase = animations_on().then(|| (self.born.elapsed().as_secs_f32() / 1.1).fract());
            let chrome = Chrome {
                style: s.style(),
                shown: s.shown.clone(),
                site: self.site.is_some(),
                notice: s.notice.or(s.hint.then_some("Pantalla completa: Esc para salir")),
                editing: s.editing.then_some(hole),
                back: s.back,
                forward: s.forward,
                external: !s.shown.host.is_empty(),
                loading: s.loading,
                phase,
                pinned: s.pinned,
                hover: s.hover,
                down: s.down,
                prompt,
                panel,
            };
            (chrome, s.scale)
        };
        let mut slot = self.gfx.borrow_mut();
        if slot.is_none() {
            *slot = Gfx::new().and_then(|g| g.window_target(self.bar.get(), w, h).map(|t| (g, t))).ok();
        }
        if let Some((_, t)) = slot.as_mut() {
            let ok = t.resize(w, h).and_then(|()| t.draw(scale, |c| paint::paint(c, &chrome)));
            if ok.is_err() {
                // Se rehace en el siguiente cuadro.
                *slot = None;
            }
        }
    }
}

pub fn permission_text(kind: Permission, origin: &str) -> PromptText {
    let icon = match kind {
        Permission::Microphone => Icon::Mic,
        Permission::Camera => Icon::Camera,
        Permission::Location => Icon::Search,
        Permission::Clipboard => Icon::Clipboard,
        Permission::ManyDownloads => Icon::ArrowDown,
    };
    PromptText { icon, title: origin.into(), detail: kind.describe(), deny: "Bloquear", allow: "Permitir" }
}
pub fn panel_for(creating: bool, error: Option<WebError>, site: Option<&str>) -> Panel {
    let e = |icon, title: &str, detail: String, button| Panel { icon, title: title.into(), detail, button };
    match error {
        _ if creating && site.is_some() => e(Icon::Search, &format!("Abriendo {}…", site.unwrap_or_default()), "La primera página tarda un poco más.".into(), None),
        _ if creating => e(Icon::Search, "Abriendo…", "La primera página tarda un poco más.".into(), None),
        None => e(Icon::Search, "¿Qué buscas?", "No guarda historial ni contraseñas, y al cerrar borra la sesión. Tus descargas se quedan. Los sitios sí ven tu visita.".into(), None),
        Some(WebError::RuntimeMissing) => e(Icon::Down, "Falta un componente de Windows", "El navegador necesita Microsoft Edge WebView2 Runtime. Es gratis; instálalo y vuelve a abrir esta ventana.".into(), Some("Ver cómo instalarlo")),
        Some(WebError::RuntimeOutdated) => e(Icon::Down, "WebView2 es muy antiguo", "Esta versión no permite navegar en privado. Actualiza Microsoft Edge WebView2 Runtime.".into(), Some("Ver cómo actualizarlo")),
        Some(WebError::Crashed) => e(Icon::Bolt, "La página dejó de funcionar", "Puedes volver a abrirla; lo que hayas escrito en ella se perdió.".into(), Some("Volver a abrir")),
        Some(WebError::DataFolder) => e(Icon::Folder, "No se pudo crear la carpeta temporal", "Revisa el espacio libre, los permisos y que la ruta de la carpeta de datos de Islet no sea muy larga.".into(), Some("Reintentar")),
        Some(WebError::Start(code)) => e(Icon::Bolt, "No se pudo abrir el navegador", format!("WebView2 respondió con el código 0x{:08X}.", code as u32), Some("Reintentar")),
    }
}

/// Aspecto de ejemplo para revisarlo en imagen.
pub fn sample(theme: Theme, name: &str) -> Option<Chrome> {
    let page = |url: &str| Chrome {
        style: Style::of(theme),
        shown: address::shown(url),
        site: false,
        notice: None,
        editing: None,
        back: true,
        forward: false,
        external: true,
        loading: false,
        phase: Some(0.6),
        pinned: true,
        hover: None,
        down: None,
        prompt: None,
        panel: None,
    };
    let panel = |creating, error| Chrome { shown: Shown::default(), back: false, external: false, panel: Some(panel_for(creating, error, None)), ..page("") };
    let site = || Chrome { site: true, ..page("https://chatgpt.com/c/1") };
    Some(match name {
        "page" => page("https://es.wikipedia.org/wiki/Islote"),
        "loading" => Chrome { loading: true, hover: Some(Button::Reload), ..page("https://example.com/") },
        "insecure" => Chrome { pinned: false, ..page("http://un-sitio-con-nombre-muy-largo.ejemplo.com.mx/") },
        "permission" => Chrome { hover: Some(Button::Choice(1)), prompt: Some(permission_text(Permission::Camera, "meet.example.com")), ..page("https://meet.example.com/sala") },
        "blocked" => Chrome { notice: Some("Aquí solo se abren páginas web"), ..page("") },
        "empty" => panel(false, None),
        "opening" => Chrome { loading: true, ..panel(true, None) },
        "missing" => panel(false, Some(WebError::RuntimeMissing)),
        "crashed" => panel(false, Some(WebError::Crashed)),
        "folder" => panel(false, Some(WebError::DataFolder)),
        "site" => site(),
        "site-blocked" => Chrome { notice: Some("No se descargan programas aquí"), ..site() },
        "site-opening" => Chrome { loading: true, panel: Some(panel_for(true, None, Some("ChatGPT"))), back: false, ..site() },
        "long-origin" => Chrome { prompt: Some(permission_text(Permission::Camera, "www.banco.com.inicio-de-sesion.seguro.clientes.verificacion.malo.example")), ..page("https://a.example/") },
        _ => return None,
    })
}
