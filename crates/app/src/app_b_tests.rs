use super::*;
use crate::{activity::Live, clock::Now, demo, demo_b, services::News, shell::CANVAS, ui::id};
use islet_capture::{Code, CodeKind, Progress, Recorded, Rgb};
use islet_core::{Event, MediaState, Pixels, Shortcut};
use islet_gfx::Gfx;
use islet_online::{favorites::Liked, library::Song, lyrics::{Found, Outcome}, radio::Stations, translate::{Done, Translation}};
use std::time::Duration;

struct Rig {
    a: App,
    gfx: Gfx,
    now: Now,
}
impl Rig {
    fn new(f: impl FnOnce(&mut Config)) -> Self {
        let (mut s, now) = demo::state();
        s.config.tools = Default::default();
        f(&mut s.config);
        let mut a = App::new(s.config.clone(), true);
        a.s = s;
        (a.s.reminders, a.s.agents, a.s.media) = (Vec::new(), Vec::new(), None);
        let mut r = Self { a, gfx: Gfx::new_warp().unwrap(), now };
        r.go(1.0);
        r.a.out.clear();
        r
    }
    fn go(&mut self, t: f64) {
        self.now.t = t;
        self.a.wake(t);
        self.a.update(&self.now, 0.016);
        let (a, n) = (&mut self.a, &self.now);
        self.gfx.render_to_pixels(CANVAS.0 as u32, CANVAS.1 as u32, 1.0, |c| a.draw(c, n)).unwrap();
        self.a.drawn();
    }
    fn see(&mut self, v: View, t: f64) {
        self.a.pointer(Some((350.0, 120.0)));
        self.a.run(Cmd::Go(v));
        self.go(t);
        self.go(t + 1.0);
        self.a.out.clear();
    }
    fn at(&self, id: u64) -> (f32, f32) {
        self.a.ui.hits.iter().find(|h| h.id == id).unwrap_or_else(|| panic!("sin zona")).rect.center()
    }
    fn click(&mut self, id: u64) {
        let (x, y) = self.at(id);
        self.a.press(x, y, false);
        self.a.release(x, y);
    }
    fn orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.a.out).into_iter().filter_map(|o| if let Out::Extra(o) = o { Some(o) } else { None }).collect()
    }
    fn news(&mut self, n: NewsB) {
        self.a.news(News::Extra(n));
    }
    fn told(&self) -> Option<&Told> {
        match &self.a.notice {
            Some((Notice::Extra(t), _)) => Some(t),
            _ => None,
        }
    }
}
fn dot() -> Arc<Pixels> {
    demo::cover([0.0; 3], [0.5; 3], [1.0; 3])
}

/// Encender algo que sale de la PC siempre pasa por su aviso, y apagarlo no.
#[test]
fn nada_se_enciende_sin_leer_que_envia() {
    for m in Module::ALL {
        let mut r = Rig::new(|c| c.tools.lyrics = m == Module::Browsers);
        r.a.ui.section = Section::Modules;
        r.see(View::Settings, 2.0);
        let mut k = 3.0;
        // La fila puede quedar más abajo: se llega deslizando.
        while !r.a.ui.hits.iter().any(|h| h.id == id("modulo", m as u64)) && k < 20.0 {
            r.a.wheel(400.0, 200.0, -1.0);
            k += 1.0;
            r.go(k);
        }
        r.click(id("modulo", m as u64));
        assert!(!m.on(&r.a.s.config.tools), "{m:?} se encendió sin aviso");
        r.go(k + 1.0);
        assert_eq!(r.a.s.extra.asking, Some(m));
        r.a.run(Cmd::Extra(Do::NotNow));
        assert!(!m.on(&r.a.s.config.tools) && r.a.s.extra.asking.is_none());
        r.a.run(Cmd::Extra(Do::Allow(m)));
        assert!(m.on(&r.a.s.config.tools));
        assert_eq!(r.a.s.config.home_buttons.contains(&Quick::Voice), m == Module::Voice);
        r.a.run(Cmd::Extra(Do::TurnOff(m)));
        assert!(!m.on(&r.a.s.config.tools) && !r.a.s.config.home_buttons.contains(&Quick::Voice));
    }
}

