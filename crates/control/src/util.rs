//! Hilo de servicio con cola, espera de WinRT, avisos de objetos del núcleo, reloj absoluto y estado en disco.
use serde::{de::DeserializeOwned, Serialize};
use std::ffi::c_void;
use std::future::{Future, IntoFuture};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{Error, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_ABORT, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Emisor hacia el hilo de un servicio; `None` en la cola significa parar.
pub struct Mail<M>(Sender<Option<M>>);
impl<M> Clone for Mail<M> { fn clone(&self) -> Self { Self(self.0.clone()) } }
impl<M> Mail<M> {
    pub fn send(&self, msg: M) { let _ = self.0.send(Some(msg)); }
}

pub struct Link<M> { pub mail: Mail<M>, rx: Receiver<Option<M>>, pub stop: Arc<AtomicBool> }
impl<M> Link<M> {
    /// Espera un mensaje hasta `deadline` (o para siempre) y se lleva los que ya estén en la cola. None: hay que terminar.
    pub fn next(&self, deadline: Option<Instant>) -> Option<Vec<M>> {
        let first = match deadline {
            None => Some(self.rx.recv().ok()?),
            Some(at) => self.rx.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
        };
        let batch = first.into_iter().chain(self.rx.try_iter()).flatten().collect();
        (!self.stop.load(Ordering::Acquire)).then_some(batch)
    }
}

pub struct Worker<M> { pub mail: Mail<M>, stop: Arc<AtomicBool>, thread: Option<JoinHandle<()>> }
impl<M: Send + 'static> Worker<M> {
    /// Si `body` falla con un pánico se pierde ese servicio, no el programa; lo que restauran sus `Drop` se restaura igual.
    pub fn spawn(name: &str, body: impl FnOnce(Link<M>) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let (mail, stop) = (Mail(tx), Arc::new(AtomicBool::new(false)));
        let link = Link { mail: mail.clone(), rx, stop: stop.clone() };
        let thread = thread::Builder::new().name(format!("islet-{name}")).spawn(move || {
            let _com = Com::enter(COINIT_MULTITHREADED);
            let _ = catch_unwind(AssertUnwindSafe(|| body(link)));
        });
        Self { mail, stop, thread: thread.ok() }
    }
}
impl<M> Drop for Worker<M> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.mail.0.send(None);
        // Soltar el servicio desde su propio aviso no debe colgarse.
        if let Some(t) = self.thread.take().filter(|t| t.thread().id() != thread::current().id()) { let _ = t.join(); }
    }
}

pub struct Com(bool);
impl Com { pub fn enter(kind: COINIT) -> Self { Self(unsafe { CoInitializeEx(None, kind) }.is_ok()) } }
impl Drop for Com { fn drop(&mut self) { if self.0 { unsafe { CoUninitialize() } } } }

/// HANDLE que se cierra solo.
pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
impl Drop for Handle { fn drop(&mut self) { if !self.0.is_invalid() { let _ = unsafe { CloseHandle(self.0) }; } } }

/// Agrupa ráfagas: vence tras `quiet` sin avisos nuevos, pero nunca más tarde que `max` desde el primero.
pub struct Debounce { quiet: Duration, max: Duration, first: Option<Instant>, due: Option<Instant> }
impl Debounce {
    pub fn new(quiet_ms: u64, max_ms: u64) -> Self { Self { quiet: Duration::from_millis(quiet_ms), max: Duration::from_millis(max_ms), first: None, due: None } }
    pub fn touch(&mut self) {
        let now = Instant::now();
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + self.quiet).min(first + self.max));
    }
    pub fn due(&self) -> Option<Instant> { self.due }
    /// True una sola vez cuando ya toca actualizar.
    pub fn take(&mut self) -> bool {
        let ready = self.due.is_some_and(|d| Instant::now() >= d);
        if ready { (self.first, self.due) = (None, None); }
        ready
    }
}
pub fn earliest(times: impl IntoIterator<Item = Option<Instant>>) -> Option<Instant> { times.into_iter().flatten().min() }

