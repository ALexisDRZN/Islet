//! Escenas de `--shot` de esta parte. También las recorren las pruebas de dibujo.
use super::{activity::{HubLive, HubNotice}, demo, state::{Area, Switch, TimeTab}};
use crate::{activity::{Live, Notice}, app::hub_logic::open_note, clock::Now, demo_b, state::State, ui::{id, FieldId, Ui}, views::settings::Section};
use islet_control::{QuietState, VpnState};
use islet_plan::{Cause, Phase, SourceStatus, Status};
use islet_watch::Layout;
use std::time::{Duration, UNIX_EPOCH};

pub const NAMES: &[&str] = &[
    "sonido-programas-extra", "sistema-encurso", "portapapeles-texto", "portapapeles-texto-error", "inicio-flotante", "inicio-alarma", "inicio-abiertos",
    "control-vacio", "control-largo", "control-largo-fin", "control-molestar", "control-usuario", "control-avion", "control-esperando", "control-fallo", "control-confirma",
    "tiempo-pomodoro", "tiempo-pomodoro-va", "tiempo-descanso", "tiempo-cronometro", "tiempo-cronometro-va", "tiempo-alarmas", "tiempo-alarmas-vacio", "tiempo-alarmas-suena", "tiempo-alarmas-escribiendo", "tiempo-alarmas-12h", "tiempo-alarmas-largo",
    "notas-vacio", "notas-largo", "notas-busca", "notas-escribe", "notas-nueva", "notas-escribe-largo", "notas-puntero",
    "calendario-vacio", "calendario-largo", "calendario-fuentes", "calendario-fuentes-vacio", "calendario-fuentes-error", "calendario-fuentes-sin-internet",
    "comandos-busca", "comandos-cuenta", "comandos-consola", "comandos-consola-vacia", "comandos-nada", "comandos-confirma",
    "ajustes-modulos-fin", "ajustes-revision", "ajustes-revision-fin", "ajustes-revision-mal",
    "compact-brillo", "compact-mayusculas", "compact-idioma", "compact-descarga", "compact-descargado", "compact-trabajo", "compact-trabajo-listo", "compact-camara", "compact-usa-micro", "compact-puntos",
    "compact-llamada", "compact-musica+llamada", "compact-pomodoro", "compact-descanso", "compact-fase", "compact-cronometro", "compact-alarma", "compact-perdida", "compact-evento", "compact-evento-pronto",
    "compact-molestar", "compact-molestar-siempre", "compact-aparato", "compact-fallo", "compact-nota-borrada", "compact-alarma-quitada", "compact-puesto", "compact-pomodoro+trabajo",
];

pub fn compact(name: &str, s: &mut State, now: &Now) -> Option<(Live, Option<Live>)> {
    let name = name.strip_prefix("compact-")?;
    if !NAMES.iter().any(|n| n.strip_prefix("compact-") == Some(name)) {
        return None;
    }
    let t = now.secs();
    let say = |n: HubNotice| (Live::Notice(Notice::Hub(n)), None);
    let live = |l: HubLive| (Live::Hub(l), None);
    let quiet = |mins: Option<u64>| Some(QuietState { active: true, ours: true, until: mins.map(|m| UNIX_EPOCH + Duration::from_secs(t + m * 60)) });
    let running = |mins: u64| Status::Running { ends: now.inst + Duration::from_secs(mins * 60) };
    let mut all = s.hub.clone();
    demo::busy(&mut all, t);
    let h = &mut s.hub;
    Some(match name {
        "brillo" => say(HubNotice::Level("x".into())),
        "mayusculas" => say(HubNotice::Caps(true)),
        "idioma" => say(HubNotice::Layout(Layout { name: "Español (México)".into(), code: "ESP".into() })),
        "descarga" => {
            h.downloads = all.downloads[..1].to_vec();
            live(HubLive::Download(1))
        }
        "descargado" => say(HubNotice::Downloaded(islet_watch::Finished { name: "Catálogo de invierno.zip".into(), path: r"C:\Ejemplo\a.zip".into(), bytes: 214_000_000 })),
        "trabajo" => {
            h.jobs = all.jobs;
            live(HubLive::Job(1))
        }
        "trabajo-listo" => say(HubNotice::JobDone("Editor de video".into())),
        "camara" => say(HubNotice::InUse { camera: true, who: "Videollamadas".into() }),
        "usa-micro" => say(HubNotice::InUse { camera: false, who: "Videollamadas".into() }),
        "puntos" => {
            h.using = all.using;
            (Live::Clock, None)
        }
        "llamada" | "musica+llamada" => {
            h.call = all.call;
            (if name == "llamada" { Live::Clock } else { Live::Music }, Some(Live::Hub(HubLive::Call)))
        }
        "pomodoro" | "descanso" | "pomodoro+trabajo" => {
            let mut p = demo::pomodoro(running(17));
            if name == "descanso" {
                (p.phase, p.total) = (Phase::ShortBreak, Duration::from_secs(300));
                p.status = running(3);
            }
            h.pomodoro = Some(p);
            h.jobs = all.jobs;
            (Live::Hub(HubLive::Pomodoro), (name == "pomodoro+trabajo").then_some(Live::Hub(HubLive::Job(1))))
        }
        "fase" => {
            let p = h.pomodoro.as_mut()?;
            (p.phase, p.total) = (Phase::ShortBreak, Duration::from_secs(300));
            say(HubNotice::Phase(Phase::ShortBreak, Cause::Finished))
        }
        "cronometro" => {
            h.stopwatch = demo::stopwatch(now.inst);
            live(HubLive::Stopwatch)
        }
        "alarma" => {
            h.ringing = h.alarms[..1].to_vec();
            live(HubLive::Alarm(1))
        }
        "perdida" => say(HubNotice::Missed { label: "Gimnasio".into(), at: t - 28_000 }),
        "evento" => say(HubNotice::Soon(h.calendar.events[1].clone())),
        "evento-pronto" => {
            h.soon = Some(h.calendar.events[1].clone());
            live(HubLive::Soon)
        }
        "molestar" | "molestar-siempre" => {
            h.quiet = quiet((name == "molestar").then_some(47));
            live(HubLive::Quiet)
        }
        "aparato" => say(HubNotice::LowDevice(h.devices[1].clone())),
        "fallo" => say(HubNotice::Trouble("Windows no dejó cambiar el Wi-Fi.".into())),
        "nota-borrada" => say(HubNotice::NoteGone(1)),
        "alarma-quitada" => say(HubNotice::AlarmGone(h.alarms[0].spec.clone())),
        _ => say(HubNotice::Set("20 min".into())),
    })
}