#[test]
fn captura_de_punta_a_punta() {
    let mut r = Rig::new(|_| {});
    r.see(View::Capture, 2.0);
    r.click(id("cap", 0));
    assert!(!r.a.is_open());
    assert_eq!(r.orders(), [Order::Region(Then::Edit)]);
    // Sin selector propio, el de Windows.
    r.news(NewsB::Capture(CaptureEvent::NoPicker("no".into())));
    assert_eq!(std::mem::take(&mut r.a.out), [Out::Snip]);
    assert!(r.told().is_none());
    // Los demás no tienen con qué suplirse: lo dicen.
    r.a.run(Cmd::Extra(Do::ReadText));
    assert_eq!(r.orders(), [Order::Region(Then::Text)]);
    r.news(NewsB::Capture(CaptureEvent::NoPicker("motivo".into())));
    assert!(matches!(r.told(), Some(Told::Trouble(..))) && r.a.s.extra.trouble.as_deref() == Some("motivo"));
    assert!(!r.a.out.contains(&Out::Snip));

    // Con «Guardar y copiar» no pasa por el editor.
    r.a.s.config.tools.direct = true;
    r.a.act(Action::Snip);
    r.a.shortcut(Shortcut::Screen);
    assert_eq!(r.orders(), [Order::Region(Then::Keep), Order::Screen(Then::Keep)]);
    assert!(r.a.s.extra.trouble.is_none(), "lo anterior ya no viene al caso");
    for (a, o) in [(Action::ReadText, Order::Region(Then::Text)), (Action::PickColor, Order::PickColor), (Action::Record, Order::Region(Then::Record))] {
        r.a.act(a);
        assert_eq!(r.orders(), [o]);
    }

    let path = PathBuf::from(r"C:\Ejemplo\c.png");
    r.news(NewsB::Capture(CaptureEvent::Saved { path: path.clone(), thumb: dot(), copied: true }));
    // La misma copia llega por el portapapeles: no tapa el aviso con la miniatura.
    r.a.news(News::Core(Event::Clipboard(Vec::new())));
    assert!(matches!(r.told(), Some(Told::Saved(s)) if s.path == path && s.thumb.is_some()));
    r.go(4.0);
    r.go(5.0);
    assert!(r.a.ui.hits.iter().any(|h| matches!(&h.kind, Kind::Button(Cmd::OpenFile(p)) if *p == path)), "el aviso trae Abrir");
    r.news(NewsB::Capture(CaptureEvent::Color { color: Rgb(1, 2, 3), text: "#010203".into(), copied: true, recent: vec![Rgb(1, 2, 3)] }));
    assert!(matches!(r.told(), Some(Told::Color(..))) && r.a.s.extra.colors.len() == 1);
}

/// Un código se enseña; abrirlo es siempre otro clic.
#[test]
fn un_codigo_nunca_se_abre_solo() {
    let mut r = Rig::new(|_| {});
    let url = "https://ejemplo.mx/menu?mesa=4";
    r.news(NewsB::Capture(CaptureEvent::Codes(vec![Code { kind: CodeKind::Qr, text: url.into() }])));
    for t in 2..8 {
        r.go(t as f64 * 0.5);
    }
    assert!(r.a.is_open() && r.a.shell.view == View::Capture);
    assert!(!r.a.out.iter().any(|o| matches!(o, Out::OpenLink(_) | Out::OpenFile(_))));
    r.click(id("cod-abrir", 0));
    assert!(r.a.out.contains(&Out::OpenLink(url.into())));
    // Lo que no es un enlace no trae el botón.
    r.news(NewsB::Capture(CaptureEvent::Codes(vec![Code { kind: CodeKind::Qr, text: "file:///C:/Windows/System32/calc.exe".into() }])));
    r.go(5.0);
    r.go(6.0);
    assert!(r.a.is_open() && !r.a.ui.hits.iter().any(|h| h.id == id("cod-abrir", 0)));
    r.news(NewsB::Capture(CaptureEvent::Codes(Vec::new())));
    assert!(r.a.s.extra.codes.is_some(), "los de antes siguen");
}

