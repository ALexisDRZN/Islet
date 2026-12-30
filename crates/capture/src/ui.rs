//! Hilo de las ventanas. Las órdenes llegan como funciones a un buzón y se atienden desde el bucle de mensajes; lo lento
//! (guardar, reconocer, copiar) va a hilos de trabajo que dejan su resultado en el mismo buzón.
use crate::{
    clip::Clipboard, codes, color::{ColorFormat, History, Rgb}, editor::Editor, files, image,
    os::{self, Com, Hide, Shot},
    record::{End, Kind, News, Recorder, Source, Spec, VideoOptions},
    veil::{Purpose, Veil},
    CaptureEvent, Options, Target, Then, Zone,
};
use islet_core::Pixels;
use islet_gfx::Gfx;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
    sync::{atomic::{AtomicBool, AtomicIsize, Ordering}, Arc, Mutex, PoisonError},
    thread::JoinHandle,
};
use windows::{core::{w, Result}, Win32::{Foundation::*, System::{LibraryLoader::GetModuleHandleW, Ole::{OleInitialize, OleUninitialize}}, UI::{HiDpi::*, WindowsAndMessaging::*}}};

pub type Callback = Arc<dyn Fn(CaptureEvent) + Send + Sync>;
type Job = Box<dyn FnOnce(&Rc<Ui>) + Send>;

#[derive(Default)]
pub struct Mailbox {
    queue: Mutex<VecDeque<Job>>,
    hub: AtomicIsize,
}
impl Mailbox {
    pub fn send(&self, job: impl FnOnce(&Rc<Ui>) + Send + 'static) {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).push_back(Box::new(job));
        // SAFETY: si la ventana ya no existe, falla y no pasa nada.
        let _ = unsafe { PostMessageW(Some(HWND(self.hub.load(Ordering::Acquire) as _)), WM_JOBS, WPARAM(0), LPARAM(0)) };
    }
    fn next(&self) -> Option<Job> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
    }
}
const WM_JOBS: u32 = WM_APP + 1;

/// Una ventana de este módulo. `None` = que decida Windows.
pub trait View {
    fn message(&self, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT>;
}
thread_local!(static VIEWS: RefCell<HashMap<isize, Rc<dyn View>>> = RefCell::default());

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let view = VIEWS.try_with(|v| v.try_borrow().ok()?.get(&(h.0 as isize)).cloned()).ok().flatten();
    view.and_then(|v| v.message(h, m, w, l)).unwrap_or_else(|| DefWindowProcW(h, m, w, l))
}
/// Crea la ventana, oculta. Los mensajes llegan a la vista desde que se llama a `attach`.
pub fn create(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, z: Zone, parent: Option<HWND>) -> Result<HWND> {
    // SAFETY: la clase se registra una vez por proceso; repetirlo falla sin efecto.
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        // El icono del programa, si lo trae.
        let icon = LoadIconW(Some(module), windows::core::PCWSTR(1 as _)).unwrap_or_default();
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: module, hIcon: icon, lpszClassName: w!("IsletCaptura"), ..Default::default() });
        CreateWindowExW(ex, w!("IsletCaptura"), w!("Islet · Captura"), style, z.x, z.y, z.w, z.h, parent, None, Some(module), None)
    }
}
pub fn attach(h: HWND, v: Rc<dyn View>) {
    VIEWS.with(|m| m.borrow_mut().insert(h.0 as isize, v));
}
pub fn destroy(h: HWND) {
    let _ = unsafe { DestroyWindow(h) };
    let gone = VIEWS.with(|m| m.borrow_mut().remove(&(h.0 as isize)));
    drop(gone);
}

/// Lado mayor de las miniaturas, en píxeles.
const THUMB: u32 = 320;
/// Lo guardado, su miniatura y si quedó copiado.
pub type Kept = (std::path::PathBuf, Arc<Pixels>, bool);

pub struct Ui {
    pub mailbox: Arc<Mailbox>,
    callback: Callback,
    clipboard: Arc<dyn Clipboard>,
    pub options: RefCell<Options>,
    gfx: RefCell<Option<Gfx>>,
    veil: RefCell<Option<Rc<Veil>>>,
    editors: RefCell<Vec<Rc<Editor>>>,
    recorder: RefCell<Option<Recorder>>,
    pub history: RefCell<History>,
    workers: RefCell<Vec<JoinHandle<()>>>,
    /// Pruebas: ventanas que no toman el foco.
    pub quiet: bool,
    done: Cell<bool>,
}
struct Hub(Rc<Ui>);
impl View for Hub {
    fn message(&self, _: HWND, m: u32, _: WPARAM, _: LPARAM) -> Option<LRESULT> {
        (m == WM_JOBS).then(|| {
            while let Some(job) = self.0.mailbox.next() {
                job(&self.0);
            }
            LRESULT(0)
        })
    }
}

