//! Recordatorios (hora de reloj) y cuentas regresivas (tiempo transcurrido), guardados en reminders.json.
use crate::util::{clean, load_json, lock, now_secs, write_atomic, Signal, Worker};
use islet_core::{Event, Reminder, Sink};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::Threading::{
        CreateWaitableTimerExW, SetWaitableTimer, WaitForMultipleObjects, INFINITE, SYNCHRONIZATION_SYNCHRONIZE, TIMER_MODIFY_STATE,
    },
};

const MAX_ITEMS: usize = 200;
const MAX_TEXT: usize = 500;
/// Año 9999: evita desbordes al convertir a la hora de Windows.
const MAX_DUE: u64 = 253_402_300_799;
const MAX_SECS: u64 = 366 * 86_400;
/// Lo ya avisado y nunca atendido se olvida a la semana.
const KEEP_FIRED: u64 = 7 * 86_400;

pub enum Cmd {
    Timer { secs: u64, text: String },
    Reminder { due: u64, text: String },
    Snooze { id: u64, secs: u64 },
    Remove(u64),
    Stop,
}

pub struct Reminders {
    shared: Option<Arc<(Mutex<Vec<Cmd>>, Signal)>>,
    worker: Worker,
}
impl Reminders {
    pub fn start(sink: Sink, file: PathBuf) -> Self {
        let shared = Signal::new().ok().map(|s| Arc::new((Mutex::new(Vec::new()), s)));
        let worker = match shared.clone() {
            Some(s) => Worker::spawn("reminders", move || run(sink, &file, &s.0, &s.1)),
            None => Worker::spawn("reminders", || {}),
        };
        Self { shared, worker }
    }
    pub fn send(&self, c: Cmd) {
        if let Some(s) = &self.shared {
            lock(&s.0).push(c);
            s.1.set();
        }
    }
    pub fn stop(&self) {
        self.send(Cmd::Stop);
    }
    pub fn finish(&mut self, deadline: Instant) {
        self.worker.finish(deadline);
    }
}

/// Ordenados por hora.
struct Store {
    items: Vec<Reminder>,
    last_id: u64,
}
impl Store {
    fn new(mut items: Vec<Reminder>, now: u64) -> Self {
        items.retain(|r| !(r.fired && r.due.saturating_add(KEEP_FIRED) < now));
        items.truncate(MAX_ITEMS);
        let mut last_id = items.iter().map(|r| r.id).max().unwrap_or(0).min(u64::MAX / 2);
        let mut seen = std::collections::HashSet::new();
        for r in &mut items {
            r.due = r.due.min(MAX_DUE);
            r.text = clean(&r.text, MAX_TEXT);
            // Editado a mano: ids repetidos o absurdos se renumeran.
            if r.id > last_id || !seen.insert(r.id) {
                last_id += 1;
                r.id = last_id;
                seen.insert(r.id);
            }
        }
        let mut s = Self { items, last_id };
        s.sort();
        s
    }
    fn sort(&mut self) {
        self.items.sort_by_key(|r| (r.due, r.id));
    }
    fn add(&mut self, due: u64, text: &str, timer_secs: Option<u64>) -> bool {
        if self.items.len() >= MAX_ITEMS {
            return false;
        }
        self.last_id += 1;
        self.items.push(Reminder {
            id: self.last_id,
            text: clean(text, MAX_TEXT),
            due: due.min(MAX_DUE),
            is_timer: timer_secs.is_some(),
            total_secs: timer_secs.unwrap_or(0),
            fired: false,
        });
        self.sort();
        true
    }
    /// Ya avisado: vuelve a sonar dentro de `secs`. Aún pendiente: se alarga `secs`.
    fn snooze(&mut self, id: u64, secs: u64, now: u64) -> bool {
        let secs = secs.clamp(1, MAX_SECS);
        let Some(r) = self.items.iter_mut().find(|r| r.id == id) else { return false };
        let pending = !r.fired && r.due > now;
        r.due = (if pending { r.due } else { now }).saturating_add(secs).min(MAX_DUE);
        if r.is_timer {
            r.total_secs = if pending { r.total_secs.saturating_add(secs) } else { secs };
        }
        r.fired = false;
        self.sort();
        true
    }
    fn remove(&mut self, id: u64) -> bool {
        let n = self.items.len();
        self.items.retain(|r| r.id != id);
        n != self.items.len()
    }
    fn take_due(&mut self, now: u64) -> Vec<Reminder> {
        self.items
            .iter_mut()
            .filter(|r| !r.fired && r.due <= now)
            .map(|r| {
                r.fired = true;
                r.clone()
            })
            .collect()
    }
    fn next_due(&self) -> Option<u64> {
        self.items.iter().filter(|r| !r.fired).map(|r| r.due).min()
    }
    fn next_timer(&self) -> Option<u64> {
        self.items.iter().filter(|r| !r.fired && r.is_timer).map(|r| r.due).min()
    }
    /// Cambiaron la hora del equipo: las cuentas regresivas siguen contando lo mismo.
    fn shift_timers(&mut self, by: i64) -> bool {
        let mut any = false;
        for r in self.items.iter_mut().filter(|r| r.is_timer && !r.fired) {
            r.due = r.due.saturating_add_signed(by).min(MAX_DUE);
            any = true;
        }
        self.sort();
        any
    }
    fn save(&self, file: &Path) -> bool {
        serde_json::to_vec_pretty(&self.items).is_ok_and(|b| write_atomic(file, &b).is_ok())
    }
}

