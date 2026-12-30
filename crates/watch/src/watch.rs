//! El hilo de los observadores. Duerme hasta que Windows avisa; solo pone plazos mientras hay algo que medir.
use crate::downloads::{Board, Finished, Folder, News};
use crate::front::{hwnd, look, monitor_of, Look};
use crate::jobs::{is_excluded, percent, Tracker};
use crate::keyboard::{self, Last};
use crate::privacy::{Call, Device, STORE};
use crate::programs::Names;
use crate::util::{event, is_set, join, pump, reset, signal, sleep_on, Com, Handle};
use crate::{Download, Front, InUse, Job, Layout};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Lo que se puede encender y apagar por separado. Todo nace apagado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Observer { Downloads, Jobs, CapsLock, Layout, Privacy, DiscordCall, Front }
impl Observer {
    pub const ALL: [Observer; 7] = [Self::Downloads, Self::Jobs, Self::CapsLock, Self::Layout, Self::Privacy, Self::DiscordCall, Self::Front];
}

/// Las listas llegan completas al cambiar, y vacías al apagar su observador.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchEvent {
    /// Descargas en marcha. Una vez por segundo mientras avancen.
    Downloads(Vec<Download>),
    DownloadDone(Finished),
    DownloadCancelled,
    /// Trabajos con porcentaje, el más reciente primero.
    Jobs(Vec<Job>),
    /// Nombre del programa que terminó.
    JobDone(String),
    CapsLock(bool),
    Layout(Layout),
    InUse(InUse),
    /// Desde cuándo; `None` = no hay llamada.
    DiscordCall(Option<SystemTime>),
    /// `None` = el escritorio. Las ventanas de Islet no cuentan.
    Front(Option<Front>),
}
/// Llega desde el hilo de los observadores: encolar y volver.
pub type WatchCallback = Arc<dyn Fn(WatchEvent) + Send + Sync>;

enum Order { Set(Observer, bool), Stop }
pub struct Watch { tx: Sender<Order>, wake: Option<Arc<Handle>>, thread: Option<JoinHandle<()>> }
impl Watch {
    pub fn start(callback: WatchCallback) -> Self { Self::spawn(None, callback) }
    /// Con otra carpeta en lugar de Descargas.
    pub fn start_in(downloads: PathBuf, callback: WatchCallback) -> Self { Self::spawn(Some(downloads), callback) }
    fn spawn(downloads: Option<PathBuf>, callback: WatchCallback) -> Self {
        let (tx, rx) = channel();
        let wake = event().ok().map(Arc::new);
        let thread = wake.clone().and_then(|wake| {
            thread::Builder::new().name("islet-watch".into()).spawn(move || {
                let _com = Com::enter();
                Service::new(downloads, callback, wake).run(&rx);
            }).ok()
        });
        Self { tx, wake, thread }
    }
    pub fn set(&self, observer: Observer, on: bool) { self.send(Order::Set(observer, on)); }
    fn send(&self, order: Order) {
        let _ = self.tx.send(order);
        if let Some(wake) = &self.wake { signal(wake); }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.send(Order::Stop);
        join(&mut self.thread);
    }
}