#[test]
fn grabacion_en_la_isla() {
    let mut r = Rig::new(|_| {});
    r.news(NewsB::Capture(CaptureEvent::Starting));
    r.go(2.0);
    assert_eq!(r.a.live.0, Live::Recording);
    r.news(NewsB::Capture(CaptureEvent::Recording(Progress { elapsed: Duration::from_secs(3), bytes: 2_000_000, ..Default::default() })));
    r.go(3.0);
    r.go(4.0);
    let button = |r: &Rig, d: Do| r.a.ui.hits.iter().find(|h| h.kind == Kind::Button(Cmd::Extra(d.clone()))).map(|h| h.id);
    let pause = button(&r, Do::PauseRecording(true)).expect("se puede pausar desde la isla cerrada");
    r.click(pause);
    assert_eq!(r.orders(), [Order::PauseRecording(true)]);
    let stop = button(&r, Do::StopRecording).expect("y detener");
    r.click(stop);
    assert_eq!(r.orders(), [Order::StopRecording]);
    // Con una grabación en marcha, el atajo la detiene.
    r.a.act(Action::Record);
    assert_eq!(r.orders(), [Order::StopRecording]);
    // Bloquear cierra el micrófono de lo que se graba.
    r.a.locked();
    assert_eq!(r.orders(), [Order::CloseMicrophone]);
    // Detenerla mientras se preparaba no es un error.
    r.news(NewsB::Capture(CaptureEvent::RecordCancelled));
    assert!(r.a.s.extra.recording.is_none() && r.a.s.extra.trouble.is_none() && r.told().is_none());
    r.a.locked();
    assert_eq!(r.orders(), []);
    r.news(NewsB::Capture(CaptureEvent::Recorded(Recorded { path: r"C:\Ejemplo\v.mp4".into(), duration: Duration::from_secs(65), bytes: 9_400_000, size: (1920, 1080), hardware: true, end: End::DiskFull })));
    assert!(r.a.s.extra.recording.is_none());
    assert!(matches!(r.told(), Some(Told::Saved(s)) if s.detail == "1:05 · 9.4 MB · se llenaba el disco"));
}

/// A media grabación se apaga de verdad; encender espera a la próxima.
#[test]
fn sonido_a_media_grabacion() {
    let mut r = Rig::new(|c| c.tools.record_mic = true);
    r.news(NewsB::Capture(CaptureEvent::Recording(Progress { microphone: true, ..Default::default() })));
    r.see(View::Capture, 2.0);
    let mut k = 4.0;
    while !r.a.ui.hits.iter().any(|h| h.id == id("cap-micro", 0) && h.rect.bottom() < 330.0) && k < 20.0 {
        r.a.wheel(400.0, 200.0, -1.0);
        k += 1.0;
        r.go(k);
    }
    r.click(id("cap-micro", 0));
    assert!(!r.a.s.config.tools.record_mic, "apagar vale siempre");
    r.news(NewsB::Capture(CaptureEvent::Recording(Progress::default())));
    r.go(k + 1.0);
    for key in ["cap-micro", "cap-pc"] {
        r.click(id(key, 0));
        assert!(!r.a.s.config.tools.record_mic && !r.a.s.config.tools.record_sound);
        assert_eq!(r.a.s.extra.voice.said.take().unwrap().0, "Se elige antes de grabar");
    }
    r.news(NewsB::Capture(CaptureEvent::RecordCancelled));
    r.go(k + 2.0);
    r.click(id("cap-micro", 0));
    assert!(r.a.s.config.tools.record_mic);
}