/// Detecta saltos del reloj comparándolo con el tiempo monótono, que en Windows también corre en suspensión.
struct Clock {
    wall: f64,
    mono: Instant,
}
impl Clock {
    fn jump(&mut self, wall: f64, mono: Instant) -> Option<i64> {
        let expected = self.wall + mono.saturating_duration_since(self.mono).as_secs_f64();
        (self.wall, self.mono) = (wall, mono);
        let diff = wall - expected;
        (diff.abs() >= 3.0).then_some(diff.round() as i64)
    }
}
fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Temporizador con hora absoluta: tras una suspensión o un cambio de hora, Windows lo dispara de inmediato.
struct WallTimer(HANDLE);
impl WallTimer {
    fn new() -> Option<Self> {
        unsafe { CreateWaitableTimerExW(None, None, 0, SYNCHRONIZATION_SYNCHRONIZE.0 | TIMER_MODIFY_STATE.0) }.ok().map(Self)
    }
    fn arm(&self, due: u64) -> bool {
        // Unidades de 100 ns desde 1601.
        let t = (due.min(MAX_DUE) as i64 + 11_644_473_600) * 10_000_000;
        unsafe { SetWaitableTimer(self.0, &t, 0, None, None, false) }.is_ok()
    }
}
impl Drop for WallTimer {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn run(sink: Sink, file: &Path, commands: &Mutex<Vec<Cmd>>, signal: &Signal) {
    let (items, writable) = load_json(file);
    let mut store = Store::new(items, now_secs());
    let timer = WallTimer::new();
    let mut clock = Clock { wall: wall(), mono: Instant::now() };
    // El estado inicial se publica, pero no se guarda: así un arranque nunca pisa el archivo.
    sink(Event::Reminders(store.items.clone()));
    let mut changed = false;
    let mut unsaved = false;
    loop {
        // Antes que las órdenes: una cuenta nueva ya nace con la hora corregida.
        if let Some(by) = clock.jump(wall(), Instant::now()) {
            changed |= store.shift_timers(by);
        }
        let mut stop = false;
        for c in std::mem::take(&mut *lock(commands)) {
            changed |= match c {
                Cmd::Timer { secs, text } => {
                    let secs = secs.clamp(1, MAX_SECS);
                    // Hacia arriba: nunca suena antes de tiempo.
                    store.add((wall() + secs as f64).ceil() as u64, &text, Some(secs))
                }
                Cmd::Reminder { due, text } => store.add(due, &text, None),
                Cmd::Snooze { id, secs } => store.snooze(id, secs, now_secs()),
                Cmd::Remove(id) => store.remove(id),
                Cmd::Stop => {
                    stop = true;
                    false
                }
            };
        }
        let due = if stop { Vec::new() } else { store.take_due(now_secs()) };
        if changed || !due.is_empty() {
            unsaved = writable;
            sink(Event::Reminders(store.items.clone()));
            due.into_iter().for_each(|r| sink(Event::ReminderFired(r)));
            changed = false;
        }
        if unsaved {
            unsaved = !store.save(file);
        }
        if stop {
            return;
        }

        let armed = match (store.next_due(), &timer) {
            (Some(due), Some(t)) if t.arm(due) => Some(t.0),
            _ => None,
        };
        let until = |due: u64| Duration::from_secs_f64((due as f64 - wall()).max(0.01)).as_millis() as u32;
        // Con una cuenta activa se despierta cada 5 s para notar si cambiaron la hora hacia atrás.
        let timeout = match (store.next_due(), store.next_timer()) {
            (None, _) => INFINITE,
            (Some(due), _) if armed.is_none() => until(due.min(now_secs() + 1)),
            (_, Some(due)) => until(due.min(now_secs() + 5)),
            _ => INFINITE,
        };
        // El archivo estaba ocupado: se intenta otra vez en un momento.
        let timeout = if unsaved { timeout.min(3000) } else { timeout };
        let handles: Vec<HANDLE> = [Some(signal.handle()), armed].into_iter().flatten().collect();
        let _ = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    use std::sync::mpsc::channel;

    fn r(id: u64, due: u64, is_timer: bool, fired: bool) -> Reminder {
        Reminder { id, text: "x".into(), due, is_timer, total_secs: if is_timer { 60 } else { 0 }, fired }
    }
    #[test]
    fn vencen_una_vez_y_en_orden() {
        let mut s = Store::new(vec![r(1, 50, false, false), r(2, 40, true, false), r(3, 200, false, false), r(4, 10, false, true)], 100);
        assert_eq!(s.take_due(100).iter().map(|r| r.id).collect::<Vec<_>>(), [2, 1]);
        assert!(s.take_due(100).is_empty());
        assert_eq!(s.next_due(), Some(200));
        assert_eq!(s.take_due(200).len(), 1);
        assert_eq!(s.next_due(), None);
    }
    #[test]
    fn posponer() {
        let mut s = Store::new(vec![r(1, 50, true, true), r(2, 500, true, false), r(3, 50, false, true)], 100);
        assert!(s.snooze(1, 300, 100));
        assert!(s.snooze(2, 60, 100));
        assert!(s.snooze(3, 300, 100));
        assert!(!s.snooze(9, 1, 100));
        let get = |id| s.items.iter().find(|r| r.id == id).unwrap();
        assert_eq!((get(1).due, get(1).total_secs, get(1).fired), (400, 300, false));
        assert_eq!((get(2).due, get(2).total_secs), (560, 120));
        assert_eq!((get(3).due, get(3).total_secs, get(3).fired), (400, 0, false));
    }
    #[test]
    fn archivo_editado_a_mano() {
        let now = KEEP_FIRED + 100;
        let s = Store::new(vec![r(5, 10, false, true), r(7, u64::MAX, false, false), r(7, now, false, false), r(u64::MAX, now, false, false)], now);
        assert_eq!(s.items.len(), 3);
        let ids: std::collections::HashSet<_> = s.items.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), 3);
        assert!(s.items.iter().all(|r| r.due <= MAX_DUE && r.id <= s.last_id));
    }
    #[test]
    fn cambio_de_hora() {
        let t0 = Instant::now();
        let mut c = Clock { wall: 1000.0, mono: t0 };
        assert_eq!(c.jump(1010.4, t0 + Duration::from_secs(10)), None);
        assert_eq!(c.jump(1010.4 + 8.0 * 3600.0, t0 + Duration::from_secs(10 + 8 * 3600)), None, "suspensión: ambos avanzan");
        let w = c.wall;
        assert_eq!(c.jump(w - 3599.0, t0 + Duration::from_secs(11 + 8 * 3600)), Some(-3600));

        let mut s = Store::new(vec![r(1, 5000, true, false), r(2, 5000, false, false)], 100);
        assert!(s.shift_timers(-3600));
        let due = |id| s.items.iter().find(|r| r.id == id).unwrap().due;
        assert_eq!((due(1), due(2)), (1400, 5000));
    }
    /// El archivo ocupado al iniciar sesión no debe borrar los recordatorios.
    #[test]
    fn arrancar_con_el_archivo_ocupado() {
        let t = Temp::new("recordatorios-ocupado");
        let file = t.0.join("reminders.json");
        let before = serde_json::to_vec(&vec![r(3, now_secs() + 5000, false, false)]).unwrap();
        std::fs::write(&file, &before).unwrap();
        let h = crate::util::tests::hold(&file);
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let mut s = Reminders::start(Arc::new(move |e| drop(lock(&tx).send(e))), file.clone());
        std::thread::sleep(Duration::from_millis(80));
        drop(h);
        let Event::Reminders(v) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(v.len(), 1);
        s.stop();
        s.finish(Instant::now() + Duration::from_secs(2));
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }
    #[test]
    fn hilo_dispara_guarda_y_recupera_lo_vencido() {
        let t = Temp::new("recordatorios");
        let file = t.0.join("reminders.json");
        std::fs::write(&file, serde_json::to_vec(&vec![r(3, now_secs() - 50, false, false)]).unwrap()).unwrap();
        let start = || {
            let (tx, rx) = channel();
            let tx = Mutex::new(tx);
            let sink: Sink = Arc::new(move |e| {
                if let Event::ReminderFired(r) = e {
                    let _ = lock(&tx).send(r);
                }
            });
            (Reminders::start(sink, file.clone()), rx)
        };
        let end = |mut r: Reminders| {
            r.stop();
            let at = Instant::now();
            r.finish(at + Duration::from_secs(2));
            assert!(at.elapsed() < Duration::from_millis(500));
        };
        let wait = Duration::from_secs(5);
        let (s, rx) = start();
        assert_eq!(rx.recv_timeout(wait).unwrap().id, 3, "lo vencido suena al arrancar");
        let at = Instant::now();
        s.send(Cmd::Timer { secs: 1, text: " té ".into() });
        let fired = rx.recv_timeout(wait).unwrap();
        assert_eq!((fired.text.as_str(), fired.is_timer, fired.total_secs), ("té", true, 1));
        assert!((0.99..2.5).contains(&at.elapsed().as_secs_f64()), "{:?}", at.elapsed());
        s.send(Cmd::Reminder { due: now_secs() + 1, text: "hora".into() });
        assert_eq!(rx.recv_timeout(wait).unwrap().text, "hora", "temporizador de hora absoluta");
        s.send(Cmd::Timer { secs: 600, text: "largo".into() });
        end(s);

        let (s, rx) = start();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "lo ya avisado no se repite");
        end(s);
        let saved: Vec<Reminder> = load_json(&file).0;
        assert_eq!(saved.iter().filter(|r| r.fired).count(), 3);
        assert_eq!(saved.last().unwrap().text, "largo");
    }
}