/// Cuerpo del hilo. Avisa por `ready` cuando ya recibe órdenes.
pub fn run(options: Options, clipboard: Arc<dyn Clipboard>, callback: Callback, mailbox: Arc<Mailbox>, quiet: bool, ready: impl FnOnce(Result<()>)) {
    // SAFETY: inicialización y bucle de mensajes propios de este hilo.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let ole = OleInitialize(None);
        let hub = match create(WINDOW_EX_STYLE(0), WINDOW_STYLE(0), Zone::default(), Some(HWND_MESSAGE)) {
            Ok(h) => h,
            Err(e) => return ready(Err(e)),
        };
        let history = RefCell::new(History::load(&options.data_dir));
        let ui = Rc::new(Ui {
            mailbox: mailbox.clone(),
            callback,
            clipboard,
            options: RefCell::new(options),
            gfx: RefCell::default(),
            veil: RefCell::default(),
            editors: RefCell::default(),
            recorder: RefCell::default(),
            history,
            workers: RefCell::default(),
            quiet,
            done: Cell::new(false),
        });
        attach(hub, Rc::new(Hub(ui.clone())));
        mailbox.hub.store(hub.0 as isize, Ordering::Release);
        ready(Ok(()));
        // Lo que se haya pedido antes de existir la ventana.
        let _ = PostMessageW(Some(hub), WM_JOBS, WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while !ui.done.get() && GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        ui.close_all();
        destroy(hub);
        drop(ui);
        if ole.is_ok() {
            OleUninitialize();
        }
    }
}