/// Al despertar llegan juntos el video que se cerró y el Pomodoro que venció: se ven los dos.
#[test]
fn despertar_con_video_y_pomodoro() {
    use crate::hub::{activity::HubNotice, HubNews};
    use islet_plan::{Cause, Phase, PlanEvent};
    let mut r = Rig::new(|_| ());
    r.news(NewsB::Capture(CaptureEvent::Recording(Progress::default())));
    r.go(2.0);
    let saved = Recorded { path: r"C:\Ejemplo\v.mp4".into(), duration: Duration::from_secs(65), bytes: 9_400_000, size: (1920, 1080), hardware: true, end: End::Suspended };
    r.news(NewsB::Capture(CaptureEvent::Recorded(saved)));
    assert!(r.a.s.extra.recording.is_none() && r.a.s.extra.last.as_ref().unwrap().detail.ends_with("se suspendió la PC"));
    // Ocho horas después.
    let t = 8.0 * 3600.0;
    r.a.wake(t);
    r.a.news(News::Hub(HubNews::Plan(PlanEvent::PhaseChanged { from: Phase::Work, to: Phase::ShortBreak, cause: Cause::FinishedAway })));
    r.go(t);
    assert!(matches!(r.a.notice, Some((Notice::Hub(HubNotice::Phase(..)), _))), "{:?}", r.a.notice);
    r.go(t + 8.1);
    assert!(matches!(r.told(), Some(Told::Saved(_))));
    r.go(t + 15.0);
    assert!(r.a.notice.is_none() && r.a.waiting.is_none());
    // Sin Pomodoro, el del video se repite aunque venciera dormida.
    r.a.say(Notice::Extra(Told::Saved(r.a.s.extra.last.clone().unwrap())));
    r.go(2.0 * t);
    assert!(matches!(r.told(), Some(Told::Saved(_))));
    r.go(2.0 * t + 6.1);
    assert!(r.told().is_none());
}
/// Grabando, el punto rojo se ve aunque a la vez suene una alarma y haya una llamada.
#[test]
fn el_punto_rojo_no_lo_tapa_nadie() {
    let mut r = Rig::new(|_| ());
    r.news(NewsB::Capture(CaptureEvent::Recording(Progress::default())));
    let spec = islet_plan::AlarmSpec { hour: 7, minute: 0, days: 0, enabled: true, label: "x".into() };
    r.a.s.hub.ringing = vec![islet_plan::Alarm { id: 1, spec, snoozed: None, next: None }];
    r.a.s.hub.call = Some(std::time::SystemTime::now());
    for n in [None, Some(Notice::Volume), Some(Notice::Charging(true))] {
        let (main, second) = crate::activity::pick(&r.a.s, n.as_ref());
        assert!(main != Live::Recording && second == Some(Live::Recording), "{main:?} {second:?}");
    }
}

/// Windows llama «Islet» a su reproductor y a su navegador: solo el primero cuenta como música.
#[test]
fn letra_de_la_musica_propia() {
    use islet_core::MediaKind;
    use islet_online::{lyrics::OWN_PLAYER, player::{PlayerState, Source}};
    let mut r = Rig::new(|c| c.tools.lyrics = true);
    let m = MediaState { title: "Pista".into(), app: "Islet".into(), kind: MediaKind::Music, ..Default::default() };
    r.a.news(News::Core(Event::Media(Some(m.clone()))));
    let app = |r: &mut Rig| r.orders().into_iter().find_map(|o| if let Order::Track(t) = o { t.map(|t| t.app) } else { None });
    assert_eq!(app(&mut r).as_deref(), Some("Islet"));
    let own = PlayerState { source: Some(Source::File(Song { path: r"D:\M\Pista.mp3".into(), name: "Pista".into() })), title: "Pista".into(), ..Default::default() };
    r.news(NewsB::Player(own));
    assert_eq!(app(&mut r).as_deref(), Some(OWN_PLAYER), "aunque el reproductor avise después");
    r.a.news(News::Core(Event::Media(Some(MediaState { title: "Video del navegador".into(), ..m }))));
    assert_eq!(app(&mut r).as_deref(), Some("Islet"));
}

