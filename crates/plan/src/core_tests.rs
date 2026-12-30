use super::*;
use crate::{
    calendar::{CalendarError, Net, SourceStatus},
    disk::tests::Temp,
    time::tests::{at, madrid},
    Cause, Phase, Status,
};
use islet_net::{Fail, NetError};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::Duration,
};

const MIN: Duration = Duration::from_secs(60);
type Replies = Arc<Mutex<VecDeque<Result<Vec<u8>, NetError>>>>;

/// Islet entero con el reloj en la mano: `run` salta de despertar en despertar, como haría el hilo.
struct Sim {
    core: Core,
    now: Now,
    replies: Replies,
    asked: Arc<Mutex<Vec<String>>>,
    zone: Arc<Mutex<Zone>>,
    wakes: usize,
}
impl Sim {
    fn new(t: &Temp, wall: i64) -> Self {
        let now = Now { wall: wall * 1000, mono: Instant::now() };
        let zone = Arc::new(Mutex::new(madrid()));
        let z = zone.clone();
        Self { core: Core::new(&t.0, Box::new(move |_| z.lock().unwrap().clone()), now), now, replies: Replies::default(), asked: Arc::default(), zone, wakes: 0 }
    }
    fn net(&self) -> Net {
        let (r, a) = (self.replies.clone(), self.asked.clone());
        Arc::new(move |h, p, _| {
            a.lock().unwrap().push(format!("{h}{p}"));
            r.lock().unwrap().pop_front().unwrap_or(Err(NetError::NoConnection)).map_err(Fail::Error)
        })
    }
    fn step(&mut self, cmds: Vec<Cmd>) -> Vec<PlanEvent> {
        self.step_with(cmds, false, false)
    }
    fn step_with(&mut self, cmds: Vec<Cmd>, zone: bool, resumed: bool) -> Vec<PlanEvent> {
        self.wakes += 1;
        let now = self.now;
        let mut out = self.core.step(now, cmds.into_iter().map(|c| (now, c)).collect(), vec![], zone, resumed);
        let jobs = self.core.jobs(now);
        if !jobs.is_empty() {
            let done = jobs.into_iter().filter_map(|j| j.run(&self.net(), self.core.zone(), now.secs(), &|| false)).collect();
            self.core.jobs_finished();
            out.extend(self.core.step(now, vec![], done, false, false));
        }
        out
    }
    fn pass(&mut self, d: Duration) {
        self.now.mono += d;
        self.now.wall += d.as_millis() as i64;
    }
    fn run(&mut self, d: Duration) -> Vec<PlanEvent> {
        let end = self.now.mono + d;
        let mut out = Vec::new();
        loop {
            let w = self.core.next(self.now);
            let wall = w.wall.map(|w| self.now.mono + crate::time::ms(w - self.now.wall));
            match [wall, w.mono].into_iter().flatten().min() {
                Some(t) if t <= end => {
                    // Windows despierta un poco tarde.
                    self.pass(t.saturating_duration_since(self.now.mono) + Duration::from_millis(7));
                    out.extend(self.step(vec![]));
                }
                _ => {
                    self.pass(end.saturating_duration_since(self.now.mono));
                    return out;
                }
            }
        }
    }
    fn stop(mut self) {
        self.step(vec![Cmd::Stop]);
    }
}
/// Solo los avisos, no los estados.
fn alerts(v: Vec<PlanEvent>) -> Vec<PlanEvent> {
    use PlanEvent::*;
    v.into_iter().filter(|e| !matches!(e, Notes(_) | Pomodoro(_) | Stopwatch(_) | Alarms(_) | Calendar(_))).collect()
}
fn notes(v: &[PlanEvent]) -> Vec<String> {
    v.iter().rev().find_map(|e| if let PlanEvent::Notes(n) = e { Some(n.iter().map(|n| n.text.to_string()).collect()) } else { None }).unwrap()
}
fn calendar(v: &[PlanEvent]) -> crate::CalendarView {
    v.iter().rev().find_map(|e| if let PlanEvent::Calendar(c) = e { Some(c.clone()) } else { None }).unwrap()
}
fn alarm(hour: u8, minute: u8, days: u8) -> AlarmSpec {
    AlarmSpec { hour, minute, days, enabled: true, label: "a".into() }
}
const LINK: &str = "webcal://calendar.google.com/calendar/ical/ana%40example.com/private-c1av3s3cr3ta/basic.ics";
fn ics(body: &str) -> Vec<u8> {
    format!("BEGIN:VCALENDAR\nX-WR-CALNAME:Equipo\nBEGIN:VEVENT\nUID:1\nSUMMARY:Junta\n{body}\nEND:VEVENT\nEND:VCALENDAR").into_bytes()
}
/// Lunes 28 de diciembre de 2026, 10:00 en Madrid.
fn t0() -> i64 {
    at(2026, 12, 28, 9, 0)
}