/// Lo que anotan los avisos de ventanas hasta que el hilo lo atiende.
#[derive(Default)]
struct Noted { any: bool, front: bool, moved: bool, names: Vec<isize> }
thread_local! { static NOTED: RefCell<Noted> = RefCell::default(); }

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, kind: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    NOTED.with_borrow_mut(|n| {
        n.any = true;
        // Cambian de nombre también botones, celdas y hasta el puntero: solo interesan las ventanas.
        if object != OBJID_WINDOW.0 || child != 0 || window.is_invalid() { return; }
        match kind {
            EVENT_SYSTEM_FOREGROUND => n.front = true,
            EVENT_SYSTEM_MOVESIZEEND => n.moved = true,
            _ => {
                let w = window.0 as isize;
                if n.names.len() < 256 && !n.names.contains(&w) { n.names.push(w); }
            }
        }
    });
}
/// Aviso de ventanas para este hilo, sin inyectar nada en otros programas.
struct Hook(HWINEVENTHOOK);
impl Hook {
    fn new(kind: u32) -> Option<Self> {
        let hook = unsafe { SetWinEventHook(kind, kind, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        (!hook.is_invalid()).then_some(Self(hook))
    }
}
impl Drop for Hook { fn drop(&mut self) { unsafe { let _ = UnhookWinEvent(self.0); } } }

/// Tras atender avisos de ventanas se descansa este rato y se juntan los demás. Con solo mover el ratón llegan unos 40
/// por segundo (el puntero cambia de nombre), y no se puede pedir a Windows que los omita.
const BREATH: Duration = Duration::from_millis(150);
const SECOND: Duration = Duration::from_secs(1);
/// Mientras alguien usa la cámara o el micrófono se revisa que siga vivo: si se cae, el registro no cambia.
const ALIVE: Duration = Duration::from_secs(10);
/// Descargas en una unidad desconectada: se intenta de vez en cuando.
const RETRY: Duration = Duration::from_secs(60);

struct Downloads { path: PathBuf, board: Board, folder: Option<Folder>, retry: Option<Instant>, shown: Vec<Download> }
struct Jobs { _hook: Option<Hook>, tracker: Tracker, shown: Vec<Job>, next: Option<Instant> }
struct FrontWatch { _hooks: [Option<Hook>; 2], shown: Option<Front>, retry: Option<Instant> }

struct Service {
    folder: Option<PathBuf>,
    callback: WatchCallback,
    wake: Arc<Handle>,
    names: Names,
    downloads: Option<Downloads>,
    jobs: Option<Jobs>,
    caps: Option<Last<bool>>,
    layout: Option<Last<usize>>,
    keyboard_next: Option<Instant>,
    privacy: Option<InUse>,
    call: Option<(Call, Option<SystemTime>)>,
    microphone: Option<Device>,
    camera: Option<Device>,
    alive_next: Option<Instant>,
    front: Option<FrontWatch>,
}
impl Service {
    fn new(folder: Option<PathBuf>, callback: WatchCallback, wake: Arc<Handle>) -> Self {
        Self {
            folder, callback, wake, names: Names::default(), downloads: None, jobs: None, caps: None, layout: None, keyboard_next: None,
            privacy: None, call: None, microphone: None, camera: None, alive_next: None, front: None,
        }
    }
    fn run(mut self, orders: &Receiver<Order>) {
        let mut breath = None;
        loop {
            let mut handles = vec![self.wake.0];
            handles.extend(self.downloads.as_ref().and_then(|d| d.folder.as_ref()).map(Folder::event));
            handles.extend([&self.microphone, &self.camera].into_iter().flatten().map(|d| d.changed.0));
            let due = [
                self.downloads.as_ref().and_then(|d| if d.folder.is_some() { d.board.next() } else { d.retry }),
                self.jobs.as_ref().and_then(|j| j.next), self.keyboard_next, self.alive_next, self.front.as_ref().and_then(|f| f.retry), breath,
            ].into_iter().flatten().min();
            sleep_on(&handles, due, breath.is_none());
            reset(&self.wake);
            loop {
                match orders.try_recv() {
                    Ok(Order::Set(observer, on)) => self.set(observer, on),
                    Ok(Order::Stop) => return,
                    Err(_) => break,
                }
            }
            if breath.is_some_and(|b| Instant::now() < b) { self.step(Noted::default()); continue; }
            pump();
            let noted = NOTED.take();
            breath = noted.any.then(|| Instant::now() + BREATH);
            self.step(noted);
        }
    }
    fn step(&mut self, noted: Noted) {
        // Los títulos, las rutas y los nombres de archivo son ajenos: uno retorcido no debe apagar lo demás.
        if catch_unwind(AssertUnwindSafe(|| {
            self.look_front(&noted);
            self.look_jobs(noted.names);
            self.look_downloads();
            self.look_keyboard();
            self.look_privacy();
        })).is_err() { thread::sleep(SECOND); }
    }
    fn emit(&self, event: WatchEvent) { (self.callback)(event); }

    fn set(&mut self, observer: Observer, on: bool) {
        let was = match observer {
            Observer::Downloads => self.downloads.is_some(),
            Observer::Jobs => self.jobs.is_some(),
            Observer::CapsLock => self.caps.is_some(),
            Observer::Layout => self.layout.is_some(),
            Observer::Privacy => self.privacy.is_some(),
            Observer::DiscordCall => self.call.is_some(),
            Observer::Front => self.front.is_some(),
        };
        if was == on { return; }
        let now = Instant::now();
        match observer {
            Observer::Downloads => {
                self.downloads = None;
                if !on { return self.emit(WatchEvent::Downloads(Vec::new())); }
                let Some(path) = self.folder.clone().or_else(crate::downloads::folder) else { return };
                self.downloads = Some(Downloads { board: Board::new(path.clone()), path, folder: None, retry: Some(now), shown: Vec::new() });
            }
            Observer::Jobs => {
                self.jobs = on.then(|| Jobs { _hook: Hook::new(EVENT_OBJECT_NAMECHANGE), tracker: Tracker::default(), shown: Vec::new(), next: None });
                if !on { self.emit(WatchEvent::Jobs(Vec::new())); }
            }
            Observer::CapsLock => self.caps = on.then(Last::default),
            Observer::Layout => self.layout = on.then(Last::default),
            Observer::Privacy | Observer::DiscordCall => {
                if observer == Observer::Privacy {
                    self.privacy = on.then(InUse::default);
                    if !on { self.emit(WatchEvent::InUse(InUse::default())); }
                } else {
                    self.call = on.then(Default::default);
                    if !on { self.emit(WatchEvent::DiscordCall(None)); }
                }
                let listen = |wanted, name| if wanted { Device::open(STORE, name) } else { None };
                self.microphone = listen(self.privacy.is_some() || self.call.is_some(), "microphone");
                self.camera = listen(self.privacy.is_some(), "webcam");
                // Ya: que se vea lo que está en uso desde antes.
                self.alive_next = (self.microphone.is_some() || self.camera.is_some()).then_some(now);
            }
            Observer::Front => {
                self.front = on.then(|| FrontWatch { _hooks: [Hook::new(EVENT_SYSTEM_FOREGROUND), Hook::new(EVENT_SYSTEM_MOVESIZEEND)], shown: None, retry: Some(now) });
                if !on { self.emit(WatchEvent::Front(None)); }
            }
        }
        self.keyboard_next = (self.caps.is_some() || self.layout.is_some()).then_some(now);
    }

    fn look_downloads(&mut self) {
        let Some(mut d) = self.downloads.take() else { return };
        let now = Instant::now();
        let mut news = Vec::new();
        if d.folder.is_none() && d.retry.is_some_and(|t| t <= now) {
            d.folder = Folder::open(&d.path).ok();
            d.retry = Some(now + RETRY);
            if d.folder.is_some() { news.extend(d.board.scan(now)); }
        }
        match d.folder.as_mut().map(Folder::read) {
            Some(Ok(Some(changes))) => news.extend(changes.into_iter().filter_map(|c| d.board.change(c, now))),
            Some(Ok(None)) => news.extend(d.board.scan(now)),
            Some(Err(_)) => { d.folder = None; d.board = Board::new(d.path.clone()); }
            None => {}
        }
        if d.board.next().is_some_and(|t| t <= now) { news.extend(d.board.tick(now).1); }
        let list = d.board.list();
        if list != d.shown {
            d.shown.clone_from(&list);
            self.emit(WatchEvent::Downloads(list));
        }
        for n in news {
            self.emit(match n { News::Done(f) => WatchEvent::DownloadDone(f), News::Cancelled => WatchEvent::DownloadCancelled });
        }
        self.downloads = Some(d);
    }

    fn look_jobs(&mut self, windows: Vec<isize>) {
        let Some(mut jobs) = self.jobs.take() else { return };
        let now = Instant::now();
        let mut done = Vec::new();
        for w in windows {
            match title_percent(w) {
                Some(p) => jobs.tracker.see(w, p, now, || {
                    let mut pid = 0;
                    unsafe { GetWindowThreadProcessId(hwnd(w), Some(&mut pid)); }
                    self.names.program(pid).filter(|p| !is_excluded(&p.exe)).map(|p| p.name)
                }),
                None if jobs.tracker.knows(w) => done.extend(jobs.tracker.gone(w, now)),
                None => {}
            }
        }
        if jobs.next.is_some_and(|t| t <= now) {
            done.extend(jobs.tracker.tick(now, |w| unsafe { IsWindowVisible(hwnd(w)).as_bool() }));
            jobs.next = Some(now + SECOND);
        }
        let list = jobs.tracker.list();
        // Sin trabajos a la vista no hay nada que revisar: se vuelve a dormir.
        jobs.next = if list.is_empty() { None } else { jobs.next.or(Some(now + SECOND)) };
        if list != jobs.shown {
            jobs.shown.clone_from(&list);
            self.emit(WatchEvent::Jobs(list));
        }
        for program in done { self.emit(WatchEvent::JobDone(program)); }
        self.jobs = Some(jobs);
    }

    fn look_keyboard(&mut self) {
        if self.keyboard_next.is_none_or(|t| t > Instant::now()) { return; }
        if let Some(last) = &mut self.caps {
            let on = keyboard::caps_lock();
            if last.changed(on) { self.emit(WatchEvent::CapsLock(on)); }
        }
        if let Some(last) = &mut self.layout {
            let layout = keyboard::current_layout();
            if layout != 0 && last.changed(layout) { self.emit(WatchEvent::Layout(keyboard::describe(layout))); }
        }
        self.keyboard_next = Some(Instant::now() + keyboard::pause());
    }

    fn look_privacy(&mut self) {
        let changed = [&self.microphone, &self.camera].into_iter().flatten().any(|d| is_set(d.changed.0));
        if !changed && self.alive_next.is_none_or(|t| t > Instant::now()) { return; }
        let mut read = |device: &Option<Device>| device.as_ref().map(|d| d.read(&mut self.names)).unwrap_or_default();
        let now = InUse { camera: read(&self.camera), microphone: read(&self.microphone) };
        self.alive_next = (!now.camera.is_empty() || !now.microphone.is_empty()).then(|| Instant::now() + ALIVE);
        if let Some((call, shown)) = &mut self.call {
            let since = call.update(&now.microphone, SystemTime::now());
            if since != *shown {
                *shown = since;
                self.emit(WatchEvent::DiscordCall(since));
            }
        }
        if self.privacy.as_ref().is_some_and(|shown| *shown != now) {
            self.privacy = Some(now.clone());
            self.emit(WatchEvent::InUse(now));
        }
    }

    fn look_front(&mut self, noted: &Noted) {
        let Some(front) = &mut self.front else { return };
        let retry = front.retry.is_some_and(|t| t <= Instant::now());
        if !noted.front && !retry {
            // Arrastrar la ventana puede cambiarla de monitor.
            let Some(shown) = front.shown.as_mut().filter(|_| noted.moved) else { return };
            let monitor = monitor_of(shown.window);
            if monitor == shown.monitor { return; }
            shown.monitor = monitor;
            let shown = shown.clone();
            return self.emit(WatchEvent::Front(Some(shown)));
        }
        front.retry = None;
        let now = match look(&mut self.names) {
            Look::Nothing => None,
            Look::Own => return,
            // Una sola vez más: hay marcos que se quedan vacíos para siempre.
            Look::Early if !retry => { front.retry = Some(Instant::now() + Duration::from_millis(400)); return }
            Look::Early => None,
            Look::Program(p) => Some(p),
        };
        if now != front.shown {
            front.shown.clone_from(&now);
            self.emit(WatchEvent::Front(now));
        }
    }
}

/// El título solo existe en esta función.
fn title_percent(window: isize) -> Option<u8> {
    let window = hwnd(window);
    unsafe {
        if GetAncestor(window, GA_ROOT) != window || !IsWindowVisible(window).as_bool() { return None; }
        let mut title = [0u16; 256];
        // De otro proceso, Windows devuelve el que tiene guardado: no espera a la app aunque esté colgada.
        let len = GetWindowTextW(window, &mut title).max(0) as usize;
        let title = &title[..len];
        // El caso común se descarta sin convertir nada.
        if !title.contains(&u16::from(b'%')) { return None; }
        percent(&String::from_utf16_lossy(title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    use std::sync::Mutex;

    fn recorder() -> (WatchCallback, Arc<Mutex<Vec<WatchEvent>>>) {
        let seen: Arc<Mutex<Vec<WatchEvent>>> = Arc::default();
        let keep = seen.clone();
        (Arc::new(move |e| keep.lock().unwrap().push(e)), seen)
    }
    fn until(seen: &Mutex<Vec<WatchEvent>>, ready: impl Fn(&[WatchEvent]) -> bool) -> bool {
        let end = Instant::now() + 10 * SECOND;
        while Instant::now() < end {
            if ready(&seen.lock().unwrap()) { return true; }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn descarga_de_verdad_en_una_carpeta_de_mentira() {
        let t = Temp::new("servicio");
        let (callback, seen) = recorder();
        let watch = Watch::start_in(t.0.clone(), callback);
        watch.set(Observer::Downloads, true);
        thread::sleep(Duration::from_millis(200));
        let part = t.0.join("video.mp4.crdownload");
        std::fs::write(&part, vec![0; 1000]).unwrap();
        assert!(until(&seen, |s| s.iter().any(|e| matches!(e, WatchEvent::Downloads(d) if d.len() == 1))));
        std::fs::write(&part, vec![0; 90_000]).unwrap();
        assert!(until(&seen, |s| s.iter().any(|e| matches!(e, WatchEvent::Downloads(d) if d.len() == 1 && d[0].bytes == 90_000 && d[0].speed > 0.0))));
        std::fs::rename(&part, t.0.join("video.mp4")).unwrap();
        assert!(until(&seen, |s| s.iter().any(|e| matches!(e, WatchEvent::DownloadDone(f) if f.name == "video.mp4" && f.bytes == 90_000))));
        std::fs::write(&part, "x").unwrap();
        thread::sleep(Duration::from_millis(100));
        std::fs::remove_file(&part).unwrap();
        assert!(until(&seen, |s| s.contains(&WatchEvent::DownloadCancelled)));
        watch.set(Observer::Downloads, false);
        assert!(until(&seen, |s| s.last() == Some(&WatchEvent::Downloads(Vec::new()))));
        let count = seen.lock().unwrap().len();
        std::fs::write(&part, "x").unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(seen.lock().unwrap().len(), count, "apagado no avisa");
    }
    #[test]
    fn se_enciende_apaga_y_suelta_rapido() {
        let (callback, seen) = recorder();
        let watch = Watch::start(callback);
        for on in [true, true, false, true] { for o in Observer::ALL.into_iter().filter(|o| *o != Observer::Downloads) { watch.set(o, on); } }
        thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        drop(watch);
        assert!(start.elapsed() < SECOND);
        assert!(!seen.lock().unwrap().iter().any(|e| matches!(e, WatchEvent::CapsLock(_) | WatchEvent::Layout(_))), "sin cambios no hay avisos");
    }

    /// Ventana propia en una esquina, sin foco. La abre `trabajo_en_el_titulo` en otro proceso: el de uno mismo no cuenta.
    #[test]
    #[ignore = "solo como proceso hijo"]
    fn hijo_con_porcentaje() {
        use windows::core::{w, HSTRING};
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        if std::env::var_os("ISLET_HIJO").is_none() { return; }
        unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { DefWindowProcW(window, message, w, l) } }
        unsafe {
            // Una clase propia: los controles de Windows como STATIC no avisan al cambiar su texto.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("IsletPrueba"), ..Default::default() });
            let window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("IsletPrueba"), w!("prueba"), WS_POPUP, 0, 0, 12, 12, None, None, None, None).unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            for p in [3, 20, 45, 60, 75, 90, 96, 99] {
                SetWindowTextW(window, &HSTRING::from(format!("{p}% completado"))).unwrap();
                let next = Instant::now() + Duration::from_millis(650);
                while Instant::now() < next { sleep_on(&[], Some(next), true); pump(); }
            }
            DestroyWindow(window).unwrap();
        }
    }
    #[test]
    #[ignore = "abre una ventana diminuta sin foco durante 5 s"]
    fn trabajo_en_el_titulo() {
        let (callback, seen) = recorder();
        let watch = Watch::start(callback);
        watch.set(Observer::Jobs, true);
        thread::sleep(Duration::from_millis(300));
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "watch::tests::hijo_con_porcentaje"]).env("ISLET_HIJO", "1").stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(until(&seen, |s| s.iter().any(|e| matches!(e, WatchEvent::Jobs(j) if j.len() == 1 && j[0].program.to_lowercase().starts_with("islet_watch") && j[0].percent >= 45))), "{:?}", seen.lock().unwrap());
        assert!(until(&seen, |s| s.iter().any(|e| matches!(e, WatchEvent::JobDone(_)))), "{:?}", seen.lock().unwrap());
        assert_eq!(seen.lock().unwrap().iter().rfind(|e| matches!(e, WatchEvent::Jobs(_))), Some(&WatchEvent::Jobs(Vec::new())));
        child.wait().unwrap();
    }
}