#[test]
fn letra_de_lo_que_suena() {
    let song = |t: &str| Some(MediaState { title: t.into(), artist: "A".into(), app: "Reproductor".into(), playing: true, duration: Duration::from_secs(200), ..Default::default() });
    let mut r = Rig::new(|_| {});
    r.a.news(News::Core(Event::Media(song("Uno"))));
    assert_eq!(r.orders(), [], "apagada no pregunta por nada");
    r.a.run(Cmd::Extra(Do::Allow(Module::Lyrics)));
    let track = |r: &mut Rig| r.orders().into_iter().find_map(|o| if let Order::Track(t) = o { Some(t) } else { None });
    let one = track(&mut r).flatten().expect("la que ya sonaba");
    r.a.news(News::Core(Event::Media(song("Uno"))));
    assert_eq!(track(&mut r), None, "una vez por canción");
    r.a.news(News::Core(Event::Media(song("Dos"))));
    let two = track(&mut r).flatten().unwrap();
    // La respuesta tardía de la anterior no se pinta en esta.
    r.news(NewsB::Lyrics(Found { track: one, outcome: Outcome::Found(Default::default()) }));
    assert!(r.a.s.extra.lyrics().is_none());
    r.news(NewsB::Lyrics(Found { track: two, outcome: Outcome::Found(Default::default()) }));
    assert!(r.a.s.extra.lyrics().is_some());
    r.a.run(Cmd::Extra(Do::TurnOff(Module::Lyrics)));
    assert_eq!(track(&mut r), Some(None));
    assert!(r.a.s.extra.lyrics().is_none());

    r.see(View::Media, 2.0);
    r.click(id("m-gusta", 0));
    assert_eq!(r.orders(), [Order::Like(Liked { title: "Dos".into(), artist: "A".into() })]);
}

#[test]
fn musica_propia() {
    let mut r = Rig::new(|c| c.tools.music_folder = Some(r"D:\M".into()));
    r.see(View::Media, 2.0);
    r.a.run(Cmd::Extra(Do::Tab(MusicTab::Files)));
    assert_eq!(r.orders(), [Order::Scan(r"D:\M".into())]);
    let songs: Vec<Song> = (0..1500).map(|i| Song { path: format!(r"D:\M\Pista {i}.mp3").into(), name: format!("Pista {i}") }).collect();
    r.news(NewsB::Songs(library::Scanned { folder: r"D:\Otra".into(), songs: Default::default() }));
    assert!(r.a.s.extra.songs.is_none(), "de una carpeta que ya no es");
    r.news(NewsB::Songs(library::Scanned { folder: r"D:\M".into(), songs: Arc::new(songs) }));
    r.go(4.0);
    r.go(5.0);
    // Miles de filas no se dibujan ni se registran todas.
    assert!(r.a.ui.hits.len() < 60);
    r.a.run(Cmd::Extra(Do::PlaySong(1400)));
    assert!(matches!(&r.orders()[..], [Order::PlayFiles(l, 900)] if l.len() == 1000 && l[900].name == "Pista 1400"));
    // Sin campo elegido, escribir busca.
    r.a.insert("pista 77");
    r.go(6.0);
    assert!(r.a.s.extra.matching.iter().any(|s| s.name == "Pista 77") && r.a.s.extra.matching.len() < 100);
}

