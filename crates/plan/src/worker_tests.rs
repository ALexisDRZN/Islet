use super::*;
use crate::{disk::tests::Temp, AlarmSpec, Phase, Plan, PlanEvent, PomodoroSettings, Status};
use islet_net::{Fail, NetError};
use std::sync::mpsc::{channel, Receiver};

const LONG: Duration = Duration::from_secs(10);

fn start(t: &Temp, net: Net) -> (Plan, Receiver<PlanEvent>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let cb: Callback = Arc::new(move |e| drop(lock(&tx).send(e)));
    (Plan::start_in(&t.0, cb, net).unwrap(), rx)
}
fn no_net() -> Net {
    Arc::new(|_, _, _| Err(Fail::Error(NetError::Offline)))
}
fn wait<T>(rx: &Receiver<PlanEvent>, f: impl Fn(PlanEvent) -> Option<T>) -> T {
    let end = Instant::now() + LONG;
    loop {
        if let Some(t) = f(rx.recv_timeout(end.saturating_duration_since(Instant::now())).expect("no llegó el evento")) {
            return t;
        }
    }
}
#[test]
fn guarda_al_salir_y_cierra_rapido() {
    let t = Temp::new("hilo");
    let (p, rx) = start(&t, no_net());
    wait(&rx, |e| matches!(e, PlanEvent::Calendar(_)).then_some(()));
    let id = p.create_note("a");
    p.edit_note(id, "última tecla");
    let at = Instant::now();
    drop(p);
    assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());
    assert!(std::fs::read_to_string(t.0.join("notes.json")).unwrap().contains("última tecla"));
}
#[test]
fn guarda_solo() {
    let t = Temp::new("solo");
    let (p, _rx) = start(&t, no_net());
    p.create_note("sola");
    let (f, end) = (t.0.join("notes.json"), Instant::now() + LONG);
    while !f.exists() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn cronometro_preciso_aunque_el_hilo_tarde() {
    let t = Temp::new("crono");
    let (p, rx) = start(&t, no_net());
    let a = Instant::now();
    p.start_stopwatch();
    thread::sleep(Duration::from_millis(300));
    p.lap_stopwatch();
    p.pause_stopwatch();
    let real = a.elapsed();
    let w = wait(&rx, |e| match e {
        PlanEvent::Stopwatch(w) if w.since.is_none() && !w.before.is_zero() => Some(w),
        _ => None,
    });
    assert!(w.before <= real && real - w.before < Duration::from_millis(30), "{:?} {real:?}", w.before);
    assert_eq!(w.laps.len(), 1);
}
/// Con el reloj de verdad: una alarma pospuesta no puede ser de menos de un minuto, así que se adelanta en el archivo.
#[test]
fn el_temporizador_de_windows_despierta_al_hilo() {
    let t = Temp::new("real");
    let due = Now::read().secs() + 2;
    std::fs::write(t.0.join("plan.json"), format!(r#"{{"alarms":[{{"id":5,"hour":0,"minute":0,"days":0,"enabled":false,"label":"x","after":0,"snoozed":{due}}}]}}"#)).unwrap();
    let (_p, rx) = start(&t, no_net());
    wait(&rx, |e| matches!(e, PlanEvent::AlarmRang(ref a) if a.id == 5).then_some(()));
    let late = Now::read().wall - due * 1000;
    assert!((0..500).contains(&late), "{late} ms");
}
#[test]
fn una_descarga_colgada_no_retiene_nada() {
    let t = Temp::new("colgada");
    let hang: Net = Arc::new(|_, _, cancelled| {
        while !cancelled() {
            thread::sleep(Duration::from_millis(5));
        }
        Err(Fail::Cancelled)
    });
    let (p, rx) = start(&t, hang);
    p.add_calendar_link("https://example.com/a.ics").unwrap();
    p.set_pomodoro(PomodoroSettings { work: 50, ..Default::default() });
    p.start_pomodoro();
    wait(&rx, |e| matches!(e, PlanEvent::Pomodoro(p) if matches!(p.status, Status::Running { .. }) && p.phase == Phase::Work).then_some(()));
    let id = p.add_alarm(AlarmSpec { hour: 3, enabled: true, ..Default::default() });
    wait(&rx, |e| matches!(e, PlanEvent::Alarms(ref a) if a.iter().any(|a| a.id == id && a.next.is_some())).then_some(()));
    let at = Instant::now();
    drop(p);
    assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());
}
#[test]
fn un_tropiezo_del_lector_no_tumba_el_servicio() {
    let t = Temp::new("panico");
    let (p, rx) = start(&t, Arc::new(|_, _, _| panic!("prueba")));
    p.add_calendar_link("https://example.com/a.ics").unwrap();
    wait(&rx, |e| matches!(e, PlanEvent::Calendar(ref c) if matches!(c.sources.first().map(|s| s.status), Some(crate::SourceStatus::Failed(crate::CalendarError::BadResponse)))).then_some(()));
    p.create_note("sigo vivo");
    wait(&rx, |e| matches!(e, PlanEvent::Notes(ref n) if n.len() == 1).then_some(()));
}
#[test]
fn windows_acepta_los_avisos() {
    let z = ZoneWatch::new().unwrap();
    assert!(z.arm());
    let s = Arc::new(Shared::new().unwrap());
    watch_power(&s);
    unsafe { on_power(std::ptr::null(), PBT_APMRESUMEAUTOMATIC, std::ptr::null()) };
    assert!(s.resumed.load(SeqCst));
}
#[test]
fn milisegundos_hasta_un_instante() {
    let n = Instant::now();
    assert_eq!(until(n, n), 0);
    assert_eq!(until(n + Duration::from_micros(1001), n), 2);
    assert_eq!(until(n + Duration::from_secs(u32::MAX as u64), n), INFINITE - 1);
}