#[test]
fn en_reposo_no_despierta() {
    let t = Temp::new("reposo");
    let mut s = Sim::new(&t, t0());
    let first = s.step(vec![]);
    assert_eq!(first.len(), 5, "publica todo al empezar");
    assert_eq!(s.core.next(s.now), Wake::default());
    s.stop();
    assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 0, "arrancar y salir no escribe nada");
}
#[test]
fn notas_de_punta_a_punta() {
    let t = Temp::new("notas");
    let mut s = Sim::new(&t, t0());
    let long = "línea con ñ \u{1F600}\n".repeat(60_000);
    s.step(vec![Cmd::CreateNote(1, String::new())]);
    s.step(vec![Cmd::EditNote(1, "hola".into()), Cmd::CreateNote(2, long.clone()), Cmd::CreateNote(3, "  ".into())]);
    s.pass(Duration::from_millis(450));
    s.step(vec![]);
    assert!(!t.0.join("notes.json").exists());
    s.run(MIN);
    assert!(t.0.join("notes.json").exists());
    s.step(vec![Cmd::PinNote(1, true), Cmd::DeleteNote(2), Cmd::UndoNote(2), Cmd::EditNote(2, long.clone() + "fin")]);
    s.stop();
    let mut s = Sim::new(&t, t0() + 999);
    assert_eq!(notes(&s.step(vec![])), ["hola".to_owned(), long + "fin"]);
}
#[test]
fn archivos_danados() {
    let t = Temp::new("danados");
    std::fs::write(t.0.join("notes.json"), r#"[{"id":1,"text":"sana","created":1,"edited":1},{"id":2,"text":7}]"#).unwrap();
    std::fs::write(t.0.join("plan.json"), r#"{"alarms":[{"id":5,"hour":7,"minute":0,"days":127,"enabled":true,"label":"","after":0},{"id":"x"}],"pomodoro":{"phase":"Siesta"},"stopwatch":null}"#).unwrap();
    std::fs::write(t.0.join("calendar.json"), "{{{").unwrap();
    let mut s = Sim::new(&t, t0());
    let e = s.step(vec![]);
    assert_eq!(notes(&e), ["sana"]);
    assert_eq!(e.iter().filter(|e| matches!(e, PlanEvent::Problem(Problem::Damaged))).count(), 3);
    assert!(e.iter().any(|e| matches!(e, PlanEvent::Alarms(a) if a.len() == 1)));
    for f in ["notes.json.bak", "plan.json.bak", "calendar.json.bak"] {
        assert!(t.0.join(f).exists(), "{f}");
    }
}
/// Un antivirus tiene abierto el archivo al arrancar: lo que se escriba mientras se junta con lo que había.
#[test]
fn archivo_ocupado_al_arrancar() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Temp::new("ocupado");
    let f = t.0.join("notes.json");
    std::fs::write(&f, r#"[{"id":1,"text":"vieja","created":1,"edited":1}]"#).unwrap();
    let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
    let mut s = Sim::new(&t, t0());
    assert!(notes(&s.step(vec![Cmd::CreateNote(2, "nueva".into())])).contains(&"nueva".to_owned()));
    drop(hold);
    assert_eq!(notes(&s.run(MIN)), ["nueva", "vieja"]);
    s.stop();
    // Ocupado al arrancar y cerrado antes de reintentar: el cierre hace un último intento.
    let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
    let mut s = Sim::new(&t, t0() + 60);
    s.step(vec![Cmd::CreateNote(3, "última".into())]);
    drop(hold);
    s.stop();
    let saved = std::fs::read_to_string(&f).unwrap();
    assert!(["vieja", "nueva", "última"].iter().all(|n| saved.contains(n)));
}
#[test]
fn pomodoro_con_no_molestar() {
    let t = Temp::new("pomodoro");
    let mut s = Sim::new(&t, t0());
    s.step(vec![Cmd::PomodoroSettings(PomodoroSettings { focus: true, ..Default::default() })]);
    let start = s.now.mono;
    let end = start + 25 * MIN;
    assert_eq!(alerts(s.step(vec![Cmd::Pomodoro(Button::Start)])), [PlanEvent::Focus(Some(end))]);
    s.run(5 * MIN);
    assert_eq!(alerts(s.step(vec![Cmd::Pomodoro(Button::Pause)])), [PlanEvent::Focus(None)]);
    s.run(5 * MIN);
    assert!(matches!(alerts(s.step(vec![Cmd::Pomodoro(Button::Start)]))[..], [PlanEvent::Focus(Some(_))]));
    let e = alerts(s.run(24 * MIN));
    let finished = PlanEvent::PhaseChanged { from: Phase::Work, to: Phase::ShortBreak, cause: Cause::Finished };
    assert_eq!(e, [finished, PlanEvent::Focus(None)]);
    assert!(matches!(alerts(s.run(2 * MIN))[..], [PlanEvent::PhaseChanged { to: Phase::Work, .. }, PlanEvent::Focus(Some(_))]));
    // Islet muere con No molestar puesto y vuelve cuando la fase ya terminó.
    s.run(Duration::from_secs(5));
    let back = s.now.secs() + 3 * 3600;
    drop(s);
    let mut s = Sim::new(&t, back);
    assert_eq!(alerts(s.step(vec![])), [PlanEvent::PhaseChanged { from: Phase::Work, to: Phase::ShortBreak, cause: Cause::FinishedAway }, PlanEvent::Focus(None)]);
    assert_eq!(s.core.timer.view().sessions_today, 2);
    // A medianoche vuelve a cero sin que nadie toque nada.
    s.run(Duration::from_secs(24 * 3600));
    assert_eq!(s.core.timer.view().sessions_today, 0);
}
#[test]
fn cambiar_el_reloj_no_mueve_el_pomodoro() {
    for by in [-7200i64, 7200] {
        let t = Temp::new(&format!("reloj{by}"));
        let mut s = Sim::new(&t, t0());
        s.step(vec![Cmd::Pomodoro(Button::Start), Cmd::Stopwatch(Button::Start)]);
        let end = s.now.mono + 25 * MIN;
        s.run(5 * MIN);
        s.now.wall += by * 1000;
        s.step(vec![]);
        assert_eq!(s.core.timer.view().status, Status::Running { ends: end });
        s.run(MIN);
        // Lo guardado ya usa la hora nueva.
        let wall = s.now.secs() + 60;
        drop(s);
        let mut s = Sim::new(&t, wall);
        assert!(alerts(s.step(vec![])).is_empty());
        let left = s.core.timer.view().left(s.now.mono).as_secs();
        assert!((17 * 60..=18 * 60).contains(&left), "{left}");
        let e = s.core.stopwatch.elapsed(s.now.mono).as_secs();
        assert!((7 * 60..=7 * 60 + 1).contains(&e), "{e}");
    }
}
#[test]
fn alarma_y_suspension() {
    let t = Temp::new("alarma");
    let mut s = Sim::new(&t, t0());
    s.step(vec![Cmd::AddAlarm(1, alarm(10, 30, 0)), Cmd::AddAlarm(2, alarm(7, 0, 127))]);
    let e = alerts(s.run(Duration::from_secs(3600)));
    assert!(matches!(&e[..], [PlanEvent::AlarmRang(a)] if a.id == 1 && !a.spec.enabled && a.next.is_none()), "{e:?}");
    s.step(vec![Cmd::SnoozeAlarm(1, 5)]);
    assert_eq!(alerts(s.run(6 * MIN)).len(), 1);
    // Suspendida de 11:06 a 12:00 del día siguiente.
    s.pass(Duration::from_secs(24 * 3600 + 54 * 60));
    let e = alerts(s.step_with(vec![], false, true));
    assert!(matches!(&e[..], [PlanEvent::AlarmMissed { alarm, at: when }] if alarm.id == 2 && *when as i64 == at(2026, 12, 29, 6, 0)), "{e:?}");
    // Apagada otros dos días: se avisa una vez al volver, y ya no más.
    s.run(MIN);
    let back = s.now.secs() + 2 * DAY;
    s.stop();
    let mut s = Sim::new(&t, back);
    assert!(matches!(alerts(s.step(vec![]))[..], [PlanEvent::AlarmMissed { .. }]));
    s.stop();
    assert!(alerts(Sim::new(&t, back + 60).step(vec![])).is_empty());
}
#[test]
fn viajar_mueve_las_alarmas() {
    let t = Temp::new("viaje");
    let mut s = Sim::new(&t, t0());
    s.step(vec![Cmd::AddAlarm(1, alarm(7, 0, 127))]);
    *s.zone.lock().unwrap() = Zone::fixed(-6 * 3600);
    let e = s.step_with(vec![], true, false);
    assert!(matches!(&e[..], [PlanEvent::Alarms(a)] if a[0].next == Some(at(2026, 12, 28, 13, 0) as u64)), "{e:?}");
    assert!(s.step_with(vec![], true, false).is_empty(), "la misma zona no publica nada");
}
#[test]
fn calendario_por_enlace() {
    let t = Temp::new("enlace");
    let mut s = Sim::new(&t, t0());
    let b = ics("DTSTART:20261228T100000Z\nDURATION:PT1H");
    s.replies.lock().unwrap().extend([Ok(b.clone()), Ok(b.clone()), Err(NetError::NoConnection), Err(NetError::Server(302)), Ok(b.clone())]);
    let e = s.step(vec![Cmd::AddLink(9, Secret::parse(LINK).unwrap())]);
    let v = calendar(&e);
    assert_eq!((v.sources[0].name.as_str(), v.sources[0].status, v.events.len()), ("Equipo", SourceStatus::Ready, 1));
    assert_eq!(s.asked.lock().unwrap()[..], ["calendar.google.com/calendar/ical/ana%40example.com/private-c1av3s3cr3ta/basic.ics"]);
    assert!(alerts(s.run(14 * MIN)).is_empty());
    assert_eq!(s.asked.lock().unwrap().len(), 1);
    s.run(2 * MIN);
    assert_eq!(s.asked.lock().unwrap().len(), 2, "cada 15 minutos");
    // Sin conexión: conserva los eventos, reintenta al minuto y luego avisa de la redirección.
    let v = calendar(&s.run(15 * MIN));
    assert_eq!((v.sources[0].status, v.events.len()), (SourceStatus::Failed(CalendarError::NoConnection), 1));
    let v = calendar(&s.run(MIN));
    assert_eq!((v.sources[0].status, v.events.len()), (SourceStatus::Failed(CalendarError::Redirected), 1));
    assert_eq!(calendar(&s.step(vec![Cmd::Refresh])).sources[0].status, SourceStatus::Ready);
    // El aviso, diez minutos antes y una sola vez, también tras reiniciar.
    let e = alerts(s.run(25 * MIN));
    assert!(matches!(&e[..], [PlanEvent::EventSoon(e)] if &*e.title == "Junta"), "{e:?}");
    assert_eq!(s.now.secs() / 60, at(2026, 12, 28, 9, 57) / 60);
    s.run(Duration::from_secs(1));
    let back = s.now.secs();
    s.stop();

    // El enlace va cifrado, y ni él ni los títulos quedan legibles.
    let disk = std::fs::read_to_string(t.0.join("calendar.json")).unwrap();
    for secret in ["google", "private", "c1av3", "ana", "Junta", "Equipo"] {
        assert!(!disk.contains(secret), "{secret}");
    }
    let mut s = Sim::new(&t, back);
    s.replies.lock().unwrap().push_back(Ok(b));
    let e = s.step(vec![]);
    assert_eq!(calendar(&e).events.len(), 1);
    assert!(alerts(e).is_empty());
    let e = s.step(vec![Cmd::AddLink(10, Secret::parse(LINK).unwrap())]);
    assert_eq!(alerts(e), [PlanEvent::Problem(Problem::Repeated)]);
    let v = calendar(&s.step(vec![Cmd::RemoveCalendar(9)]));
    assert!(v.sources.is_empty() && v.events.is_empty());
    let asked = s.asked.lock().unwrap().len();
    s.run(Duration::from_secs(7200));
    assert_eq!(s.asked.lock().unwrap().len(), asked, "sin enlace no hay red");
}
#[test]
fn el_enlace_no_aparece_en_nada_publico() {
    let t = Temp::new("secreto");
    let mut s = Sim::new(&t, t0());
    let replies = [NetError::Offline, NetError::Timeout, NetError::NotSecure, NetError::BadResponse, NetError::Server(404), NetError::Server(500), NetError::Server(307), NetError::RateLimited];
    s.replies.lock().unwrap().extend(replies.map(Err));
    let mut e = s.step(vec![Cmd::AddLink(9, Secret::parse(LINK).unwrap())]);
    for _ in 0..replies.len() {
        e.extend(s.step(vec![Cmd::Refresh]));
    }
    let mut text = format!("{e:?}");
    for e in &e {
        if let PlanEvent::Calendar(c) = e {
            for s in &c.sources {
                if let SourceStatus::Failed(e) = s.status {
                    text += &e.to_string();
                }
            }
        }
    }
    assert!(text.contains("RateLimited") && text.contains("Redirected"));
    for secret in ["c1av3", "private", "calendar.google", "ana%40"] {
        assert!(!text.contains(secret), "{secret}");
    }
    // Quien pidió calma no se vuelve a molestar aunque el usuario insista.
    let n = s.asked.lock().unwrap().len();
    s.step(vec![Cmd::Refresh]);
    assert_eq!(s.asked.lock().unwrap().len(), n);
}
#[test]
fn enlace_de_otro_windows() {
    let t = Temp::new("ajeno");
    std::fs::write(t.0.join("calendar.json"), r#"{"sources":[{"id":4,"link":"00ff00ff"}],"noticed":[]}"#).unwrap();
    let mut s = Sim::new(&t, t0());
    assert_eq!(calendar(&s.step(vec![])).sources[0].status, SourceStatus::Failed(CalendarError::Locked));
    assert!(s.asked.lock().unwrap().is_empty());
    s.step(vec![Cmd::AddFile(5, "C:/no/existe.ics".into())]);
    s.stop();
    assert!(std::fs::read_to_string(t.0.join("calendar.json")).unwrap().contains("00ff00ff"), "se conserva por si se puede abrir otro día");
}
#[test]
fn calendario_de_archivo() {
    let t = Temp::new("archivo");
    let f = t.0.join("Mi agenda.ics");
    let path = f.to_string_lossy().into_owned();
    let mut s = Sim::new(&t, t0());
    let v = calendar(&s.step(vec![Cmd::AddFile(1, path.clone())]));
    assert_eq!((v.sources[0].status, v.sources[0].name.as_str(), v.sources[0].is_file), (SourceStatus::Failed(CalendarError::FileMissing), "Mi agenda", true));
    // Todo el día: no se avisa. En curso desde hace 4 min: sí. Desde hace una hora: ya no.
    std::fs::write(&f, "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20261228\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nSUMMARY:Ya\nDTSTART:20261228T085600Z\nDURATION:PT1H\nEND:VEVENT\nBEGIN:VEVENT\nUID:c\nDTSTART:20261228T080000Z\nDURATION:PT3H\nEND:VEVENT\nEND:VCALENDAR").unwrap();
    let e = s.step(vec![Cmd::Refresh]);
    assert_eq!(calendar(&e).events.len(), 3);
    assert!(matches!(&alerts(e)[..], [PlanEvent::EventSoon(e)] if &*e.title == "Ya"));
    std::fs::write(&f, "<html>").unwrap();
    let v = calendar(&s.step(vec![Cmd::Refresh]));
    assert_eq!((v.sources[0].status, v.events.len()), (SourceStatus::Failed(CalendarError::NotCalendar), 3));
    assert_eq!(v.upcoming(at(2026, 12, 28, 10, 0) as u64).count(), 2);
    assert!(s.asked.lock().unwrap().is_empty());
}
/// Un día entero con todo encendido: los despertares son los que hacen falta y no más.
#[test]
fn un_dia_completo_despierta_poco() {
    let t = Temp::new("dia");
    let mut s = Sim::new(&t, t0());
    let b = ics("DTSTART:20261201T100000Z\nRRULE:FREQ=DAILY");
    s.replies.lock().unwrap().extend((0..100).map(|_| Ok(b.clone())));
    s.step(vec![Cmd::AddLink(1, Secret::parse(LINK).unwrap()), Cmd::AddAlarm(1, alarm(7, 0, 127)), Cmd::Pomodoro(Button::Start), Cmd::Stopwatch(Button::Start), Cmd::CreateNote(1, "x".into())]);
    s.wakes = 0;
    let e = alerts(s.run(Duration::from_secs(24 * 3600)));
    let count = |f: fn(&PlanEvent) -> bool| e.iter().filter(|e| f(e)).count();
    assert_eq!((count(|e| matches!(e, PlanEvent::AlarmRang(_))), count(|e| matches!(e, PlanEvent::EventSoon(_)))), (1, 1));
    // 96 consultas, 88 fases y un guardado por cada cosa que cambia.
    let phases = count(|e| matches!(e, PlanEvent::PhaseChanged { .. }));
    assert!((85..=90).contains(&phases), "{phases}");
    assert!(s.wakes < 96 + 2 * phases + 20, "{}", s.wakes);
}