#[test]
fn radio_y_sin_internet() {
    let mut r = Rig::new(|c| c.tools.radio = true);
    r.see(View::Media, 2.0);
    r.a.run(Cmd::Extra(Do::Tab(MusicTab::Radio)));
    r.a.insert("noche");
    r.a.run(Cmd::Submit(FieldId::Station));
    assert_eq!(r.orders(), [Order::Stations("noche".into())]);
    r.news(NewsB::Searching(2));
    r.news(NewsB::Found(Stations { id: 1, result: Ok(Vec::new()) }));
    assert!(r.a.s.extra.found.is_none(), "respuesta de una búsqueda anterior");
    let mut c = r.a.s.config.clone();
    c.offline = true;
    r.a.configure(c);
    assert!(r.a.s.extra.searching.is_none());
    r.go(4.0);
    r.go(5.0);
    assert!(r.a.typing_into().is_none());
}

#[test]
fn clima_ampliado_aparte() {
    let mut r = Rig::new(|_| {});
    let sky = demo_b::sky(r.now.secs() as i64);
    // Quien ya tenía clima no recibe lo nuevo sin pedirlo.
    r.see(View::Weather, 2.0);
    assert_eq!(r.orders(), []);
    r.news(NewsB::Sky(SkyEvent::Updated(sky.clone())));
    assert!(r.a.s.extra.sky.is_none());
    r.click(id("clima-mas", 0));
    r.go(4.0);
    r.go(5.0);
    assert!(!r.a.s.config.tools.sky);
    r.click(id("si", Module::Sky as u64));
    assert!(r.a.s.config.tools.sky);
    r.news(NewsB::Sky(SkyEvent::Updated(sky)));
    assert!(r.a.s.extra.sky.is_some());
    let mut c = r.a.s.config.clone();
    c.place = Some(demo::cities()[0].clone());
    r.a.configure(c);
    assert!(r.a.s.extra.sky.is_none(), "era de otra ciudad");
}

/// Un texto, un envío: lo que no cabe se avisa, no se parte.
#[test]
fn traducir_es_un_solo_envio() {
    let mut r = Rig::new(|_| {});
    r.a.run(Cmd::Extra(Do::Translate("hello world".into())));
    assert_eq!(r.orders(), [], "apagada: enseña qué implica");
    assert!(r.a.is_open() && r.a.shell.view == View::Translate);
    r.a.run(Cmd::Extra(Do::Allow(Module::Translate)));
    assert_eq!(r.orders(), [], "encenderla no manda lo que hubiera");
    r.a.run(Cmd::Extra(Do::TranslateNow));
    assert_eq!(r.orders(), [Order::Translate("hello world".into())]);
    r.news(NewsB::Translating(1));
    let done = |id, t: &str| NewsB::Translated(Done { id, result: Ok(Translation { text: t.into(), from: "en".into(), to: "es".into() }) });
    r.news(done(9, "otra"));
    assert!(r.a.s.extra.translation.result.is_none());
    r.news(done(1, "hola mundo"));
    assert!(matches!(&r.a.s.extra.translation.result, Some(Ok(t)) if t.text == "hola mundo"));

    let long = "This sentence is repeated many times. ".repeat(40);
    r.a.run(Cmd::Extra(Do::Translate(long.clone())));
    r.a.run(Cmd::Extra(Do::TranslateNow));
    assert_eq!(r.orders(), [], "no cabe: no sale nada");
    r.a.run(Cmd::Extra(Do::Fit));
    r.a.run(Cmd::Extra(Do::TranslateNow));
    assert!(matches!(&r.orders()[..], [Order::Translate(t)] if translate::size(t) <= translate::LIMIT && long.starts_with(t.as_str())));
    // «Sin internet» a medio camino.
    r.news(NewsB::Translating(2));
    let mut c = r.a.s.config.clone();
    c.offline = true;
    r.a.configure(c);
    assert_eq!(r.orders(), [Order::StopTranslating]);
    r.a.run(Cmd::Extra(Do::TranslateNow));
    assert_eq!(r.orders(), []);
}

