//! El hilo: espera órdenes, la próxima hora que importa, un cambio de zona horaria o el regreso de la suspensión.
use crate::{
    calendar::{Done, Job, Net},
    core::{Cmd, Core, Wake},
    time::{Now, Zone},
    Callback,
};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc, Mutex, MutexGuard, Once, PoisonError, Weak,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED},
        System::{
            Power::{PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS},
            Registry::{RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET},
            Threading::{CreateEventW, CreateWaitableTimerExW, SetEvent, SetWaitableTimer, WaitForMultipleObjects, INFINITE, SYNCHRONIZATION_SYNCHRONIZE, TIMER_MODIFY_STATE},
        },
        UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC},
    },
};

/// Evento o temporizador de Windows.
struct Handle(HANDLE);
// SAFETY: los eventos del núcleo se usan desde cualquier hilo.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Handle {
    fn event() -> windows::core::Result<Self> {
        Ok(Self(unsafe { CreateEventW(None, false, false, None)? }))
    }
    fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Shared {
    cmds: Mutex<Vec<(Now, Cmd)>>,
    done: Mutex<Vec<Done>>,
    /// El hilo de lectura terminó.
    idle: AtomicBool,
    resumed: AtomicBool,
    stop: AtomicBool,
    wake: Handle,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Shared {
    pub fn new() -> std::io::Result<Self> {
        let wake = Handle::event().map_err(std::io::Error::other)?;
        Ok(Self { cmds: Mutex::default(), done: Mutex::default(), idle: AtomicBool::new(false), resumed: AtomicBool::new(false), stop: AtomicBool::new(false), wake })
    }
    /// La hora se toma aquí: una pausa vale desde que se pulsó, no desde que el hilo la atiende.
    pub fn send(&self, c: Cmd) {
        if matches!(c, Cmd::Stop) {
            self.stop.store(true, SeqCst);
        }
        lock(&self.cmds).push((Now::read(), c));
        self.wake.set();
    }
}

/// Avisa cuando cambia la zona horaria de Windows.
struct ZoneWatch {
    key: HKEY,
    event: Handle,
}
impl ZoneWatch {
    fn new() -> Option<Self> {
        let event = Handle::event().ok()?;
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Control\\TimeZoneInformation"), None, KEY_NOTIFY, &mut key) }.ok().ok()?;
        let me = Self { key, event };
        me.arm().then_some(me)
    }
    fn arm(&self) -> bool {
        unsafe { RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(self.event.0), true) }.is_ok()
    }
}
impl Drop for ZoneWatch {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.key) };
    }
}

static LISTENERS: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());
unsafe extern "system" fn on_power(_: *const c_void, kind: u32, _: *const c_void) -> u32 {
    if kind == PBT_APMRESUMEAUTOMATIC {
        let live: Vec<_> = lock(&LISTENERS).iter().filter_map(Weak::upgrade).collect();
        for s in live {
            s.resumed.store(true, SeqCst);
            s.wake.set();
        }
    }
    0
}
/// Un solo registro por proceso que nunca se retira: así no hay carrera entre soltar el servicio y un aviso en curso.
fn watch_power(s: &Arc<Shared>) {
    static ONCE: Once = Once::new();
    let mut l = lock(&LISTENERS);
    l.retain(|w| w.strong_count() > 0);
    l.push(Arc::downgrade(s));
    drop(l);
    ONCE.call_once(|| {
        let p = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() };
        let mut h = std::ptr::null_mut();
        // SAFETY: Windows copia los parámetros; la función es estática.
        let _ = unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, HANDLE(&p as *const _ as *mut c_void), &mut h) };
    });
}

fn read_calendars(jobs: Vec<Job>, net: Net, zone: Zone, shared: Arc<Shared>) -> Option<JoinHandle<()>> {
    let s = shared.clone();
    let work = move || {
        for j in jobs {
            let broken = j.broken();
            let cancelled = || s.stop.load(SeqCst);
            // Archivos ajenos: un tropiezo del lector no puede llevarse las notas ni las alarmas.
            match catch_unwind(AssertUnwindSafe(|| j.run(&net, &zone, Now::read().secs(), &cancelled))) {
                Ok(Some(d)) => lock(&s.done).push(d),
                Ok(None) => break,
                Err(_) => lock(&s.done).push(broken),
            }
        }
        s.idle.store(true, SeqCst);
        s.wake.set();
    };
    let t = thread::Builder::new().name("islet-calendario".into()).spawn(work).ok();
    if t.is_none() {
        shared.idle.store(true, SeqCst);
        shared.wake.set();
    }
    t
}

/// Milisegundos hasta `at`, hacia arriba para no despertar antes de tiempo.
fn until(at: Instant, now: Instant) -> u32 {
    let d = at.saturating_duration_since(now);
    (d.as_micros().div_ceil(1000)).min(INFINITE as u128 - 1) as u32
}

pub fn run(dir: &Path, shared: &Arc<Shared>, callback: &Callback, net: Net) {
    watch_power(shared);
    let zone_watch = ZoneWatch::new();
    // Con hora absoluta: tras una suspensión o un cambio de hora, Windows lo dispara de inmediato.
    let timer = unsafe { CreateWaitableTimerExW(None, None, 0, SYNCHRONIZATION_SYNCHRONIZE.0 | TIMER_MODIFY_STATE.0) }.ok().map(Handle);
    let mut core = Core::new(dir, Box::new(Zone::system), Now::read());
    let mut reader: Option<JoinHandle<()>> = None;
    let mut zone_changed = false;
    loop {
        // Antes de tomar la hora: una orden no puede ser posterior a ella.
        let cmds = std::mem::take(&mut *lock(&shared.cmds));
        let idle = shared.idle.swap(false, SeqCst);
        let done = std::mem::take(&mut *lock(&shared.done));
        let now = Now::read();
        if idle {
            core.jobs_finished();
        }
        core.step(now, cmds, done, std::mem::take(&mut zone_changed), shared.resumed.swap(false, SeqCst)).into_iter().for_each(|e| callback(e));
        if core.stopping() {
            break;
        }
        let jobs = core.jobs(now);
        if !jobs.is_empty() {
            reader = read_calendars(jobs, net.clone(), core.zone().clone(), shared.clone());
        }

        let Wake { wall, mono } = core.next(now);
        let now = Now::read();
        let mut timeout = mono.map_or(INFINITE, |m| until(m, now.mono));
        let mut handles = vec![shared.wake.0];
        let zone_at = zone_watch.as_ref().map(|z| {
            handles.push(z.event.0);
            handles.len() - 1
        });
        if let Some(w) = wall {
            // Unidades de 100 ns desde 1601.
            let due = w.saturating_add(11_644_473_600_000).saturating_mul(10_000).max(1);
            match &timer {
                Some(t) if unsafe { SetWaitableTimer(t.0, &due, 0, None, None, false) }.is_ok() => handles.push(t.0),
                _ => timeout = timeout.min((w - now.wall).clamp(1, 60_000) as u32),
            }
        }
        let r = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if r == WAIT_FAILED {
            // No debería ocurrir; sin esta pausa el hilo giraría sin parar.
            thread::sleep(Duration::from_secs(1));
        } else if zone_at == Some(r.0 as usize) {
            zone_changed = true;
            zone_watch.as_ref().map(ZoneWatch::arm);
        }
    }
    // Lo guardado ya está a salvo. Un disco de red colgado no puede retener el cierre.
    if let Some(t) = reader {
        let end = Instant::now() + Duration::from_secs(3);
        while !t.is_finished() && Instant::now() < end {
            thread::sleep(Duration::from_millis(3));
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
