use super::*;
use crate::{app::tests::Rig, services::News, hub::{demo, state::Switch, Press}, ui::id};
use islet_control::{QuietState, Screen};
use islet_core::{ClipItem, Shortcut};
use islet_plan::{Alarm, Phase, Status};
use islet_watch::{query, Answer, Context, Usage, AppUse, InUse};
use std::{sync::Arc, time::{Duration, SystemTime}};

fn asked(r: &mut Rig) -> Vec<HubOut> {
    std::mem::take(&mut r.a.out).into_iter().filter_map(|o| if let Out::Hub(h) = o { Some(h) } else { None }).collect()
}
fn news(r: &mut Rig, n: HubNews) {
    r.a.hub_news(n);
}
fn alarm(id: u64) -> Alarm {
    Alarm { id, spec: AlarmSpec { hour: 7, minute: 0, days: 1, enabled: true, label: "x".into() }, snoozed: None, next: None }
}
fn shown(r: &Rig) -> Option<&HubNotice> {
    let n = r.a.ui.hub.toast.as_ref().map(|t| &t.0).or(r.a.notice.as_ref().map(|t| &t.0))?;
    if let Notice::Hub(n) = n { Some(n) } else { None }
}

#[test]
fn el_volumen_avisa_sin_cerrar_lo_que_haya() {
    let mut r = Rig::new();
    let louder = |r: &Rig, v| News::Core(islet_core::Event::Audio(islet_core::AudioState { volume: v, ..r.a.s.audio.clone() }));
    r.a.known.audio = true;
    r.a.open(View::Notes, true);
    let n = louder(&r, 0.3);
    r.a.news(n);
    assert!(r.a.is_open() && r.a.shell.view == View::Notes);
    assert!(matches!(r.a.ui.hub.toast, Some((Notice::Volume, _))));
    r.go(1.5);
    assert!(r.a.ui.hits.iter().any(|h| h.id == id("flotante", 0)), "se ve encima");
    let end = r.a.ui.hub.toast.as_ref().unwrap().1;
    r.go(end + 0.1);
    assert!(r.a.ui.hub.toast.is_none() && r.a.is_open());
    // En la propia vista de Sonido el deslizador ya lo dice.
    r.a.open(View::Sound, true);
    let n = louder(&r, 0.5);
    r.a.news(n);
    assert!(r.a.ui.hub.toast.is_none());
    // Apagado en Ajustes, nada.
    r.a.open(View::Notes, true);
    r.a.s.config.modules.levels = false;
    let n = louder(&r, 0.7);
    r.a.news(n);
    assert!(r.a.ui.hub.toast.is_none());
}
#[test]
fn el_brillo_que_se_mueve_desde_aqui_no_es_noticia() {
    let mut r = Rig::new();
    let screen = |level| Screen { id: "x".into(), name: "P".into(), level, built_in: true };
    news(&mut r, HubNews::Screens(BrightnessEvent::Screens(vec![screen(50)])));
    r.a.t = 10.0;
    r.a.hub_slide(HubSlide::Screen(key("x")), 0.8);
    assert_eq!(asked(&mut r), [HubOut::Level("x".into(), 80)]);
    news(&mut r, HubNews::Screens(BrightnessEvent::Changed(screen(79))));
    assert!(shown(&r).is_none());
    r.a.t = 20.0;
    news(&mut r, HubNews::Screens(BrightnessEvent::Changed(screen(30))));
    assert_eq!(shown(&r), Some(&HubNotice::Level("x".into())));
}
#[test]
fn un_interruptor_queda_pendiente_hasta_que_windows_responde() {
    let mut r = Rig::new();
    r.a.open(View::Control, true);
    r.go(1.5);
    r.go(1.6);
    r.click(id("enlace", 0));
    assert_eq!(asked(&mut r), [HubOut::Wifi(false)]);
    assert!(r.a.s.hub.pending.contains_key(&Switch::Wifi));
    let mut radios = r.a.s.hub.radios.clone().unwrap();
    news(&mut r, HubNews::Radios(RadiosEvent::State(radios.clone())));
    assert!(!r.a.s.hub.pending.is_empty(), "todavía dice lo de antes");
    radios.wifi = Some(false);
    news(&mut r, HubNews::Radios(RadiosEvent::State(radios)));
    assert!(r.a.s.hub.pending.is_empty());
    // Y si nunca responde, se deja de esperar.
    r.a.run(HubCmd::Switch(Switch::Clean, true).into());
    r.go(12.0);
    assert!(r.a.s.hub.pending.is_empty());
}
#[test]
fn apagar_pide_dos_pasos() {
    let mut r = Rig::new();
    r.a.open(View::Control, true);
    r.go(1.5);
    r.go(1.6);
    // Los botones de energía quedan al final de la vista.
    r.a.ui.scrolls.insert(id("control", 0), islet_core::Spring { target: 9999.0, ..islet_core::Spring::new(0.0, 0.2, 1.0) });
    r.a.ui.instant = true;
    r.go(1.7);
    r.go(1.8);
    r.click(id("energia", 3));
    assert!(asked(&mut r).is_empty(), "un clic no apaga nada");
    r.go(2.6);
    r.click(id("energia", 3));
    assert_eq!(asked(&mut r), [HubOut::Power(islet_control::PowerOrder::ShutDown)]);
    // Bloquear es inmediato: no se pierde nada.
    r.click(id("energia", 0));
    assert_eq!(asked(&mut r), [HubOut::Power(islet_control::PowerOrder::Lock)]);
}
#[test]
fn el_pomodoro_respeta_el_no_molestar_del_usuario() {
    let mut r = Rig::new();
    let end = || Some(Instant::now() + Duration::from_secs(1500));
    let state = |active, ours| HubNews::Quiet(QuietEvent::State(QuietState { active, ours, until: None }));
    news(&mut r, state(true, false));
    news(&mut r, HubNews::Plan(PlanEvent::Focus(end())));
    news(&mut r, HubNews::Plan(PlanEvent::Focus(None)));
    assert!(asked(&mut r).is_empty(), "lo puso el usuario");
    // Libre: lo enciende al concentrarse y lo quita al descansar.
    news(&mut r, state(false, false));
    news(&mut r, HubNews::Plan(PlanEvent::Focus(end())));
    assert!(matches!(asked(&mut r)[..], [HubOut::Quiet(Some(d))] if d > Duration::from_secs(1490)));
    news(&mut r, state(true, true));
    news(&mut r, HubNews::Plan(PlanEvent::Focus(None)));
    assert_eq!(asked(&mut r), [HubOut::QuietOff]);
    // Puesto a mano desde la isla antes de empezar: tampoco se quita al acabar.
    news(&mut r, state(false, false));
    r.a.run(HubCmd::Quiet(None).into());
    news(&mut r, state(true, true));
    asked(&mut r);
    news(&mut r, HubNews::Plan(PlanEvent::Focus(end())));
    news(&mut r, HubNews::Plan(PlanEvent::Focus(None)));
    assert!(asked(&mut r).is_empty());
    // Si aún no se sabe cómo está, espera a saberlo.
    r.a.s.hub.quiet = None;
    news(&mut r, HubNews::Plan(PlanEvent::Focus(end())));
    assert!(asked(&mut r).is_empty());
    news(&mut r, state(false, false));
    assert!(matches!(asked(&mut r)[..], [HubOut::Quiet(Some(_))]));
}
#[test]
fn una_alarma_suena_y_se_atiende() {
    let mut r = Rig::new();
    news(&mut r, HubNews::Plan(PlanEvent::Alarms(vec![alarm(1), alarm(2)])));
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(1))));
    assert_eq!(asked(&mut r), [HubOut::Ring(true)]);
    assert!(r.a.insists());
    r.go(2.0);
    assert_eq!(r.a.live.0, Live::Hub(HubLive::Alarm(1)));
    r.a.open(View::Timers, true);
    assert_eq!(r.a.s.hub.time, TimeTab::Alarms, "se abre donde suena");
    r.a.run(HubCmd::AlarmLater(1).into());
    assert_eq!(asked(&mut r), [HubOut::SnoozeAlarm(1), HubOut::Ring(false)]);
    assert!(!r.a.insists());
    // Dos a la vez: el sonido sigue hasta parar la última.
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(1))));
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(2))));
    asked(&mut r);
    r.a.run(HubCmd::AlarmDone(1).into());
    assert_eq!(asked(&mut r), [HubOut::DismissAlarm(1)]);
    r.a.run(HubCmd::AlarmDone(2).into());
    assert_eq!(asked(&mut r), [HubOut::DismissAlarm(2), HubOut::Ring(false)]);
    // Sin nadie, calla sola a los dos minutos, pero sigue a la vista.
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(1))));
    asked(&mut r);
    let t = r.a.t + RING + 1.0;
    r.go(t);
    assert_eq!(asked(&mut r), [HubOut::Ring(false)]);
    assert!(r.a.insists());
}
#[test]
fn alarmas_escritas() {
    let mut r = Rig::new();
    r.a.open(View::Timers, true);
    r.a.run(HubCmd::Time(TimeTab::Alarms).into());
    r.a.focus(FieldId::Alarm);
    r.a.insert("7:05 gimnasio");
    r.a.key(Key::Enter, false, false);
    assert_eq!(asked(&mut r), [HubOut::AddAlarm(AlarmSpec { hour: 7, minute: 5, days: 0, enabled: true, label: "gimnasio".into() })]);
    // Una duración no es una hora: se queda escrita.
    r.a.focus(FieldId::Alarm);
    r.a.insert("10 min té");
    r.a.key(Key::Enter, false, false);
    assert!(asked(&mut r).is_empty() && r.a.ui.text(FieldId::Alarm) == "10 min té");
    news(&mut r, HubNews::Plan(PlanEvent::Alarms(vec![alarm(4)])));
    r.a.run(HubCmd::AlarmDay(4, 2).into());
    assert!(matches!(&asked(&mut r)[..], [HubOut::ChangeAlarm(4, s)] if s.days == 0b101));
}
#[test]
fn una_nota_se_guarda_sola() {
    let mut r = Rig::new();
    r.a.s.hub.notes = Arc::default();
    r.a.run(HubCmd::Write(None).into());
    assert!(r.a.at(View::Notes) && r.a.ui.focus == Some(FieldId::Note));
    r.a.insert("hola");
    r.go(2.0);
    asked(&mut r);
    r.a.insert(" a todos");
    r.go(4.0);
    r.go(5.0);
    let first = asked(&mut r);
    assert!(matches!(&first[..], [HubOut::NewNote(t)] | [HubOut::NewNote(t), ..] if t.starts_with("hola")), "{first:?}");
    r.a.note_made(77);
    // Lo escrito justo antes de cerrar no se pierde.
    r.a.key(Key::Enter, false, false);
    r.a.insert("fin");
    r.a.close();
    assert_eq!(asked(&mut r), [HubOut::EditNote(77, "hola a todos\nfin".into())]);
    // Dejarla en blanco la borra.
    r.a.s.hub.notes = Arc::new(vec![islet_plan::Note { id: 77, text: "x".into(), created: 0, edited: 0, pinned: false }]);
    r.a.run(HubCmd::Write(Some(77)).into());
    r.a.key(Key::Back, false, false);
    r.a.key(Key::Esc, false, false);
    assert_eq!(asked(&mut r), [HubOut::DeleteNote(77)]);
    assert!(r.a.is_open() && !r.a.s.hub.writing, "Esc vuelve a la lista");
}
#[test]
fn borrar_una_nota_se_deshace() {
    let mut r = Rig::new();
    r.a.open(View::Notes, true);
    r.a.run(HubCmd::DeleteNote(1).into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::DeleteNote(1)], Some(&HubNotice::NoteGone(1))));
    r.a.run(HubCmd::Undo.into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::UndoNote(1)], None));
}
#[test]
fn lo_quitado_se_deshace_en_orden() {
    let mut r = Rig::new();
    r.a.open(View::Notes, true);
    r.a.s.hub.alarms = vec![alarm(4)];
    let spec = alarm(4).spec;
    for c in [HubCmd::DeleteNote(1), HubCmd::DeleteNote(2), HubCmd::DeleteAlarm(4)] {
        r.a.run(c.into());
    }
    assert_eq!(asked(&mut r), [HubOut::DeleteNote(1), HubOut::DeleteNote(2), HubOut::DeleteAlarm(4)]);
    assert_eq!(shown(&r), Some(&HubNotice::AlarmGone(spec.clone())));
    r.a.run(HubCmd::Undo.into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::AddAlarm(spec)], Some(&HubNotice::NoteGone(2))));
    // El aviso sigue ofreciendo lo mismo con la isla cerrada.
    r.a.close();
    asked(&mut r);
    r.a.run(HubCmd::Undo.into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::UndoNote(2)], Some(&HubNotice::NoteGone(1))));
    r.a.run(HubCmd::Undo.into());
    r.a.run(HubCmd::Undo.into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::UndoNote(1)], None));
    // Lo de hace rato ya no vuelve con lo de ahora.
    r.a.run(HubCmd::DeleteNote(1).into());
    r.a.t += 60.0;
    r.a.run(HubCmd::DeleteNote(2).into());
    r.a.run(HubCmd::Undo.into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::DeleteNote(1), HubOut::DeleteNote(2), HubOut::UndoNote(2)], None));
}
#[test]
fn un_doble_clic_no_quita_dos_alarmas() {
    let mut r = Rig::new();
    r.a.s.hub.alarms = vec![alarm(4), alarm(5)];
    r.a.open(View::Timers, true);
    r.a.s.hub.time = TimeTab::Alarms;
    r.go(1.5);
    r.go(1.6);
    let at = |r: &Rig, n| r.a.ui.hits.iter().find(|h| h.id == id("alarma-quitar", n)).unwrap().rect.center();
    let (x, y) = at(&r, 4);
    r.a.press(x, y, false);
    r.a.release(x, y);
    assert_eq!(asked(&mut r), [HubOut::DeleteAlarm(4)]);
    // La de abajo sube a ese hueco antes del segundo clic.
    r.a.s.hub.alarms.remove(0);
    r.go(1.7);
    assert_eq!(at(&r, 5), (x, y));
    r.a.press(x, y, true);
    r.a.release(x, y);
    assert!(asked(&mut r).is_empty());
    r.a.press(x, y, false);
    r.a.release(x, y);
    assert_eq!(asked(&mut r), [HubOut::DeleteAlarm(5)]);
}
#[test]
fn intro_espera_la_respuesta_de_lo_que_se_ve() {
    let mut r = Rig::new();
    let app = |s: &str| answer(Found2::App { id: s.into() }, s);
    r.a.shortcut(Shortcut::Command);
    r.a.insert("mus");
    r.go(1.2);
    r.a.answered("mus", vec![app("a"), app("b")]);
    asked(&mut r);
    // Una letra más e Intro antes de que se busque: lo de antes no se abre.
    r.a.insert("e");
    r.a.key(Key::Enter, false, false);
    assert!(asked(&mut r).is_empty());
    r.go(1.3);
    assert_eq!(asked(&mut r), [HubOut::Ask("muse".into())]);
    r.a.answered("muse", vec![app("c")]);
    assert_eq!(asked(&mut r), [HubOut::OpenApp("c".into())]);
    assert!(!r.a.is_open());
    // Si tras Intro se siguió escribiendo, ya no se quería eso.
    r.a.shortcut(Shortcut::Command);
    r.a.insert("mus");
    r.a.key(Key::Enter, false, false);
    r.a.insert("e");
    r.go(1.5);
    r.a.answered("muse", vec![app("c")]);
    assert_eq!(asked(&mut r).iter().filter(|o| matches!(o, HubOut::OpenApp(_))).count(), 0);
    // Llegan programas nuevos: sigue elegida la misma fila aunque cambie de sitio.
    r.a.insert("x");
    r.go(1.6);
    r.a.answered("musex", vec![app("a"), app("b")]);
    r.a.key(Key::Down, false, false);
    news(&mut r, HubNews::Launcher(LauncherEvent::Apps));
    r.go(1.7);
    r.a.answered("musex", vec![app("n"), app("a"), app("b")]);
    asked(&mut r);
    r.a.key(Key::Enter, false, false);
    assert_eq!(asked(&mut r), [HubOut::OpenApp("b".into())]);
}
/// Capturar desde la barra: se recoge antes de que se tome la imagen y el teclado queda para el selector.
#[test]
fn la_barra_se_aparta_al_capturar() {
    use crate::services_b::Order;
    for (n, (order, veil)) in [("region", true), ("texto", true), ("codigo", true), ("color", true), ("grabar", true), ("pantalla", false), ("grabar-pantalla", false)].into_iter().enumerate() {
        let mut r = Rig::new();
        r.a.shortcut(Shortcut::Command);
        r.a.insert("x");
        r.go(1.2 + n as f64);
        r.a.answered("x", vec![answer(Found2::Command { id: order.into() }, order)]);
        r.a.out.clear();
        r.a.key(Key::Enter, false, false);
        assert!(!r.a.is_open() && r.a.ui.focus.is_none(), "{order}");
        assert_eq!(r.a.out.iter().filter(|o| matches!(o, Out::Extra(Order::Region(_) | Order::Screen(_) | Order::PickColor))).count(), 1, "{order}");
        assert_eq!(r.a.out.contains(&Out::Focus(false)), !veil, "{order}");
    }
}
#[test]
fn el_atajo_calla_la_alarma_y_deja_como_pararla() {
    let mut r = Rig::new();
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(4))));
    assert_eq!(asked(&mut r), [HubOut::Ring(true)]);
    r.a.shortcut(Shortcut::Open);
    assert_eq!(asked(&mut r), [HubOut::Ring(false)]);
    assert!(r.a.at(View::Timers) && r.a.s.hub.time == TimeTab::Alarms && r.a.insists());
    // Ya callada, el atajo vuelve a ser el de siempre.
    r.a.shortcut(Shortcut::Open);
    assert!(!r.a.is_open());
    // Con la isla ya abierta en otra cosa, también.
    r.a.open(View::Media, true);
    news(&mut r, HubNews::Plan(PlanEvent::AlarmRang(alarm(4))));
    r.a.shortcut(Shortcut::Open);
    assert!(r.a.at(View::Timers));
}

