//! Datos inventados de esta parte para `--shot` y las pruebas.
use super::state::{Bar, Hub, Row, Tools};
use crate::{demo::cover, hub::{HubCmd, HubOut}};
use islet_control::{Device, Program, QuietState, RadiosState, Screen, Vpn, VpnState};
use islet_gfx::Icon;
use islet_plan::{Alarm, AlarmSpec, CalEvent, CalendarSource, CalendarView, Join, Note, Phase, Pomodoro, PomodoroSettings, SourceStatus, Status, Stopwatch};
use islet_watch::{AppUse, Download, InUse, Job};
use std::{sync::Arc, time::{Duration, Instant, UNIX_EPOCH}};

/// Lo de un día normal: agenda, notas y aparatos, sin nada en marcha.
pub fn hub(now: u64) -> Hub {
    let program = |id: &str, name: &str, volume, active| Program { id: id.into(), name: name.into(), icon: None, volume, muted: false, active, system: false };
    let mut programs = vec![program("a", "Reproductor", 0.8, true), program("b", "Navegador", 0.45, true), program("c", "Juego de carreras", 1.0, false), Program { system: true, ..program("d", "Sonidos del sistema", 0.3, false) }];
    for (p, c) in programs.iter_mut().zip([([0.16, 0.13, 0.36], [0.93, 0.42, 0.36]), ([0.10, 0.30, 0.42], [0.36, 0.78, 0.68]), ([0.42, 0.20, 0.12], [0.98, 0.72, 0.30])]) {
        p.icon = Some(cover(c.0, c.1, [1.0, 0.95, 0.85]));
    }
    programs[2].muted = true;
    Hub {
        peaks: [("a".to_owned(), 0.72), ("b".to_owned(), 0.35)].into(),
        programs,
        screens: Some(vec![Screen { id: "x".into(), name: "Pantalla integrada".into(), level: 64, built_in: true }]),
        radios: Some(RadiosState { wifi: Some(true), bluetooth: Some(true), mobile: None, airplane: false, network: Some("Casa 5G".into()) }),
        vpns: Some(vec![Vpn { id: "v".into(), name: "Oficina".into(), state: VpnState::Off }]),
        quiet: Some(QuietState::default()),
        clean: Some(false),
        devices: [("Audífonos inalámbricos", 78), ("Ratón", 18)].iter().map(|(n, p)| Device { id: n.to_string(), name: n.to_string(), percent: *p }).collect(),
        notes: Arc::new(notes(now)),
        pomodoro: Some(pomodoro(Status::Ready)),
        alarms: alarms(now),
        calendar: calendar(now),
        ..Hub::default()
    }
}
fn notes(now: u64) -> Vec<Note> {
    let list: [(&str, u64, bool); 5] = [
        ("Lista para el viaje\nPasaporte\nCargador y adaptador\nReservar el estacionamiento", 340, true),
        ("Ideas para la fachada\nProbar el azul más claro con la madera sin barniz", 5400, false),
        ("Medidas del librero\n182 × 90 × 30 cm\nTornillos del 8", 26_000, false),
        ("Preguntar por la garantía de la lavadora", 90_000, false),
        ("Libros recomendados\nEl llano en llamas\nPedro Páramo", 400_000, false),
    ];
    list.iter().enumerate().map(|(i, (t, ago, pinned))| Note { id: i as u64 + 1, text: (*t).into(), created: now - ago - 600, edited: now - ago, pinned: *pinned }).collect()
}
pub fn pomodoro(status: Status) -> Pomodoro {
    Pomodoro { settings: PomodoroSettings::default(), phase: Phase::Work, status, total: Duration::from_secs(25 * 60), round: 2, sessions_today: 1 }
}
fn alarms(now: u64) -> Vec<Alarm> {
    let alarm = |id, hour, minute, days, enabled, label: &str, after: u64| Alarm { id, spec: AlarmSpec { hour, minute, days, enabled, label: label.into() }, snoozed: None, next: enabled.then_some(now + after) };
    vec![alarm(1, 6, 45, 0b001_1111, true, "Gimnasio", 58_372), alarm(2, 18, 30, 0, true, "", 14_272), alarm(3, 9, 0, 0b110_0000, false, "Mercado", 0)]
}
fn calendar(now: u64) -> CalendarView {
    let day = now - now % 60;
    let source = |id, name: &str, is_file| CalendarSource { id, name: name.into(), is_file, status: SourceStatus::Ready, updated: Some(now - 240), warnings: Vec::new() };
    let event = |id, source, title: &str, place: &str, start, mins: u64, join| CalEvent { id, source, title: title.into(), place: place.into(), start, end: start + mins * 60, all_day: false, join };
    let meet = Join { service: "Meet", url: "https://meet.google.com/abc-defg-hij".into() };
    CalendarView {
        sources: vec![source(1, "Trabajo", false), source(2, "Familia", true)],
        events: Arc::new(vec![
            event(1, 1, "Revisión semanal", "Sala Norte", day - 1200, 45, None),
            event(2, 1, "Junta con diseño", "", day + 480, 30, Some(meet)),
            event(3, 2, "Comida con Lucía", "Fonda La Esquina", day + 86_400 - 1920, 90, None),
            event(4, 1, "Entrega del informe", "", day + 2 * 86_400 + 5000, 60, None),
        ]),
    }
}