/// true: escena lista.
pub fn open(name: &str, s: &mut State, ui: &mut Ui, now: &Now) -> bool {
    if !NAMES.contains(&name) {
        return false;
    }
    let (t, h) = (now.secs(), &mut s.hub);
    let end = |ui: &mut Ui, list: u64| _ = ui.scrolls.insert(list, islet_core::Spring { target: 9999.0, ..islet_core::Spring::new(0.0, 0.2, 1.0) });
    let typing = |ui: &mut Ui, f: FieldId, text: &str| {
        ui.field(f).insert(text);
        (ui.focus, ui.typed_at) = (Some(f), now.t);
    };
    let running = |mins: u64| Status::Running { ends: now.inst + Duration::from_secs(mins * 60) };
    match name {
        "sistema-encurso" => {
            demo::busy(h, t);
            s.gpu = Some(crate::demo::gpu());
        }
        "portapapeles-texto" => h.tools = Some(demo::tools()),
        "portapapeles-texto-error" => {
            let mut q = demo::tools();
            q.apply(islet_watch::TextTool::FormatJson);
            h.tools = Some(q);
        }
        "inicio-flotante" => ui.hub.toast = Some((Notice::Volume, now.t + 1.0)),
        "inicio-alarma" => h.ringing = h.alarms[..1].to_vec(),
        "inicio-abiertos" => {
            s.base.config.favorites = ["Dibujo", "Editor de código", "Música"].map(|n| format!(r"C:\Ejemplo\{n}.exe").into()).into();
            h.open = s.base.config.favorites[1..].iter().cloned().collect();
        }
        "control-largo-fin" => {
            demo::long(h, t);
            end(ui, id("control", 0));
        }
        "control-molestar" => {
            h.quiet = Some(QuietState { active: true, ours: true, until: Some(UNIX_EPOCH + Duration::from_secs(t + 2820)) });
            h.clean = Some(true);
        }
        "control-usuario" => (h.quiet, h.icons_off) = (Some(QuietState { active: true, ours: false, until: None }), true),
        "control-avion" => {
            if let Some(r) = &mut h.radios {
                (r.wifi, r.bluetooth, r.airplane, r.network) = (Some(false), Some(false), true, None);
            }
        }
        "control-esperando" => {
            h.pending = [(Switch::Wifi, (false, now.t)), (Switch::Clean, (true, now.t))].into();
            h.vpns.iter_mut().flatten().for_each(|v| v.state = VpnState::Connecting);
        }
        "control-fallo" => {
            h.trouble.insert(Area::Vpn, "Windows no pudo conectar: el nombre o la contraseña no son correctos.".into());
            h.screens = Some(Vec::new());
        }
        "control-confirma" => {
            h.devices.clear();
            ui.asking = Some((id("energia", 3), now.t));
        }
        "tiempo-pomodoro" => h.time = TimeTab::Pomodoro,
        "tiempo-pomodoro-va" | "tiempo-descanso" => {
            h.time = TimeTab::Pomodoro;
            let mut p = demo::pomodoro(running(17));
            p.settings.focus = true;
            if name == "tiempo-descanso" {
                (p.phase, p.total) = (Phase::ShortBreak, Duration::from_secs(300));
                p.status = Status::Paused { left: Duration::from_secs(134) };
            }
            h.pomodoro = Some(p);
        }
        "tiempo-cronometro" => h.time = TimeTab::Stopwatch,
        "tiempo-cronometro-va" => (h.time, h.stopwatch) = (TimeTab::Stopwatch, demo::stopwatch(now.inst)),
        "tiempo-alarmas" => h.time = TimeTab::Alarms,
        "tiempo-alarmas-vacio" => {
            h.time = TimeTab::Alarms;
            h.alarms.clear();
        }
        "tiempo-alarmas-largo" => {
            demo::long(h, t);
            h.time = TimeTab::Alarms;
        }
        "tiempo-alarmas-suena" => (h.time, h.ringing) = (TimeTab::Alarms, h.alarms[..1].to_vec()),
        "tiempo-alarmas-escribiendo" => {
            h.time = TimeTab::Alarms;
            typing(ui, FieldId::Alarm, "7:00 gimnasio");
        }
        "tiempo-alarmas-12h" => {
            h.time = TimeTab::Alarms;
            s.config.clock_24h = false;
        }
        "notas-busca" => ui.field(FieldId::Notes).insert("cm"),
        "notas-puntero" => ui.hover = Some(id("nota", 2)),
        "notas-escribe" => {
            h.writing = true;
            open_note(ui, &h.notes[0].text.clone(), now.t);
        }
        "notas-nueva" => {
            h.writing = true;
            open_note(ui, "", now.t);
            ui.hub.editor.note = None;
        }
        "notas-escribe-largo" => {
            h.writing = true;
            open_note(ui, &(1..40).map(|i| format!("Renglón {i}: una frase que no dice mucho pero ocupa bastante más de lo que cabe en un solo renglón de la hoja.\n")).collect::<String>(), now.t);
            ui.hub.editor.key(crate::app::Key::All, true, false, 0.0);
        }
        "calendario-fuentes" => h.adding = true,
        "calendario-fuentes-vacio" => {
            h.calendar = Default::default();
            h.adding = true;
        }
        "calendario-fuentes-error" => {
            h.adding = true;
            h.calendar.sources[0].status = SourceStatus::Failed(islet_plan::CalendarError::NotFound);
            h.trouble.insert(Area::Calendar, "En el portapapeles no hay un enlace de calendario.".into());
        }
        "calendario-fuentes-sin-internet" => {
            h.adding = true;
            s.config.offline = true;
        }
        "comandos-busca" | "comandos-cuenta" | "comandos-consola" | "comandos-consola-vacia" | "comandos-nada" => {
            let text = match name {
                "comandos-busca" => "musi",
                "comandos-cuenta" => "18% de 2450",
                "comandos-consola" => "> ipconfig /all",
                "comandos-nada" => "zzzz",
                _ => ">",
            };
            typing(ui, FieldId::Command, text);
            h.bar = demo::bar(text);
            if name == "comandos-nada" {
                h.bar.rows.clear();
            }
        }
        "comandos-confirma" => {
            typing(ui, FieldId::Command, "apaga");
            h.bar = demo::bar("apaga");
            let o = super::commands::orders(s).into_iter().find(|o| o.id == "apagar");
            let (Some(o), Some(r)) = (o, s.hub.bar.rows.first_mut()) else { return true };
            (r.title, r.icon, r.image, r.cmd) = (o.name, o.icon, None, o.cmd.clone());
            if let crate::ui::Cmd::Ask(k, _) = o.cmd {
                ui.asking = Some((k, now.t));
            }
        }
        "ajustes-modulos-fin" => {
            ui.section = Section::Modules;
            end(ui, id("ajustes", Section::Modules as u64));
        }
        "ajustes-revision" => {
            ui.section = Section::Review;
            demo_b::equip(s);
        }
        "ajustes-revision-fin" => {
            demo_b::equip(s);
            ui.section = Section::Review;
            end(ui, id("ajustes", Section::Review as u64));
        }
        "ajustes-revision-mal" => {
            ui.section = Section::Review;
            s.notes.access = Some(islet_live::notifications::Access::Denied);
            s.busy_keys = vec![islet_core::Shortcut::Open];
            h.trouble.insert(Area::Vpn, "Windows no pudo conectar: el nombre o la contraseña no son correctos.".into());
            demo_b::equip(s);
            s.base.config.tools.voice = true;
            s.extra.pc = Some(crate::state_b::Pc { voice: false, encoder: false, web: false });
        }
        // Las demás son la vista tal cual, con los datos vacíos, largos o de siempre.
        _ => {}
    }
    true
}
