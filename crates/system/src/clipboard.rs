//! Vigilante del portapapeles: una ventana solo de mensajes en su propio hilo.
//! El hilo nunca duerme esperando el portapapeles: mientras duerme, quien lo vacía se quedaría esperándonos.
use crate::{
    formats::{self, PrivacyMarks},
    history::History,
    util::{lock, Worker},
};
use islet_core::{ClipContent, Event, Sink};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Arc, Mutex,
    },
    time::{Instant, SystemTime},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        System::{
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::*,
            Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT},
        },
        UI::{
            Shell::{DragQueryFileW, CFSTR_PREFERREDDROPEFFECT, HDROP},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("IsletClipboard");
const WM_COMMANDS: u32 = WM_APP + 1;
const TIMER_READ: usize = 1;
const TIMER_WRITE: usize = 2;
/// Espera antes de leer: muchas apps abren el portapapeles varias veces seguidas y no hay que estorbarles.
const READ_DELAY_MS: u32 = 60;
const MAX_TRIES: u32 = 10;

pub enum Cmd {
    Copy(u64),
    Pin(u64),
    Remove(u64),
    Clear,
    Enable(bool),
}

#[derive(Default)]
struct Shared {
    commands: Mutex<Vec<Cmd>>,
    hwnd: AtomicIsize,
    stop: AtomicBool,
}
impl Shared {
    fn wake(&self) {
        // Si la ventana aún no existe, el hilo revisa la cola al crearla.
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(h as _)), WM_COMMANDS, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub struct Clipboard {
    shared: Arc<Shared>,
    worker: Worker,
}
impl Clipboard {
    pub fn start(sink: Sink, enabled: bool) -> Self {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let worker = Worker::spawn("clipboard", move || run(sink, &s, enabled));
        Self { shared, worker }
    }
    pub fn send(&self, c: Cmd) {
        lock(&self.shared.commands).push(c);
        self.shared.wake();
    }
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake();
    }
    pub fn finish(&mut self, deadline: Instant) {
        self.worker.finish(deadline);
    }
}

/// Solo arma temporizadores; el trabajo se hace en el bucle, fuera de la llamada de Windows.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        unsafe { SetTimer(Some(hwnd), TIMER_READ, READ_DELAY_MS, None) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn run(sink: Sink, shared: &Shared, enabled: bool) {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        // Falla si ya está registrada por otra instancia del servicio: da igual.
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None) else {
            return;
        };
        let mut w = Watcher {
            hwnd,
            sink,
            history: History::default(),
            enabled: false,
            tries: 0,
            write: None,
            exclude: RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            can_include: RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            ignore: RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            drop_effect: RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT),
        };
        w.enable(enabled);
        shared.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
        shared.wake();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd != hwnd {
                DispatchMessageW(&msg);
                continue;
            }
            match (msg.message, msg.wParam.0) {
                (WM_COMMANDS, _) => {
                    if shared.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let commands = std::mem::take(&mut *lock(&shared.commands));
                    for c in commands {
                        w.command(c);
                    }
                }
                (WM_TIMER, TIMER_READ) => {
                    let _ = KillTimer(Some(hwnd), TIMER_READ);
                    w.on_read();
                }
                (WM_TIMER, TIMER_WRITE) => {
                    let _ = KillTimer(Some(hwnd), TIMER_WRITE);
                    w.on_write();
                }
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
        shared.hwnd.store(0, Ordering::SeqCst);
        w.enable(false);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(CLASS, Some(module.into()));
    }
}

/// Portapapeles ocupado por otra app: hay que volver a intentarlo.
struct Busy;

struct Watcher {
    hwnd: HWND,
    sink: Sink,
    history: History,
    enabled: bool,
    tries: u32,
    write: Option<(ClipContent, u32)>,
    exclude: u32,
    can_include: u32,
    ignore: u32,
    drop_effect: u32,
}
impl Watcher {
    fn publish(&self) {
        (self.sink)(Event::Clipboard(self.history.items().to_vec()));
    }
    fn enable(&mut self, on: bool) {
        if on == self.enabled {
            return;
        }
        self.enabled = on;
        unsafe {
            if on {
                // No se lee lo que ya estaba copiado: el historial empieza en la próxima copia.
                self.enabled = AddClipboardFormatListener(self.hwnd).is_ok();
            } else {
                let _ = RemoveClipboardFormatListener(self.hwnd);
                let _ = KillTimer(Some(self.hwnd), TIMER_READ);
            }
        }
    }
    fn command(&mut self, c: Cmd) {
        let changed = match c {
            Cmd::Copy(id) => {
                if let Some(i) = self.history.get(id) {
                    self.write = Some((i.content.clone(), 0));
                    self.on_write();
                }
                false
            }
            Cmd::Pin(id) => self.history.toggle_pin(id),
            Cmd::Remove(id) => self.history.remove(id),
            Cmd::Clear => {
                self.history.clear();
                true
            }
            Cmd::Enable(on) => {
                self.enable(on);
                if !on {
                    self.history.wipe();
                }
                true
            }
        };
        if changed {
            self.publish();
        }
    }
    fn on_read(&mut self) {
        if !self.enabled {
            return;
        }
        match self.read() {
            Ok(content) => {
                self.tries = 0;
                if content.is_some_and(|c| self.history.push(c, SystemTime::now())) {
                    self.publish();
                }
            }
            Err(Busy) => {
                self.tries += 1;
                if self.tries < MAX_TRIES {
                    unsafe { SetTimer(Some(self.hwnd), TIMER_READ, 25 * self.tries, None) };
                } else {
                    self.tries = 0;
                }
            }
        }
    }
    fn on_write(&mut self) {
        let Some((content, tries)) = self.write.take() else { return };
        if self.put(&content).is_err() && tries + 1 < MAX_TRIES {
            self.write = Some((content, tries + 1));
            unsafe { SetTimer(Some(self.hwnd), TIMER_WRITE, 25 * (tries + 1), None) };
        }
    }