#[test]
fn chats_y_borrar_en_dos_pasos() {
    let mut r = Rig::new(|c| c.tools.chats = true);
    r.see(View::Chats, 2.0);
    r.news(NewsB::Sessions(vec!["claude"]));
    r.go(4.0);
    let wipe = id("chat-borrar", 1);
    let (x, y) = r.at(id("chat", 1));
    r.a.pointer(Some((x, y)));
    r.go(4.2);
    r.go(4.4);
    r.click(wipe);
    assert_eq!(r.orders(), [], "el primero solo pregunta");
    r.go(5.0);
    r.click(wipe);
    assert_eq!(r.orders(), [Order::EraseChat("claude")]);
    assert_eq!(r.a.s.extra.erasing, ["claude"]);
    // La ficha queda bloqueada: abrirla volvería a llenar la carpeta.
    r.a.run(Cmd::Extra(Do::Chat(islet_online::chats::by_id("claude").unwrap())));
    r.a.run(Cmd::Extra(Do::EraseChat("claude")));
    assert!(r.orders().is_empty() && r.a.is_open());
    r.news(NewsB::Erased("claude", true));
    r.news(NewsB::Sessions(Vec::new()));
    assert!(r.a.s.extra.erasing.is_empty() && r.a.s.extra.sessions.is_empty());

    let chat = islet_online::chats::by_id("claude").unwrap();
    r.a.run(Cmd::Extra(Do::Chat(chat)));
    assert!(!r.a.is_open());
    assert_eq!(r.orders(), [Order::Chat(chat)]);
    r.news(NewsB::Chat("claude", WebEvent::Shown));
    // El cierre del que se cambió por otro no apaga el nuevo.
    r.news(NewsB::Chat("gemini", WebEvent::Closed));
    assert_eq!(r.a.s.extra.chat, Some("claude"));
    r.news(NewsB::Chat("claude", WebEvent::Closed));
    assert_eq!(r.a.s.extra.chat, None);
}

/// Apagar el módulo no deja sesiones olvidadas: lo dice, y se borran desde ahí, también sin internet.
#[test]
fn las_sesiones_se_borran_con_los_chats_apagados() {
    let mut r = Rig::new(|c| c.tools.chats = true);
    r.a.run(Cmd::Extra(Do::TurnOff(Module::Chats)));
    assert_eq!(r.orders(), [Order::AboutChats]);
    r.news(NewsB::Sessions(vec!["claude", "gemini"]));
    assert!(matches!(r.told(), Some(Told::Trouble(_, _, View::Chats))));
    let wipe = id("chat-borrar-todo", 0);
    for (chats, offline, t) in [(false, false, 2.0), (true, true, 12.0)] {
        (r.a.s.config.tools.chats, r.a.s.config.offline) = (chats, offline);
        r.see(View::Chats, t);
        r.click(wipe);
        assert_eq!(r.orders(), [], "el primero solo pregunta");
        r.go(t + 2.0);
        r.click(wipe);
        assert_eq!(r.orders(), [Order::EraseChat("claude"), Order::EraseChat("gemini")]);
        r.news(NewsB::Erased("claude", true));
        r.news(NewsB::Erased("gemini", false));
        assert!(r.a.s.extra.erasing.is_empty());
        r.go(t + 4.0);
    }
    r.news(NewsB::Sessions(Vec::new()));
    r.go(20.0);
    assert!(!r.a.ui.hits.iter().any(|h| h.id == wipe));
}

