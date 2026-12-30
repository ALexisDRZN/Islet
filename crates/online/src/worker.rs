//! Un hilo dormido que atiende el encargo más reciente: uno nuevo cancela al anterior.
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

struct State<J> {
    stop: bool,
    /// Cambia con cada encargo; lo que esté en curso compara con el suyo.
    epoch: u64,
    job: Option<J>,
}
struct Shared<J> {
    state: Mutex<State<J>>,
    wake: Condvar,
}
impl<J> Shared<J> {
    fn lock(&self) -> MutexGuard<'_, State<J>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Worker<J> {
    shared: Arc<Shared<J>>,
    thread: Option<JoinHandle<()>>,
}

/// Lo que ve un encargo mientras corre.
pub(crate) struct Turn<'a> {
    cancelled: &'a dyn Fn() -> bool,
    sleep: &'a dyn Fn(Duration),
}
impl Turn<'_> {
    pub fn cancelled(&self) -> bool {
        (self.cancelled)()
    }
    /// Pausa que se corta si llega otro encargo; `false` si se canceló.
    pub fn sleep(&self, d: Duration) -> bool {
        (self.sleep)(d);
        !self.cancelled()
    }
}

/// Las esperas de Windows no cuentan el tiempo suspendido: se mira el reloj cada tanto.
const SLICE: Duration = Duration::from_secs(300);

impl<J: Clone + Send + 'static> Worker<J> {
    /// `run` puede pedir que se repita el mismo encargo pasado un tiempo.
    pub fn spawn(name: &str, mut run: impl FnMut(&J, &Turn) -> Option<Duration> + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared { state: Mutex::new(State::<J> { stop: false, epoch: 0, job: None }), wake: Condvar::new() });
        let s = shared.clone();
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
            let mut done = 0;
            let mut again: Option<(SystemTime, Duration)> = None;
            loop {
                let (job, epoch) = {
                    let mut g = s.lock();
                    loop {
                        if g.stop {
                            return;
                        }
                        let left = again.map(|(from, d)| d.saturating_sub(from.elapsed().unwrap_or_default()));
                        match &g.job {
                            Some(j) if g.epoch != done || left == Some(Duration::ZERO) => break (j.clone(), g.epoch),
                            Some(_) if left.is_some() => g = s.wake.wait_timeout(g, left.unwrap_or(SLICE).min(SLICE)).unwrap_or_else(PoisonError::into_inner).0,
                            _ => g = s.wake.wait(g).unwrap_or_else(PoisonError::into_inner),
                        }
                    }
                };
                let gone = |g: &State<J>| g.stop || g.epoch != epoch;
                let cancelled = || gone(&s.lock());
                let sleep = |d: Duration| {
                    let end = Instant::now() + d;
                    let mut g = s.lock();
                    while !gone(&g) {
                        let left = end.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        g = s.wake.wait_timeout(g, left).unwrap_or_else(PoisonError::into_inner).0;
                    }
                };
                done = epoch;
                again = run(&job, &Turn { cancelled: &cancelled, sleep: &sleep }).map(|d| (SystemTime::now(), d));
            }
        })?;
        Ok(Self { shared, thread: Some(thread) })
    }
    /// `None` olvida el encargo y cancela lo que esté en curso.
    pub fn set(&self, job: Option<J>) {
        self.with(|_| job);
    }
    /// Repite ya el encargo vigente.
    pub fn again(&self) {
        self.with(|j| j);
    }
    fn with(&self, f: impl FnOnce(Option<J>) -> Option<J>) {
        let mut g = self.shared.lock();
        g.epoch += 1;
        g.job = f(g.job.take());
        drop(g);
        self.shared.wake.notify_all();
    }
}
impl<J> Drop for Worker<J> {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(t) = self.thread.take() {
            // Si se suelta desde el propio callback, ese hilo termina solo al volver.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn el_ultimo_encargo_gana() {
        let (tx, rx) = channel();
        let w = Worker::spawn("prueba", move |j: &i32, t| {
            let _ = tx.send((*j, t.sleep(MS * 300)));
            None
        })
        .unwrap();
        w.set(Some(1));
        std::thread::sleep(MS * 40);
        w.set(Some(2));
        assert_eq!(rx.recv_timeout(MS * 200).unwrap(), (1, false));
        assert_eq!(rx.recv_timeout(MS * 900).unwrap(), (2, true));
        assert!(rx.recv_timeout(MS * 400).is_err(), "sin encargo nuevo no se repite");
        w.again();
        assert_eq!(rx.recv_timeout(MS * 900).unwrap(), (2, true));
        w.set(Some(3));
        std::thread::sleep(MS * 40);
        let t = Instant::now();
        drop(w);
        assert!(t.elapsed() < MS * 200, "soltarlo no espera al encargo");
    }
    #[test]
    fn se_repite_hasta_olvidarlo() {
        let (tx, rx) = channel();
        let w = Worker::spawn("prueba", move |_: &(), _| {
            let _ = tx.send(());
            Some(MS * 10)
        })
        .unwrap();
        w.set(Some(()));
        for _ in 0..3 {
            rx.recv_timeout(MS * 500).unwrap();
        }
        w.set(None);
        while rx.recv_timeout(MS * 100).is_ok() {}
        assert!(rx.recv_timeout(MS * 100).is_err());
    }
}