/// Espera cada vez más larga entre reintentos.
pub struct Backoff { first: Duration, max: Duration, tries: u32 }
impl Backoff {
    pub fn new(first_ms: u64, max_ms: u64) -> Self { Self { first: Duration::from_millis(first_ms), max: Duration::from_millis(max_ms), tries: 0 } }
    pub fn next(&mut self) -> Instant {
        let pause = (self.first * 2u32.pow(self.tries.min(16))).min(self.max);
        self.tries += 1;
        Instant::now() + pause
    }
    pub fn reset(&mut self) { self.tries = 0; }
}

struct Unpark(Thread);
impl Wake for Unpark { fn wake(self: Arc<Self>) { self.0.unpark(); } }

/// Espera una operación de WinRT con límite, para que un servicio colgado de Windows no bloquee el cierre.
pub fn wait<T>(op: impl IntoFuture<Output = Result<T>>, limit: Duration, stop: &AtomicBool) -> Result<T> {
    let mut op = pin!(op.into_future());
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let deadline = Instant::now() + limit;
    loop {
        if let Poll::Ready(result) = op.as_mut().poll(&mut cx) { return result; }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stop.load(Ordering::Acquire) { return Err(Error::from_hresult(E_ABORT)); }
        thread::park_timeout(left.min(Duration::from_millis(100)));
    }
}

type Call = Box<dyn Fn() + Send + Sync>;

/// Llama a `f`, desde un hilo de Windows, cada vez que `object` se activa (o una sola vez, para un proceso que termina).
pub struct Watched { wait: HANDLE, _call: Box<Call>, _object: Handle }
unsafe impl Send for Watched {}
impl Watched {
    pub fn new(object: Handle, once: bool, f: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        unsafe extern "system" fn fired(context: *mut c_void, _: u8) { unsafe { (*context.cast::<Call>())(); } }
        let call: Box<Call> = Box::new(Box::new(f));
        let mut wait = HANDLE::default();
        let flags = if once { WT_EXECUTEONLYONCE } else { WT_EXECUTEDEFAULT };
        unsafe { RegisterWaitForSingleObject(&mut wait, object.0, Some(fired), Some((&raw const *call).cast()), INFINITE, flags)?; }
        Ok(Self { wait, _call: call, _object: object })
    }
    /// Como `new`, con un evento de reinicio automático recién creado, que se entrega a `arm` para que alguien lo active.
    pub fn event(arm: impl FnOnce(HANDLE) -> bool, f: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let event = Handle(unsafe { CreateEventW(None, false, false, PCWSTR::null())? });
        if !arm(event.0) { return Err(Error::from_hresult(E_ABORT)); }
        Self::new(event, false, f)
    }
}
impl Drop for Watched {
    // INVALID_HANDLE_VALUE: esperar a que termine la llamada en curso antes de soltar `_call`.
    fn drop(&mut self) { let _ = unsafe { UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE)) }; }
}

/// Alarma a una hora del reloj: cuenta también el tiempo que la PC pasa suspendida y sigue los cambios de hora.
pub struct Alarm { timer: PTP_TIMER, _call: Box<Call> }
unsafe impl Send for Alarm {}
impl Alarm {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        unsafe extern "system" fn fired(_: PTP_CALLBACK_INSTANCE, context: *mut c_void, _: PTP_TIMER) { unsafe { (*context.cast::<Call>())(); } }
        let call: Box<Call> = Box::new(Box::new(f));
        let timer = unsafe { CreateThreadpoolTimer(Some(fired), Some((&raw const *call).cast_mut().cast()), None)? };
        Ok(Self { timer, _call: call })
    }
    pub fn set(&self, at: Option<SystemTime>) {
        let due = at.map(|at| {
            let ticks = file_ticks(at);
            FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
        });
        unsafe { SetThreadpoolTimer(self.timer, due.as_ref().map(|d| d as *const _), 0, None); }
    }
}
impl Drop for Alarm {
    fn drop(&mut self) {
        self.set(None);
        unsafe { WaitForThreadpoolTimerCallbacks(self.timer, true); CloseThreadpoolTimer(self.timer); }
    }
}
/// Intervalos de 100 ns desde 1601.
fn file_ticks(at: SystemTime) -> u64 {
    116_444_736_000_000_000 + (at.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() / 100) as u64
}