fn answer(kind: Found2, title: &str) -> Found {
    (Answer { kind, title: title.into(), detail: "d".into() }, None)
}
#[test]
fn la_barra_de_comandos_con_teclado() {
    let mut r = Rig::new();
    r.a.shortcut(Shortcut::Command);
    assert!(r.a.at(View::Command) && r.a.ui.focus == Some(FieldId::Command));
    r.a.insert("mus");
    r.go(1.2);
    assert!(asked(&mut r).contains(&HubOut::Ask("mus".into())));
    r.a.answered("viejo", vec![answer(Found2::App { id: "z".into() }, "Z")]);
    assert!(r.a.s.hub.bar.rows.is_empty(), "una respuesta a otra cosa no se muestra");
    r.a.answered("mus", vec![answer(Found2::App { id: "a".into() }, "Música en casa"), answer(Found2::Command { id: "musica".into() }, "Música"), answer(Found2::Web { text: "mus".into(), link: false }, "mus")]);
    r.go(1.3);
    r.a.key(Key::Down, false, false);
    r.a.key(Key::Down, false, false);
    r.a.key(Key::Down, false, false);
    assert_eq!(r.a.s.hub.bar.at, 0, "da la vuelta");
    r.a.key(Key::Enter, false, false);
    assert_eq!(asked(&mut r), [HubOut::OpenApp("a".into())]);
    assert!(!r.a.is_open());
    // Otra vez el atajo la abre limpia, y con ella abierta la cierra.
    r.a.shortcut(Shortcut::Command);
    assert!(r.a.ui.text(FieldId::Command).is_empty());
    r.a.shortcut(Shortcut::Command);
    assert!(!r.a.is_open());
}
#[test]
fn la_consola_solo_con_intro_y_apagar_con_dos() {
    let mut r = Rig::new();
    r.a.shortcut(Shortcut::Command);
    r.a.insert("> dir");
    r.go(1.2);
    asked(&mut r);
    let Found2::Shell(c) = query("> dir", &Context { apps: &[], usage: &Usage::default(), commands: &[], web: false, decimal: Default::default(), now: 0, limit: 5 }).remove(0).kind else { panic!("sin orden") };
    r.a.answered("> dir", vec![answer(Found2::Shell(c.clone()), "dir")]);
    r.go(1.3);
    assert!(!r.a.ui.hits.iter().any(|h| h.id == id("orden-fila", 0)), "un clic no la lanza");
    r.a.key(Key::Enter, false, false);
    assert_eq!(asked(&mut r), [HubOut::Shell(c)]);

    r.a.shortcut(Shortcut::Command);
    r.a.insert("apagar");
    r.go(1.6);
    asked(&mut r);
    r.a.answered("apagar", vec![answer(Found2::Command { id: "apagar".into() }, "Apagar la PC")]);
    r.a.key(Key::Enter, false, false);
    assert!(asked(&mut r).is_empty() && r.a.is_open());
    // Escribir algo más cancela la confirmación.
    r.a.insert(" ");
    r.a.key(Key::Enter, false, false);
    assert!(asked(&mut r).iter().all(|o| !matches!(o, HubOut::Power(_))));
    r.go(2.6);
    asked(&mut r);
    r.a.answered("apagar ", vec![answer(Found2::Command { id: "apagar".into() }, "Apagar la PC")]);
    assert!(asked(&mut r).is_empty(), "el Intro que esperaba solo pide la confirmación");
    r.go(3.4);
    asked(&mut r);
    r.a.key(Key::Enter, false, false);
    assert_eq!(asked(&mut r), [HubOut::Power(islet_control::PowerOrder::ShutDown)]);
}
#[test]
fn recordatorios_desde_la_barra() {
    let mut r = Rig::new();
    let mut ask = |text: &str, found| {
        r.a.shortcut(Shortcut::Command);
        r.a.insert(text);
        let t = r.a.t + 0.1;
        r.go(t);
        r.a.answered(text, found);
        let v = r.a.s.hub.bar.rows.iter().map(|q| (q.icon, q.title.clone())).collect::<Vec<_>>();
        r.a.close();
        v
    };
    let web = || answer(Found2::Web { text: String::new(), link: false }, "web");
    assert_eq!(ask("20 min pasta", vec![web()])[0], (Icon::Timer, "pasta".into()));
    assert_eq!(ask("mañana 9:00 junta", vec![web()])[0], (Icon::Bell, "junta".into()));
    // Una cuenta va antes que lo que se parezca a un recordatorio.
    assert_eq!(ask("10 min", vec![answer(Found2::Value { copy: "600".into() }, "600 s"), web()])[0].0, Icon::Calculator);
    assert!(ask("> 10 min", vec![web()]).iter().all(|q| q.0 != Icon::Timer));
    r.a.shortcut(Shortcut::Command);
    r.a.insert("20 min pasta");
    let t = r.a.t + 0.1;
    r.go(t);
    r.a.answered("20 min pasta", Vec::new());
    r.a.key(Key::Enter, false, false);
    assert!(std::mem::take(&mut r.a.out).contains(&Out::Act(Action::AddTimer { secs: 1200, text: "pasta".into() })));
    assert_eq!(shown(&r), Some(&HubNotice::Set("20 min".into())));
}
#[test]
fn el_enlace_del_calendario_no_se_queda_a_la_vista() {
    const LINK: &str = "https://calendar.google.com/calendar/ical/secreto/basic.ics";
    let mut r = Rig::new();
    r.a.s.clips = vec![ClipItem { id: 3, content: ClipContent::Link(LINK.into()), at: SystemTime::now(), pinned: false }, ClipItem { id: 2, content: ClipContent::Text("otra cosa".into()), at: SystemTime::now(), pinned: false }];
    r.a.open(View::Calendar, true);
    r.a.run(HubCmd::AddCalendar(true).into());
    r.go(1.5);
    r.go(1.6);
    r.click(id("calendario-nuevo", Icon::Link as u64));
    assert_eq!(asked(&mut r), [HubOut::PasteLink]);
    r.a.forget_link(&format!(" {LINK}\n"));
    r.a.link_pasted(Ok(()));
    assert_eq!(std::mem::take(&mut r.a.out), [Out::Act(Action::RemoveClip(3))]);
    assert!(!r.a.s.hub.adding);
    // Si no servía, se dice por qué y se sigue en el mismo sitio, sin repetir lo pegado.
    r.a.run(HubCmd::AddCalendar(true).into());
    r.a.link_pasted(Err("Eso no es un enlace".into()));
    assert!(r.a.s.hub.adding && r.a.s.hub.trouble.contains_key(&Area::Calendar));
    assert!(!format!("{:?}", r.a.s.hub).contains("secreto"));
}
#[test]
fn herramientas_de_texto() {
    let mut r = Rig::new();
    r.a.open(View::Clipboard, true);
    let clip = r.a.s.clips.iter().find(|c| matches!(c.content, ClipContent::Text(_))).unwrap().id;
    r.a.run(HubCmd::Tools(Some(clip)).into());
    r.a.run(HubCmd::Tool(islet_watch::TextTool::Upper).into());
    r.go(1.5);
    r.go(1.6);
    asked(&mut r);
    r.click(id("texto-copiar", 0));
    assert!(std::mem::take(&mut r.a.out).iter().any(|o| matches!(o, Out::Copy(s) if s.starts_with("LA REUNIÓN"))));
    // Esc deja las herramientas, no la isla. Una imagen no las tiene.
    r.a.run(HubCmd::Tools(Some(clip)).into());
    r.a.key(Key::Esc, false, false);
    assert!(r.a.is_open() && r.a.s.hub.tools.is_none());
    r.a.run(HubCmd::Tools(Some(7)).into());
    assert!(r.a.s.hub.tools.is_none());
}
#[test]
fn isla_lista() {
    let mut r = Rig::new();
    r.a.s.clips.clear();
    r.a.s.hub.call = Some(SystemTime::now());
    assert_eq!(r.a.ready_view(), None, "apagada de fábrica");
    r.a.s.config.modules.ready = true;
    assert_eq!(r.a.ready_view(), Some(View::Sound));
    r.a.s.hub.ringing = vec![alarm(1)];
    assert_eq!(r.a.ready_view(), Some(View::Timers));
    r.a.s.hub.ringing.clear();
    r.a.s.hub.call = None;
    assert_eq!(r.a.ready_view(), None);
    let just = SystemTime::UNIX_EPOCH + Duration::from_secs(r.a.unix_now() - 5);
    r.a.s.clips = vec![ClipItem { id: 1, content: ClipContent::Text("x".into()), at: just, pinned: false }];
    assert_eq!(r.a.ready_view(), Some(View::Clipboard));
}
#[test]
fn camara_y_microfono() {
    let mut r = Rig::new();
    let using = |names: &[&str]| HubNews::Watch(WatchEvent::InUse(InUse { camera: Vec::new(), microphone: names.iter().map(|n| demo::using(n)).collect::<Vec<AppUse>>() }));
    news(&mut r, using(&["A"]));
    assert!(shown(&r).is_none(), "lo que ya estaba al arrancar no es noticia");
    news(&mut r, using(&["A", "B"]));
    assert_eq!(shown(&r), Some(&HubNotice::InUse { camera: false, who: "B".into() }));
    let mut c = r.a.s.config.clone();
    c.modules.privacy = false;
    r.a.act(Action::SetConfig(Box::new(c)));
    assert!(r.a.s.hub.using.microphone.is_empty(), "apagado, el punto desaparece");
}
#[test]
fn servicios_solo_con_su_vista() {
    let mut r = Rig::new();
    assert_eq!(r.a.wants(), Wants::default());
    r.a.open(View::Control, true);
    let w = r.a.wants();
    assert!(w.radios && w.vpns && w.screens && w.devices && !w.mixer && !w.launcher);
    r.a.open(View::Sound, true);
    assert!(r.a.wants().mixer && !r.a.wants().radios);
    r.a.close();
    assert_eq!(r.a.wants(), Wants::default());
}
#[test]
fn el_pomodoro_cambia_de_fase() {
    let mut r = Rig::new();
    let mut p = demo::pomodoro(Status::Running { ends: Instant::now() + Duration::from_secs(60) });
    news(&mut r, HubNews::Plan(PlanEvent::Pomodoro(p)));
    r.go(1.5);
    assert_eq!(r.a.live.0, Live::Hub(HubLive::Pomodoro));
    p.phase = Phase::ShortBreak;
    news(&mut r, HubNews::Plan(PlanEvent::Pomodoro(p)));
    r.a.out.clear();
    news(&mut r, HubNews::Plan(PlanEvent::PhaseChanged { from: Phase::Work, to: Phase::ShortBreak, cause: Cause::Finished }));
    assert!(r.said(Out::Beep));
    assert_eq!(shown(&r), Some(&HubNotice::Phase(Phase::ShortBreak, Cause::Finished)));
    r.a.run(HubOut::Pomodoro(Press::Next).into());
    assert_eq!((asked(&mut r), shown(&r)), (vec![HubOut::Pomodoro(Press::Next)], None));
}
#[test]
fn llamada_en_la_burbuja() {
    let mut r = Rig::new();
    news(&mut r, HubNews::Watch(WatchEvent::DiscordCall(Some(SystemTime::now()))));
    r.go(1.5);
    assert_eq!(r.a.live, (Live::Clock, Some(Live::Hub(HubLive::Call))));
    r.go(1.6);
    r.click(id("burbuja", 0));
    assert_eq!(asked(&mut r), [HubOut::Discord]);
    assert!(!r.a.is_open());
}
#[test]
fn los_iconos_que_ya_oculta_windows_no_llevan_un_boton_que_no_haria_nada() {
    let mut r = Rig::new();
    let there = |r: &Rig| r.a.ui.hits.iter().any(|h| h.id == id("limpio", 0));
    let order = |r: &Rig| crate::hub::commands::orders(&r.a.s).iter().any(|o| o.id == "escritorio");
    r.a.s.hub.clean = Some(false);
    r.a.open(View::Control, true);
    r.go(1.5);
    r.go(1.6);
    assert!(there(&r) && order(&r));
    news(&mut r, HubNews::IconsOff(true));
    r.go(1.7);
    assert!(!there(&r) && !order(&r));
}
#[test]
fn las_vistas_nuevas_llegan_al_reposo() {
    let mut r = Rig::new();
    for v in [View::Control, View::Sound, View::Notes, View::Calendar, View::Command, View::Timers] {
        // Lo habitual y un equipo con lo mínimo: sin VPN, sin aparatos y con los iconos ya ocultos.
        for bare in [false, true] {
            if bare {
                r.a.s.hub.vpns = Some(vec![]);
                r.a.s.hub.devices.clear();
                r.a.s.hub.icons_off = true;
            }
            r.a.open(v, true);
            for _ in 0..240 {
                let t = r.a.t + 0.016;
                r.go(t);
            }
            assert!(!r.a.dirty && !r.a.moving(), "{v:?}, con lo mínimo: {bare}");
        }
    }
}
#[test]
fn los_relojes_se_dibujan_una_vez_por_segundo() {
    let mut r = Rig::new();
    r.a.s.config.style.buddy = false;
    let now = r.now;
    r.a.s.hub.stopwatch = islet_plan::Stopwatch { since: Some(now.inst - Duration::from_millis(2300)), ..Default::default() };
    r.a.s.hub.call = Some(std::time::UNIX_EPOCH + Duration::from_secs_f64(now.unix - 5.6));
    let s = &r.a.s;
    let near = |l: HubLive, want: f32| assert!((l.next_second(s, &now).unwrap() - want).abs() < 0.006, "{l:?}");
    near(HubLive::Stopwatch, 0.7);
    near(HubLive::Call, 0.4);
    assert_eq!(HubLive::Pomodoro.next_second(s, &now), None, "parado no cuenta");
    r.a.s.hub.pomodoro = Some(crate::hub::demo::pomodoro(Status::Running { ends: now.inst + Duration::from_millis(90_250) }));
    assert!((HubLive::Pomodoro.next_second(&r.a.s, &now).unwrap() - 0.25).abs() < 0.006);
    r.a.open(View::Timers, true);
    r.a.s.hub.time = TimeTab::Stopwatch;
    assert!(r.a.hub_next_visual(&now) > 0.69);
}
#[test]
fn un_tema_desde_la_barra() {
    use islet_core::{Theme, Wear};
    let mut r = Rig::new();
    r.a.run(HubCmd::Wear(Theme::Paper, Wear::Classic).into());
    assert_eq!((r.a.s.config.theme, &r.a.s.config.style.wear), (Theme::Paper, &Wear::Classic));
    r.a.run(HubCmd::Wear(Theme::Paper, Wear::Season("night".into())).into());
    r.a.run(HubCmd::Buddy(false).into());
    r.a.run(HubCmd::Widgets(false).into());
    assert!(r.a.s.config.style == islet_core::Style { wear: Wear::Season("night".into()), buddy: false, widgets: false, ..Default::default() } && r.said(Out::Config));
}