/// El micrófono vive lo que dura la pulsación, termine como termine.
#[test]
fn voz_solo_mientras_se_mantiene() {
    let mic = |r: &Rig| r.a.ui.hits.iter().find(|h| App::is_mic(&h.kind)).map(|h| h.rect.center());
    let mut r = Rig::new(|_| {});
    r.a.shortcut(Shortcut::Voice);
    assert_eq!(r.orders(), [], "apagada no abre nada");
    assert_eq!(r.a.s.extra.asking, Some(Module::Voice));
    r.a.run(Cmd::Extra(Do::Allow(Module::Voice)));
    r.see(View::Home, 2.0);
    let (x, y) = mic(&r).expect("al encenderla aparece su botón en Inicio");
    r.a.pointer(Some((x, y)));
    r.a.press(x, y, false);
    assert_eq!(r.orders(), [Order::Listen(true)]);
    r.news(NewsB::Voice(VoiceEvent::Listening));
    // Mover la mano no lo convierte en ordenar botones.
    r.a.pointer(Some((x + 40.0, y)));
    r.go(4.0);
    assert!(r.a.ui.sorting.is_none() && r.a.s.extra.voice.held);
    r.a.release(x + 40.0, y);
    assert_eq!(r.orders(), [Order::Listen(false)]);
    assert!(!r.a.s.extra.voice.held);
    r.news(NewsB::Voice(VoiceEvent::Heard { id: "temporizador".into(), number: Some(5), confidence: 0.9 }));
    assert!(r.a.out.contains(&Out::Act(Action::AddTimer { secs: 300, text: String::new() })));
    assert_eq!(r.a.s.extra.voice.said.as_ref().unwrap().0, "Temporizador de 5 minutos");
    assert_eq!(r.a.s.extra.voice.ear, Ear::Idle);
    r.a.out.clear();

    // Soltar sin aviso (la ventana perdió el ratón) también lo cierra.
    r.go(8.0);
    let (x, y) = mic(&r).unwrap();
    r.a.press(x, y, false);
    r.a.cancel();
    assert_eq!(r.orders(), [Order::Listen(true), Order::Listen(false)]);
    // Con el atajo: repetirlo no lo abre dos veces.
    r.a.shortcut(Shortcut::Voice);
    r.a.shortcut(Shortcut::Voice);
    assert!(r.a.s.extra.voice.key && r.a.next_logic_b() < 0.05);
    r.a.listen(false, true);
    assert_eq!(r.orders(), [Order::Listen(true), Order::Listen(false)]);
    // Apagarla en Ajustes calla lo que llegue tarde.
    r.a.run(Cmd::Extra(Do::TurnOff(Module::Voice)));
    r.a.out.clear();
    r.news(NewsB::Voice(VoiceEvent::Heard { id: "silenciar".into(), number: None, confidence: 0.9 }));
    assert!(r.a.out.is_empty());
}
#[test]
fn abrir_un_programa_del_menu_inicio_por_voz() {
    let mut r = Rig::new(|_| {});
    assert!(!r.a.wants().launcher && !r.a.widget_wants().launcher, "sin voz no se leen los programas");
    r.a.run(Cmd::Extra(Do::Allow(Module::Voice)));
    assert!(r.a.wants().launcher && r.a.widget_wants().launcher);
    r.a.s.extra.programs = Arc::new(vec![islet_watch::App::new("Tienda!App".into(), "Calculadora".into(), String::new(), String::new())]);
    r.a.out.clear();
    r.news(NewsB::Voice(VoiceEvent::Heard { id: "app:Tienda!App".into(), number: None, confidence: 0.9 }));
    assert!(r.a.out.contains(&HubOut::OpenApp("Tienda!App".into()).into()));
    r.a.run(Cmd::Extra(Do::TurnOff(Module::Voice)));
    assert!(r.a.s.extra.programs.is_empty() && !r.a.wants().launcher);
}
#[test]
fn el_personaje_escucha_y_celebra() {
    use islet_look::Mood;
    let mut r = Rig::new(|c| c.tools.voice = true);
    r.a.s.battery = None;
    r.a.listen(true, false);
    r.news(NewsB::Voice(VoiceEvent::Listening));
    r.go(2.0);
    assert_eq!(r.a.ui.buddy.mood(), Mood::Listening);
    r.a.listen(false, false);
    r.news(NewsB::Voice(VoiceEvent::NotUnderstood));
    r.go(6.0);
    assert_ne!(r.a.ui.buddy.mood(), Mood::Listening);
    r.news(NewsB::Capture(CaptureEvent::Saved { path: r"C:\x.png".into(), thumb: dot(), copied: true }));
    r.go(6.1);
    assert_eq!(r.a.ui.buddy.mood(), Mood::Happy);
}