/// Lo que hay que deshacer si el programa muere. Mientras exista el archivo, hay algo pendiente.
pub struct Pending { path: PathBuf }
impl Pending {
    pub fn new(dir: &Path, file: &str) -> Self { Self { path: dir.join(file) } }
    /// Un archivo dañado se aparta y se trata como si no hubiera nada.
    pub fn load<T: DeserializeOwned>(&self) -> Option<T> {
        let bytes = islet_core::files::read(&self.path).ok()??;
        serde_json::from_slice(&bytes).inspect_err(|_| if islet_core::files::back_up(&self.path).is_ok() { self.clear(); }).ok()
    }
    pub fn save<T: Serialize>(&self, value: &T) -> std::result::Result<(), String> {
        let data = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        islet_core::files::write_atomic(&self.path, &data).map_err(|e| format!("No se pudo guardar el estado anterior: {e}"))
    }
    pub fn clear(&self) { let _ = std::fs::remove_file(&self.path); }
}

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
/// Texto de un búfer de Windows, hasta el primer cero.
pub fn text(buffer: &[u16]) -> String { String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or_default()) }
/// Copia un texto que Windows reservó con CoTaskMemAlloc y lo libera.
pub fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() { return String::new(); }
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Abre una página de Configuración. El Shell quiere un apartamento STA y puede tardar: va en un hilo de usar y tirar.
pub fn open_settings(uri: &'static str) {
    let _ = thread::Builder::new().name("islet-abrir".into()).spawn(move || {
        let _com = Com::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let uri = wide(uri);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(uri.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default()
        };
        let _ = unsafe { ShellExecuteExW(&mut info) };
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// Carpeta temporal que se borra sola.
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("islet-control-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn el_hilo_atiende_la_cola_y_termina_al_soltarlo() {
        let sum = Arc::new(AtomicU32::new(0));
        let total = sum.clone();
        let w = Worker::spawn("prueba", move |link: Link<u32>| {
            while let Some(batch) = link.next(None) { for n in batch { total.fetch_add(n, Ordering::SeqCst); } }
            total.fetch_add(100, Ordering::SeqCst);
        });
        w.mail.send(1);
        w.mail.send(2);
        thread::sleep(Duration::from_millis(100));
        drop(w);
        assert_eq!(sum.load(Ordering::SeqCst), 103);
    }
    #[test]
    fn un_panico_no_impide_cerrar() {
        let w = Worker::spawn("panico", |_: Link<()>| panic!("a propósito"));
        drop(w);
    }
    #[test]
    fn la_alarma_suena_a_su_hora_y_se_puede_quitar() {
        let hits = Arc::new(AtomicU32::new(0));
        let h = hits.clone();
        let alarm = Alarm::new(move || { h.fetch_add(1, Ordering::SeqCst); }).unwrap();
        alarm.set(Some(SystemTime::now() + Duration::from_millis(60)));
        alarm.set(None);
        thread::sleep(Duration::from_millis(150));
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        alarm.set(Some(SystemTime::now() + Duration::from_millis(60)));
        thread::sleep(Duration::from_millis(400));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn el_evento_avisa_cada_vez() {
        let hits = Arc::new(AtomicU32::new(0));
        let h = hits.clone();
        let mut raw = HANDLE::default();
        let watched = Watched::event(|e| { raw = e; true }, move || { h.fetch_add(1, Ordering::SeqCst); }).unwrap();
        for _ in 0..2 {
            unsafe { SetEvent(raw).unwrap(); }
            thread::sleep(Duration::from_millis(100));
        }
        drop(watched);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn el_pendiente_danado_se_aparta() {
        let t = Temp::new("pendiente");
        let p = Pending::new(&t.0, "x.json");
        assert_eq!(p.load::<String>(), None);
        p.save(&"hola".to_string()).unwrap();
        assert_eq!(p.load::<String>().as_deref(), Some("hola"));
        std::fs::write(t.0.join("x.json"), b"{").unwrap();
        assert_eq!(p.load::<String>(), None);
        assert!(!t.0.join("x.json").exists() && t.0.join("x.json.bak").exists());
    }
}