    fn read(&self) -> Result<Option<ClipContent>, Busy> {
        let raw = {
            let _open = Open::new(self.hwnd)?;
            // Si somos los dueños, es lo que acabamos de poner con CopyClip.
            if unsafe { GetClipboardOwner() }.is_ok_and(|o| o == self.hwnd) || self.marks().is_private() {
                return Ok(None);
            }
            read_raw()
        };
        // La conversión se hace con el portapapeles ya cerrado.
        Ok(raw.and_then(|r| match r {
            Raw::Ready(c) => Some(c),
            Raw::Dib(d) => formats::decode_dib(&d).map(|p| ClipContent::Image(Arc::new(p))),
        }))
    }
    fn marks(&self) -> PrivacyMarks {
        PrivacyMarks {
            exclude_from_monitors: has(self.exclude),
            viewer_ignore: has(self.ignore),
            can_include: has(self.can_include).then(|| with_data(self.can_include, |d| d.get(..4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)).flatten()),
        }
    }
    fn put(&self, content: &ClipContent) -> Result<(), Busy> {
        let blocks: Vec<(u32, Vec<u8>)> = match content {
            ClipContent::Text(s) | ClipContent::Link(s) => vec![(CF_UNICODETEXT.0 as u32, formats::text_bytes(s))],
            // Efecto 1 = copiar: pegar nunca debe mover los originales.
            ClipContent::Files(v) => vec![(CF_HDROP.0 as u32, formats::hdrop_bytes(v)), (self.drop_effect, 1u32.to_le_bytes().to_vec())],
            ClipContent::Image(p) => match formats::encode_dib(p) {
                Some((alpha, d)) => vec![(if alpha { CF_DIBV5 } else { CF_DIB }.0 as u32, d)],
                None => return Ok(()),
            },
        };
        // La memoria se pide antes de vaciar: si falta, no se pierde lo que el usuario tenía.
        let Some(blocks) = blocks.into_iter().map(|(f, d)| Some((f, Global::new(&d)?))).collect::<Option<Vec<_>>>() else { return Ok(()) };
        let _open = Open::new(self.hwnd)?;
        unsafe {
            EmptyClipboard().map_err(|_| Busy)?;
            for (format, mem) in blocks {
                if SetClipboardData(format, Some(HANDLE(mem.0 .0))).is_ok() {
                    // Ahora la memoria es de Windows.
                    std::mem::forget(mem);
                }
            }
        }
        Ok(())
    }
}

/// Portapapeles abierto; se cierra al salir del bloque.
struct Open;
impl Open {
    fn new(hwnd: HWND) -> Result<Self, Busy> {
        unsafe { OpenClipboard(Some(hwnd)) }.map(|_| Open).map_err(|_| Busy)
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

struct Global(HGLOBAL);
impl Global {
    fn new(data: &[u8]) -> Option<Self> {
        unsafe {
            let g = Self(GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).ok()?);
            let p = GlobalLock(g.0) as *mut u8;
            if p.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = GlobalUnlock(g.0);
            Some(g)
        }
    }
}
impl Drop for Global {
    fn drop(&mut self) {
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}

fn has(format: u32) -> bool {
    format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Presta los bytes de un formato mientras el portapapeles está abierto.
fn with_data<T>(format: u32, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(h);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() || size == 0 {
            return None;
        }
        let r = f(std::slice::from_raw_parts(p, size));
        let _ = GlobalUnlock(h);
        Some(r)
    }
}

enum Raw {
    Ready(ClipContent),
    Dib(Vec<u8>),
}

/// Archivos, luego texto (Office también adjunta una foto del texto) y al final imagen.
fn read_raw() -> Option<Raw> {
    let (files, text) = (CF_HDROP.0 as u32, CF_UNICODETEXT.0 as u32);
    if has(files) {
        let h = unsafe { GetClipboardData(files) }.ok()?;
        let paths = hdrop_paths(HDROP(h.0));
        if !paths.is_empty() {
            return Some(Raw::Ready(ClipContent::Files(paths)));
        }
    }
    if has(text) {
        // Los bloques globales están alineados a 8 o más.
        let c = with_data(text, |d| formats::parse_text(unsafe { std::slice::from_raw_parts(d.as_ptr() as *const u16, d.len() / 2) })).flatten();
        if let Some(c) = c {
            return Some(Raw::Ready(c));
        }
    }
    // De los dos formatos, el que la app puso (aparece primero); el otro lo sintetiza Windows y pierde el alfa.
    let (dib, dibv5) = (CF_DIB.0 as u32, CF_DIBV5.0 as u32);
    let mut format = 0;
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            return None;
        }
        if format == dib || format == dibv5 {
            return with_data(format, |d| (d.len() <= formats::MAX_IMAGE + 4096).then(|| Raw::Dib(d.to_vec()))).flatten();
        }
    }
}

/// Vacío si son demasiados: recortar la lista devolvería otra cosa al pegar.
pub fn hdrop_paths(h: HDROP) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    unsafe {
        let n = DragQueryFileW(h, u32::MAX, None);
        if n as usize > formats::MAX_FILES {
            return Vec::new();
        }
        (0..n)
            .filter_map(|i| {
                let len = DragQueryFileW(h, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(h, i, Some(&mut buf)) as usize;
                (got > 0).then(|| std::ffi::OsString::from_wide(&buf[..got.min(len)]).into())
            })
            .collect()
    }
}