/// Con de todo en marcha.
pub fn busy(h: &mut Hub, now: u64) {
    let t = Instant::now();
    h.downloads = vec![
        Download { id: 1, name: Some("Catálogo de invierno.zip".into()), bytes: 148_300_000, speed: 6_400_000.0, stalled: false, since: t },
        Download { id: 2, name: None, bytes: 900_000, speed: 0.0, stalled: true, since: t },
    ];
    h.jobs = vec![Job { program: "Editor de video".into(), percent: 42, since: t, window: 1 }];
    h.using = InUse { camera: vec![using("Videollamadas")], microphone: vec![using("Videollamadas")] };
    h.call = Some(UNIX_EPOCH + Duration::from_secs(now - 754));
}
pub fn using(name: &str) -> AppUse {
    AppUse { program: islet_watch::Program { name: name.into(), exe: name.to_lowercase(), path: String::new() }, since: UNIX_EPOCH }
}
pub fn stopwatch(t: Instant) -> Stopwatch {
    let laps = [61.42, 119.9, 184.35, 243.0].map(Duration::from_secs_f64);
    Stopwatch { since: Some(t), before: Duration::from_secs_f64(271.6), laps: Arc::new(laps.into()) }
}

/// La barra de comandos con respuestas de cada clase.
pub fn bar(text: &str) -> Bar {
    let row = |icon, title: &str, detail: &str, cmd| Row { icon, image: None, title: title.into(), detail: detail.into(), cmd, shell: false };
    let rows = match text {
        ">" => Vec::new(),
        "> ipconfig /all" => vec![Row { shell: true, ..row(Icon::Terminal, "ipconfig /all", "Se ejecuta en una consola aparte", HubCmd::Hush.into()) }],
        "18% de 2450" => vec![row(Icon::Calculator, "441", "18% de 2450 · Intro lo copia", HubCmd::Copy("441".into()).into()), row(Icon::Search, "18% de 2450", "Buscar en internet", HubCmd::Browse(text.into()).into())],
        _ => vec![
            Row { image: Some(cover([0.16, 0.13, 0.36], [0.93, 0.42, 0.36], [1.0, 0.86, 0.62])), ..row(Icon::Open, "Música en casa", "Programa", HubOut::OpenApp("a".into()).into()) },
            row(Icon::Music, "Música", "Islet", crate::ui::Cmd::Go(crate::views::View::Media)),
            row(Icon::Play, "Pausar o reproducir", "Islet", islet_core::Action::PlayPause.into()),
            row(Icon::Next, "Canción siguiente", "Islet", islet_core::Action::Next.into()),
            row(Icon::Search, text, "Buscar en internet", HubCmd::Browse(text.into()).into()),
        ],
    };
    Bar { rows, at: 0, asked: Some(text.into()), of: Some(text.into()), enter: None }
}
pub fn tools() -> Tools {
    let mut t = Tools::new(9, "La reunión se mueve al jueves a las 11. Lleva las muestras de color y la lista de precios.");
    t.apply(islet_watch::TextTool::Title);
    t
}

/// Listas llenas y nombres que no caben.
pub fn long(h: &mut Hub, now: u64) {
    let t = "Actualización de la política de uso del servicio de mensajería interna de toda la empresa";
    busy(h, now);
    for i in 0..8u64 {
        let mut p = h.programs[i as usize % 3].clone();
        (p.id, p.name) = (format!("z{i}"), format!("Programa con un nombre larguísimo de verdad número {i}"));
        h.programs.push(p);
        Arc::make_mut(&mut h.notes).push(Note { id: 30 + i, text: format!("{t} {i}\n{t}").into(), created: 0, edited: now - 9 * 86_400, pinned: i == 0 });
        let mut a = h.alarms[0].clone();
        (a.id, a.spec.label) = (30 + i, t.into());
        h.alarms.push(a);
        let mut e = h.calendar.events[1].clone();
        (e.id, e.title, e.place, e.start) = (30 + i, t.into(), "Sala de juntas grande del tercer piso, edificio anexo".into(), e.start + i * 7000);
        e.end = e.start + 3600;
        Arc::make_mut(&mut h.calendar.events).push(e);
    }
    h.calendar.sources[0].name = t.into();
    h.calendar.sources[0].status = SourceStatus::Failed(islet_plan::CalendarError::Redirected);
    h.vpns = Some((0..4).map(|i| Vpn { id: i.to_string(), name: format!("Red privada de la oficina número {i}"), state: if i == 1 { VpnState::On } else { VpnState::Off } }).collect());
    h.screens = Some((0..3).map(|i| Screen { id: i.to_string(), name: format!("Monitor externo de treinta y dos pulgadas {i}"), level: 100, built_in: i == 0 }).collect());
    h.devices = (0..5).map(|i| Device { id: i.to_string(), name: format!("Audífonos inalámbricos del estudio {i}"), percent: 100 - i * 20 }).collect();
    if let Some(r) = &mut h.radios {
        r.network = Some("Red de invitados del edificio principal".into());
    }
}
