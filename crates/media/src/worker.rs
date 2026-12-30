//! Hilo de servicio con cola de mensajes, apartamento COM, espera de operaciones asíncronas y agrupado de ráfagas.
use std::future::{Future, IntoFuture};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use windows::core::{Error, Result, PWSTR};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};

/// Lo que recibe el hilo: su cola, un emisor para los avisos de Windows y la señal de parada.
pub struct Link<M> {
    pub tx: Sender<M>,
    pub rx: Receiver<M>,
    pub stop: Stop,
}

#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);
impl Stop {
    pub fn is_set(&self) -> bool { self.0.load(Ordering::Acquire) }
}

pub struct Worker<M> {
    tx: Sender<M>,
    stop: Stop,
    thread: Option<JoinHandle<()>>,
}

/// Mensaje vacío que despierta al hilo para que vea la señal de parada.
pub trait Wakeup { const WAKE: Self; }

impl<M: Wakeup + Send + 'static> Worker<M> {
    pub fn spawn(name: &str, body: impl FnOnce(Link<M>) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let stop = Stop::default();
        let link = Link { tx: tx.clone(), rx, stop: stop.clone() };
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            // Se declara antes que nada para que se suelte después de todos los objetos COM.
            let _com = Com::enter();
            body(link);
        });
        Self { tx, stop, thread: thread.ok() }
    }
}
impl<M> Worker<M> {
    pub fn send(&self, msg: M) { let _ = self.tx.send(msg); }
}
impl<M: Wakeup> Worker<M> {
    pub fn stop(&self) {
        self.stop.0.store(true, Ordering::Release);
        self.send(M::WAKE);
    }
}
impl<M> Drop for Worker<M> {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

struct Com(bool);
impl Com {
    fn enter() -> Self { Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok()) }
}
impl Drop for Com {
    fn drop(&mut self) { if self.0 { unsafe { CoUninitialize() } } }
}

impl<M> Link<M> {
    /// Espera un mensaje hasta `deadline` (o para siempre) y se lleva los que ya estén en la cola.
    pub fn next_batch(&self, deadline: Option<Instant>) -> Vec<M> {
        let first = match deadline {
            None => self.rx.recv().ok(),
            Some(at) => self.rx.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
        };
        first.into_iter().chain(self.rx.try_iter()).collect()
    }
}

/// Agrupa ráfagas: vence tras `quiet` sin avisos nuevos, pero nunca más tarde que `max` desde el primero.
pub struct Debounce { quiet: Duration, max: Duration, first: Option<Instant>, due: Option<Instant> }
impl Debounce {
    pub fn new(quiet: Duration, max: Duration) -> Self { Self { quiet, max, first: None, due: None } }
    pub fn touch(&mut self, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + self.quiet).min(first + self.max));
    }
    pub fn due(&self) -> Option<Instant> { self.due }
    /// True una sola vez cuando ya toca actualizar.
    pub fn take(&mut self, now: Instant) -> bool {
        let ready = self.due.is_some_and(|d| now >= d);
        if ready { self.first = None; self.due = None; }
        ready
    }
}

pub fn earliest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) }
}

struct Unpark(Thread);
impl Wake for Unpark {
    fn wake(self: Arc<Self>) { self.0.unpark(); }
}

/// Espera una operación de WinRT con límite: una app colgada no debe dejar colgado este hilo ni el cierre.
pub fn wait<T>(op: impl IntoFuture<Output = Result<T>>, limit: Duration, stop: &Stop) -> Result<T> {
    let mut op = pin!(op.into_future());
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let deadline = Instant::now() + limit;
    loop {
        if let Poll::Ready(result) = op.as_mut().poll(&mut cx) { return result; }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stop.is_set() { return Err(Error::from_hresult(E_ABORT)); }
        thread::park_timeout(left.min(Duration::from_millis(100)));
    }
}

/// Copia un texto que Windows reservó con CoTaskMemAlloc y lo libera.
pub fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() { return String::new(); }
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn agrupa_rafagas_con_tope() {
        let t = Instant::now();
        let mut d = Debounce::new(50 * MS, 120 * MS);
        assert!(!d.take(t));
        d.touch(t);
        assert!(!d.take(t + 49 * MS));
        d.touch(t + 40 * MS);
        assert_eq!(d.due(), Some(t + 90 * MS));
        d.touch(t + 80 * MS);
        d.touch(t + 110 * MS);
        assert_eq!(d.due(), Some(t + 120 * MS), "no se aplaza para siempre");
        assert!(d.take(t + 120 * MS));
        assert!(!d.take(t + 500 * MS), "solo una vez");
    }

    #[test]
    fn la_espera_tiene_limite_y_se_puede_cancelar() {
        let t = Instant::now();
        assert!(wait(std::future::pending::<Result<()>>(), 30 * MS, &Stop::default()).is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
        let stop = Stop::default();
        stop.0.store(true, Ordering::Release);
        assert!(wait(std::future::pending::<Result<()>>(), Duration::from_secs(60), &stop).is_err());
        assert_eq!(wait(std::future::ready(Ok(7)), MS, &stop).ok(), Some(7));
    }

    #[test]
    fn el_hilo_termina_al_soltarlo() {
        struct Nada;
        impl Wakeup for Nada { const WAKE: Self = Nada; }
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let w = Worker::spawn("prueba", move |link: Link<Nada>| {
            while !link.stop.is_set() { link.next_batch(None); }
            flag.store(true, Ordering::Release);
        });
        w.stop();
        drop(w);
        assert!(done.load(Ordering::Acquire));
    }
}