impl Ui {
    pub fn emit(&self, e: CaptureEvent) {
        (self.callback)(e)
    }
    pub fn fail(&self, e: impl Into<String>) {
        self.emit(CaptureEvent::Failed(e.into()));
    }
    pub fn gfx(&self) -> Result<Gfx> {
        let mut g = self.gfx.borrow_mut();
        if g.is_none() {
            *g = Some(Gfx::new()?);
        }
        g.clone().ok_or_else(|| E_FAIL.into())
    }
    /// Sin ventanas abiertas no hace falta tener nada en la tarjeta de video.
    fn rest(&self) {
        if self.veil.borrow().is_none() && self.editors.borrow().is_empty() {
            self.gfx.borrow_mut().take();
        }
    }
    /// `job` corre en otro hilo; `then`, aquí, con su resultado.
    pub fn work<T: Send + 'static>(&self, job: impl FnOnce() -> std::result::Result<T, String> + Send + 'static, then: impl FnOnce(&Rc<Ui>, std::result::Result<T, String>) + Send + 'static) {
        let mailbox = self.mailbox.clone();
        let mut w = self.workers.borrow_mut();
        w.retain(|t| !t.is_finished());
        w.push(std::thread::spawn(move || {
            let _com = Com::new();
            let r = catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|_| Err("No se pudo procesar la imagen.".into()));
            mailbox.send(move |ui| then(ui, r));
        }));
    }
    pub fn quit(&self) {
        self.done.set(true);
    }
    fn close_all(&self) {
        self.close_veil();
        let editors = std::mem::take(&mut *self.editors.borrow_mut());
        for e in editors {
            // Aquí nadie puede contestar: lo dibujado sin guardar se guarda solo.
            if let Some(p) = e.unsaved() {
                self.save(p, false, |_, _| ());
            }
            destroy(e.hwnd);
        }
        self.gfx.borrow_mut().take();
        // Termina el video y lo que se esté guardando.
        drop(self.recorder.borrow_mut().take());
        for t in self.workers.take() {
            let _ = t.join();
        }
        while let Some(job) = self.mailbox.next() {
            drop(job);
        }
    }

    // --- Elegir en pantalla ---

    pub fn pick(self: &Rc<Self>, purpose: Purpose) {
        if self.veil.borrow().is_some() {
            return;
        }
        let own = self.options.borrow().own_windows.clone();
        // La foto va primero: el velo no puede salir en ella.
        let shot = match Shot::take(&own) {
            Ok(s) => s,
            Err(_) => return self.emit(CaptureEvent::NoPicker("Windows no permitió capturar la pantalla.".into())),
        };
        self.show_veil(shot, purpose);
    }
    pub fn show_veil(self: &Rc<Self>, shot: Shot, purpose: Purpose) {
        match Veil::open(self, shot, purpose) {
            Ok(v) => *self.veil.borrow_mut() = Some(v),
            Err(_) => {
                self.rest();
                self.emit(CaptureEvent::NoPicker("No se pudo mostrar el selector.".into()));
            }
        }
    }
    pub fn close_veil(&self) {
        let v = self.veil.borrow_mut().take();
        if let Some(v) = v {
            v.close();
        }
    }
    pub fn cancelled(&self) {
        self.close_veil();
        self.rest();
        self.emit(CaptureEvent::Cancelled);
    }
    pub fn picked_zone(self: &Rc<Self>, zone: Zone, then: Then) {
        let v = self.veil.borrow().clone();
        self.close_veil();
        let Some(v) = v else { return };
        if then == Then::Record {
            self.rest();
            return self.record(Target::Zone(zone));
        }
        self.deliver(v.shot.crop(zone), zone, then);
    }
    pub fn picked_color(self: &Rc<Self>, color: Rgb, format: ColorFormat) {
        self.close_veil();
        self.rest();
        self.history.borrow_mut().add(color);
        let (text, recent) = (color.write(format), self.history.borrow().colors.clone());
        let (clipboard, t) = (self.clipboard.clone(), text.clone());
        self.work(move || clipboard.set_text(&t), move |ui, r| {
            let copied = r.is_ok();
            ui.emit(CaptureEvent::Color { color, text, copied, recent });
        });
    }
    /// Pantalla completa: el monitor donde está el puntero.
    pub fn screen(self: &Rc<Self>, then: Then) {
        let at = os::cursor();
        let screens = os::screens();
        let Some(s) = screens.iter().find(|s| s.zone.contains(at)).or(screens.first()).copied() else { return self.fail("No hay ningún monitor.") };
        if then == Then::Record {
            return self.record(Target::Zone(s.zone));
        }
        let taken = {
            let _hidden = Hide::new(&self.options.borrow().own_windows);
            os::grab(None, s.zone)
        };
        match taken {
            Ok(p) => self.deliver(p, s.zone, then),
            Err(_) => self.fail("Windows no permitió capturar la pantalla."),
        }
    }
    fn deliver(self: &Rc<Self>, p: Pixels, zone: Zone, then: Then) {
        match then {
            Then::Edit | Then::Text => self.edit(Arc::new(p), zone, then == Then::Text),
            Then::Copy => self.copy_image(p, |ui, r| match r {
                Ok(thumb) => ui.emit(CaptureEvent::CopiedImage(thumb)),
                Err(e) => ui.fail(e),
            }),
            Then::Save | Then::Keep => self.save(p, then == Then::Keep, |ui, r| match r {
                Ok((path, thumb, copied)) => ui.emit(CaptureEvent::Saved { path, thumb, copied }),
                Err(e) => ui.fail(e),
            }),
            Then::Code => self.work(move || Ok(codes::decode(&p)), |ui, r| match r {
                Ok(v) => ui.emit(CaptureEvent::Codes(v)),
                Err(e) => ui.fail(e),
            }),
            Then::Record => {}
        }
        self.rest();
    }

    // --- Editor ---

    /// `near`: zona de la que salió la imagen, para abrir en ese monitor.
    pub fn edit(self: &Rc<Self>, p: Arc<Pixels>, near: Zone, read: bool) {
        if p.width == 0 || p.height == 0 || p.data.len() < p.width as usize * p.height as usize * 4 {
            return self.fail("La imagen está vacía.");
        }
        match Editor::open(self, p, near) {
            Ok(e) => {
                self.editors.borrow_mut().push(e.clone());
                if read {
                    e.read_text();
                }
            }
            Err(_) => {
                self.rest();
                self.fail("No se pudo abrir el editor.");
            }
        }
    }
    pub fn editor(&self, h: isize) -> Option<Rc<Editor>> {
        self.editors.borrow().iter().find(|e| e.hwnd.0 as isize == h).cloned()
    }
    pub fn close_editor(&self, h: HWND) {
        self.editors.borrow_mut().retain(|e| e.hwnd != h);
        destroy(h);
        self.rest();
    }
    pub fn restyle(&self) {
        let all = self.editors.borrow().clone();
        all.iter().for_each(|e| e.repaint());
    }
    pub fn copy_image(&self, p: Pixels, then: impl FnOnce(&Rc<Ui>, std::result::Result<Arc<Pixels>, String>) + Send + 'static) {
        let c = self.clipboard.clone();
        self.work(move || c.set_image(&p).map(|()| Arc::new(image::thumb(&p, THUMB))), then);
    }
    pub fn copy_text(&self, t: String, then: impl FnOnce(&Rc<Ui>, std::result::Result<(), String>) + Send + 'static) {
        let c = self.clipboard.clone();
        self.work(move || c.set_text(&t), then);
    }
    /// `copy`: además al portapapeles. Que otro programa lo tenga ocupado no estropea lo guardado.
    pub fn save(&self, p: Pixels, copy: bool, then: impl FnOnce(&Rc<Ui>, std::result::Result<Kept, String>) + Send + 'static) {
        let (dir, clipboard) = (self.options.borrow().images.clone(), self.clipboard.clone());
        self.work(move || {
            let png = image::png(&p).map_err(|_| "No se pudo crear la imagen PNG.")?;
            let path = files::save_new(&dir, "Captura", "png", &png).map_err(|_| "No se pudo guardar en la carpeta de imágenes.")?;
            let copied = copy && clipboard.set_image(&p).is_ok();
            Ok((path, Arc::new(image::thumb(&p, THUMB)), copied))
        }, then);
    }

    // --- Grabar ---

    pub fn record(self: &Rc<Self>, target: Target) {
        if self.recorder.borrow().as_ref().is_some_and(|r| !r.is_finished()) {
            return self.fail("Ya hay una grabación en curso.");
        }
        let (source, crop) = match target {
            Target::Window(w) => (Source::Window(w), None),
            Target::Zone(z) => {
                // Una grabación es de un solo monitor: el que más zona tenga.
                let Some(s) = os::screens().into_iter().max_by_key(|s| s.zone.intersect(&z).area()) else { return self.fail("No hay ningún monitor.") };
                (Source::Monitor(s.handle), Some(s.zone.intersect(&z).offset(-s.zone.x, -s.zone.y)).filter(|c| (c.w, c.h) != (s.zone.w, s.zone.h)))
            }
        };
        if crop.is_some_and(|c| c.is_empty()) {
            return self.fail("Esa zona está fuera de la pantalla.");
        }
        let o = self.options.borrow();
        let spec = Spec { source, crop, folder: o.videos.clone(), video: o.video, own_windows: o.own_windows.clone() };
        let mailbox = self.mailbox.clone();
        let r = Recorder::start(spec, Arc::new(move |n| {
            mailbox.send(move |ui| {
                ui.emit(match n {
                    News::Progress(p) => CaptureEvent::Recording(p),
                    News::Done(d) => CaptureEvent::Recorded(d),
                    News::Cancelled => CaptureEvent::RecordCancelled,
                    News::Failed(e) => CaptureEvent::RecordFailed(e),
                });
            })
        }));
        *self.recorder.borrow_mut() = Some(r);
        self.emit(CaptureEvent::Starting);
    }
    pub fn pause(&self, on: bool) {
        if let Some(r) = self.recorder.borrow().as_ref() {
            r.pause(on);
        }
    }
    pub fn stop(&self, why: End) {
        if let Some(r) = self.recorder.borrow().as_ref() {
            r.stop(why);
        }
    }
    /// Lo que se apaga en las opciones se cierra también en lo que se está grabando. Encenderlo vale para la próxima.
    pub fn hush(&self, v: VideoOptions) {
        if let Some(r) = self.recorder.borrow().as_ref() {
            [(v.system_sound, Kind::System), (v.microphone, Kind::Microphone)].into_iter().filter(|k| !k.0).for_each(|k| r.mute(k.1));
        }
    }
    /// Se vuelve true cuando el video en curso ya está cerrado. None: no se graba.
    pub fn recording(&self) -> Option<Arc<AtomicBool>> {
        self.recorder.borrow().as_ref().filter(|r| !r.is_finished()).map(|r| r.done())
    }
}

#[cfg(test)]
impl Ui {
    pub fn first_editor(&self) -> isize {
        self.editors.borrow().first().map_or(0, |e| e.hwnd.0 as isize)
    }
    pub fn editors(&self) -> Vec<isize> {
        self.editors.borrow().iter().map(|e| e.hwnd.0 as isize).collect()
    }
    pub fn first_pane(&self) -> isize {
        self.veil.borrow().as_ref().map_or(0, |v| v.first())
    }
}
