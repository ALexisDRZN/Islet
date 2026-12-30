//! Piezas pequeñas: identificadores que se cierran solos, evento de parada, apartamento COM y espera de WinRT.
use std::future::{Future, IntoFuture};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use windows::core::{Error, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_ABORT, HANDLE};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT};
use windows::Win32::System::Threading::{CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

/// HANDLE que se cierra solo.
pub struct Handle(pub HANDLE);
// Un HANDLE de proceso, evento o tubería se puede usar desde cualquier hilo.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() { unsafe { let _ = CloseHandle(self.0); } }
    }
}

/// Evento de reinicio manual sin nombre.
pub fn event() -> Result<Handle> { Ok(Handle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?)) }
pub fn signal(event: &Handle) { unsafe { let _ = SetEvent(event.0); } }

/// Espera a que termine un hilo, salvo que sea el actual: soltar un servicio desde su propio aviso no debe colgarse.
pub fn join(thread: &mut Option<JoinHandle<()>>) {
    if let Some(t) = thread.take().filter(|t| t.thread().id() != thread::current().id()) { let _ = t.join(); }
}

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Ruta del ejecutable de un proceso.
pub fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        // Máximo de Windows: con rutas largas activadas pasan de 260.
        let mut buffer = vec![0u16; 32_768];
        let mut len = buffer.len() as u32;
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len).ok()?;
        Some(String::from_utf16_lossy(&buffer[..len as usize]))
    }
}

pub struct Com(bool);
impl Com {
    pub fn enter(kind: COINIT) -> Self { Self(unsafe { CoInitializeEx(None, kind) }.is_ok()) }
}
impl Drop for Com {
    fn drop(&mut self) { if self.0 { unsafe { CoUninitialize() } } }
}

struct Unpark(Thread);
impl Wake for Unpark {
    fn wake(self: Arc<Self>) { self.0.unpark(); }
}

/// Espera una operación de WinRT con límite, para que un servicio colgado no bloquee el cierre.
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
