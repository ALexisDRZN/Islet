//! Datos inventados y escenas de `--shot` para captura, música propia, letra, clima ampliado, traducción, chats y voz.
use crate::{
    activity::{Live, Notice}, activity_b::Told, clock::Now, demo, state::State, state_b::{Ear, Lyric, Module, MusicTab, Recording, Saved, Translating}, ui::{id, FieldId, Ui}, views::{settings::Section, View},
};
use islet_capture::{Code, CodeKind, OcrLanguage, Progress, Rgb};
use islet_core::{Quick, Spring};
use islet_online::{
    favorites::Liked, library::Song, lyrics::{Line, Lyrics, Outcome}, player::{PlayerState, Source, Status}, radio::Station, sky::{Air, Hour, Quarter, Sky, Sun}, translate::{TranslateError, Translation}, Problem,
};
use std::{sync::Arc, time::Duration};

pub const COMPACT: &[&str] = &[
    "compact-graba", "compact-graba-pausa", "compact-graba-prepara", "compact-graba+musica", "compact-graba+llamada", "compact-graba+tira", "compact-voz", "compact-voz-abre", "compact-voz-dicho", "compact-captura-guardada", "compact-captura-copiada", "compact-video-guardado", "compact-color", "compact-captura-error", "compact-letra",
];
pub const VIEWS: &[&str] = &[
    "captura-nada", "captura-graba", "captura-graba-cerrado", "captura-graba-opciones", "captura-pausa", "captura-codigo", "captura-codigo-largo", "captura-error", "captura-fin",
    "musica-letra", "musica-letra-aviso", "musica-letra-quieta", "musica-letra-navegador", "musica-letra-navegador-aviso", "musica-letra-busca", "musica-letra-instrumental", "musica-gusta",
    "musica-radio-aviso", "musica-radio", "musica-radio-nada", "musica-radio-hallada", "musica-radio-falla", "musica-radio-sin-internet", "musica-archivos", "musica-archivos-nada", "musica-archivos-leyendo", "musica-gustan", "musica-gustan-nada",
    "clima-mas", "clima-mas-fin", "clima-mas-noche", "clima-mas-cargando", "clima-mas-aviso",
    "traducir-escribe", "traducir-largo", "traducir-espera", "traducir-listo", "traducir-error", "traducir-sin-internet", "traducir-aviso",
    "chats-aviso", "chats-abierto", "chats-borra", "chats-sin-internet",
    "inicio-graba", "inicio-voz", "inicio-voz-dicho", "ajustes-modulos-medio", "ajustes-modulos-aviso", "ajustes-modulos-encendidos",
];

pub fn sky(now: i64) -> Arc<Sky> {
    let (rise, set) = (now - 7 * 3600 - 1200, now + 3 * 3600 + 1500);
    let quarter = now / 900 * 900;
    let hour = now / 3600 * 3600;
    Arc::new(Sky {
        place: demo::place(),
        utc_offset: -6 * 3600,
        observed_at: now - 500,
        uv: Some(4.3),
        uv_max: Some(6.8),
        pressure: Some(1016.4),
        pressure_change: Some(-1.8),
        visibility_km: Some(18.0),
        gusts: Some(31.0),
        suns: vec![Sun { rise, set }, Sun { rise: rise + 86_400, set: set + 86_400 }],
        quarters: (0..24).map(|i| Quarter { time: quarter + i * 900, rain: if (3..9).contains(&i) { 0.4 } else { 0.0 } }).collect(),
        hours: (0..12).map(|i| Hour { time: hour + i * 3600, rain: if (1..3).contains(&i) { 1.4 } else { 0.0 }, chance: Some([20, 65, 70, 40, 20, 10, 5, 5, 5, 0, 0, 0][i as usize]), code: 3, uv: Some(3.0), gusts: Some(28.0) }).collect(),
        air: Some(Air { aqi: 34, pm2_5: Some(9.1), pm10: Some(17.0) }),
    })
}
fn stations() -> Vec<Station> {
    [("Radio Marea", "México", "MP3", 128), ("Jazz de Medianoche", "España", "AAC", 64), ("Clásica del Valle", "Colombia", "MP3", 192), ("Onda Lenta 98.3", "Argentina", "AAC", 96), ("La Voz de la Montaña y sus Pueblos Vecinos, Frecuencia Modulada", "Guatemala", "MP3", 48)]
        .iter()
        .enumerate()
        .map(|(i, (n, c, k, b))| Station { name: n.to_string(), url: format!("https://radio{i}.example/en-vivo"), country: c.to_string(), codec: k.to_string(), kbps: *b })
        .collect()
}
fn songs() -> Arc<Vec<Song>> {
    let names = ["Los Faros del Sur - Marea baja", "Los Faros del Sur - Ventana al puerto", "Trío Lucero - Canción para dormir un gato que no se quiere dormir nunca", "Nube Norte - Kilómetro cero", "Nube Norte - Regreso", "Grabación de la sala"];
    Arc::new(names.iter().enumerate().map(|(i, n)| Song { path: format!(r"D:\Ejemplo\Música\{}\{n}.mp3", if i < 2 { "Faros" } else { "Varios" }).into(), name: n.to_string() }).collect())
}
fn lyrics() -> Arc<Lyrics> {
    let text = ["Se fue bajando el agua despacito", "y el muelle se quedó mirando al sur", "", "Dejaste tu paraguas en la arena", "y una canción a medio terminar", "Marea baja, marea baja", "enséñame el camino para andar", "Las lámparas se encienden una a una", "y el faro cuenta barcos sin dormir", "Marea baja, marea baja", "mañana volveremos a subir"];
    Arc::new(Lyrics { lines: text.iter().enumerate().map(|(i, t)| Line { at: Duration::from_secs(58 + 6 * i as u64), text: t.to_string() }).collect(), synced: true, instrumental: false })
}
fn sing(s: &mut State, outcome: Option<Outcome>) {
    // Islet llama «Reproductor» a Firefox, que pide su permiso aparte.
    s.media.iter_mut().filter(|m| m.app == "Reproductor").for_each(|m| m.app = "Música".into());
    s.config.tools.lyrics = true;
    s.extra.show_lyrics = true;
    s.extra.song = Lyric { track: None, outcome };
}
fn on(paused: bool) -> Option<Recording> {
    Some(Recording::On(Progress { elapsed: Duration::from_secs(92), bytes: 23_400_000, paused, system_sound: false, microphone: true }))
}
/// La cápsula de la grabación: con un juego, sola y en pausa.
pub fn taping(s: &mut State, n: usize) {
    s.extra.recording = on(n == 2);
    if n > 0 {
        s.fps = Default::default();
    }
}
fn shot() -> Saved {
    Saved { path: r"C:\Ejemplo\Captura 2026-12-29 14.31.50.png".into(), thumb: Some(demo::cover([0.10, 0.30, 0.42], [0.36, 0.78, 0.68], [0.98, 0.93, 0.75])), detail: "También quedó copiada".into() }
}
fn fill_capture(s: &mut State) {
    s.extra.last = Some(shot());
    s.extra.colors = [0xE8604C, 0xF2B544, 0x5BB98B, 0x3E7CB1, 0x1F2A44, 0xF7F3E9, 0x9A6FB0].map(|v: u32| Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)).into();
    equip(s);
}
/// Una PC con todo lo que Windows puede traer.
pub fn equip(s: &mut State) {
    s.extra.pc = Some(crate::state_b::Pc { voice: true, encoder: true, web: true });
    s.extra.languages = [("es-MX", "Español (México)"), ("en-US", "Inglés (Estados Unidos)")].map(|(t, n)| OcrLanguage { tag: t.into(), name: n.into() }).into();
}

/// Lo que enseña la isla cerrada.
pub fn compact(variant: &str, s: &mut State, now: &Now) -> Option<(Live, Option<Live>)> {
    let said = |t| (Live::Notice(Notice::Extra(t)), None);
    Some(match variant {
        "graba" | "graba-pausa" | "graba-prepara" | "graba+musica" | "graba+llamada" | "graba+tira" => {
            s.extra.recording = if variant == "graba-prepara" { Some(Recording::Starting) } else { on(variant == "graba-pausa") };
            s.config.tucked = variant == "graba+tira";
            let next = match variant {
                "graba+musica" => Some(Live::Music),
                "graba+llamada" => {
                    crate::hub::demo::busy(&mut s.hub, now.secs());
                    crate::hub::activity::call(s)
                }
                _ => None,
            };
            (Live::Recording, next)
        }
        "voz" | "voz-abre" => {
            s.extra.voice.ear = if variant == "voz" { Ear::Listening } else { Ear::Opening };
            (Live::Voice, None)
        }
        "voz-dicho" => said(Told::Heard("Temporizador de 10 minutos".into())),
        "captura-guardada" => said(Told::Saved(shot())),
        "captura-copiada" => said(Told::Copied(shot().thumb?)),
        "video-guardado" => said(Told::Saved(Saved { path: r"C:\Ejemplo\Video.mp4".into(), thumb: None, detail: "1:32 · 23.4 MB".into() })),
        "color" => said(Told::Color(Rgb(232, 96, 76), "#E8604C".into(), true)),
        "captura-error" => said(Told::Trouble("No se pudo grabar", "Windows no dejó abrir el micrófono.".into(), View::Capture)),
        "letra" => {
            sing(s, Some(Outcome::Found(lyrics())));
            s.config.tools.lyrics_compact = true;
            (Live::Music, None)
        }
        _ => return None,
    })
}
/// Some(true): escena lista. Some(false): no es de aquí.
pub fn view(v: View, variant: &str, s: &mut State, ui: &mut Ui, now: &Now) -> Option<bool> {
    let end = |ui: &mut Ui, key| ui.scrolls.insert(key, Spring { target: 9999.0, ..Spring::new(0.0, 0.2, 1.0) });
    let long = "Hola, equipo: la entrega se mueve al jueves por la mañana. Por favor revisen la lista de materiales y confirmen que las cajas grandes caben en la camioneta. ";
    match v {
        View::Capture => {
            if variant != "nada" {
                fill_capture(s);
            }
            let link = |t: &str| Code { kind: CodeKind::Qr, text: t.into() };
            match variant {
                "" | "nada" => {}
                "graba" => (s.extra.recording, s.config.tools.record_mic) = (on(false), true),
                // Se abrió con sonido y micrófono, y el micrófono se cerró a la mitad.
                "graba-cerrado" => {
                    s.extra.recording = Some(Recording::On(Progress { elapsed: Duration::from_secs(92), bytes: 23_400_000, paused: false, system_sound: true, microphone: false }));
                    (s.config.tools.record_mic, s.config.tools.record_sound) = (true, true);
                }
                "graba-opciones" => {
                    (s.extra.recording, s.config.tools.record_mic) = (on(false), true);
                    ui.scrolls.insert(id("captura", 0), Spring { target: 250.0, ..Spring::new(250.0, 0.2, 1.0) });
                }
                "pausa" => s.extra.recording = on(true),
                "codigo" => s.extra.codes = Some(vec![link("https://menu.ejemplo.mx/mesa/12"), link("Mesa 12 · Terraza")]),
                "codigo-largo" => s.extra.codes = Some(vec![link(&format!("https://banco.ejemplo.com.otro-sitio.example/entrar?{}", "clave=0123456789abcdef&".repeat(14)))]),
                "error" => s.extra.trouble = Some("Windows no deja que las aplicaciones usen el micrófono. Se cambia en Configuración, Privacidad y seguridad, Micrófono.".into()),
                "fin" => {
                    end(ui, id("captura", 0));
                }
                _ => return None,
            }
        }
        View::Media if variant.split('-').next().is_some_and(|k| matches!(k, "letra" | "gusta" | "radio" | "archivos" | "gustan")) => {
            let m = s.media.as_ref()?;
            let liked = |t: &str, a: &str| Liked { title: t.into(), artist: a.into() };
            let now_liked = liked(&m.title, &m.artist);
            s.config.tools.radio = true;
            s.config.tools.music_folder = Some(r"D:\Ejemplo\Música".into());
            let x = &mut s.base.config;
            let e = &mut s.extra;
            e.stations = stations()[..3].to_vec();
            let radio = PlayerState { source: Some(Source::Radio(stations()[1].clone())), status: Status::Playing, ..Default::default() };
            match variant {
                "letra" => sing(s, Some(Outcome::Found(lyrics()))),
                "letra-aviso" => e.show_lyrics = true,
                "letra-quieta" => sing(s, Some(Outcome::Found(Arc::new(Lyrics { synced: false, ..(*lyrics()).clone() })))),
                "letra-navegador" | "letra-navegador-aviso" => {
                    s.media.as_mut()?.app = "MSEdge".into();
                    sing(s, Some(Outcome::Skipped));
                    s.extra.asking = (variant != "letra-navegador").then_some(Module::Browsers);
                }
                "letra-busca" => sing(s, None),
                "letra-instrumental" => sing(s, Some(Outcome::Found(Arc::new(Lyrics { instrumental: true, ..Default::default() })))),
                "gusta" => e.likes = vec![now_liked],
                "radio-aviso" => (e.tab, x.tools.radio) = (MusicTab::Radio, false),
                "radio" => (e.tab, e.player) = (MusicTab::Radio, radio),
                "radio-nada" => (e.tab, e.stations) = (MusicTab::Radio, Vec::new()),
                "radio-hallada" => {
                    (e.tab, e.found) = (MusicTab::Radio, Some(Ok(stations())));
                    ui.field(FieldId::Station).insert("noche");
                }
                "radio-falla" => (e.tab, e.found) = (MusicTab::Radio, Some(Err(Problem::NoConnection))),
                "radio-sin-internet" => (e.tab, x.offline) = (MusicTab::Radio, true),
                "archivos" => {
                    (e.tab, e.songs, e.matching) = (MusicTab::Files, Some(songs()), songs());
                    e.player = PlayerState { source: Some(Source::File(songs()[1].clone())), title: songs()[1].name.clone(), status: Status::Playing, index: 1, total: 6, shuffle: true, error: None };
                }
                "archivos-nada" => (e.tab, x.tools.music_folder) = (MusicTab::Files, None),
                "archivos-leyendo" => (e.tab, e.scanning) = (MusicTab::Files, true),
                "gustan" => (e.tab, e.likes) = (MusicTab::Likes, vec![now_liked, liked("Kilómetro cero", "Nube Norte"), liked("Canción para dormir un gato que no se quiere dormir nunca", "Trío Lucero")]),
                "gustan-nada" => e.tab = MusicTab::Likes,
                _ => return None,
            }
        }
        View::Weather if variant.starts_with("mas") => {
            let secs = now.secs() as i64;
            s.config.tools.sky = variant != "mas-aviso";
            s.extra.asking = (variant == "mas-aviso").then_some(Module::Sky);
            if !matches!(variant, "mas-cargando" | "mas-aviso") {
                let mut k = (*sky(secs)).clone();
                if variant == "mas-noche" {
                    k.suns = vec![Sun { rise: secs - 14 * 3600, set: secs - 4 * 3600 }, Sun { rise: secs + 9 * 3600, set: secs + 19 * 3600 }];
                    (k.uv, k.air) = (Some(0.0), None);
                    s.sky.forecast = Some(Arc::new(demo::forecast(secs, false)));
                }
                s.extra.sky = Some(Arc::new(k));
            }
            if variant != "mas" {
                end(ui, id("clima", 0));
            }
        }
        View::Translate => {
            s.config.tools.translate = variant != "aviso";
            let source = "The package will arrive on Thursday morning. Please leave the side door open.";
            let q = &mut s.extra.translation;
            match variant {
                "" | "aviso" => {}
                "escribe" => {
                    ui.field(FieldId::Translate).insert("Where is the train station?");
                    (ui.focus, ui.typed_at) = (Some(FieldId::Translate), now.t);
                }
                "largo" => q.source = long.repeat(5),
                "espera" => *q = Translating { source: source.into(), waiting: Some(1), result: None },
                "listo" => {
                    let text = "El paquete llegará el jueves por la mañana. Por favor, deja abierta la puerta lateral.".into();
                    *q = Translating { source: source.into(), waiting: None, result: Some(Ok(Translation { text, from: "en".into(), to: "es".into() })) };
                }
                "error" => *q = Translating { source: source.into(), waiting: None, result: Some(Err(TranslateError::DailyLimit)) },
                "sin-internet" => s.config.offline = true,
                _ => return None,
            }
        }
        View::Chats => {
            s.config.tools.chats = variant != "aviso";
            s.extra.sessions = vec!["claude", "gemini"];
            match variant {
                "" | "aviso" => {}
                "abierto" => s.extra.chat = Some("claude"),
                "borra" => ui.asking = Some((id("chat-borrar", 1), now.t)),
                "sin-internet" => s.config.offline = true,
                _ => return None,
            }
        }
        View::Home if matches!(variant, "graba" | "voz" | "voz-dicho") => {
            s.config.tools.voice = true;
            s.config.home_buttons.push(Quick::Voice);
            match variant {
                "graba" => s.extra.recording = on(false),
                "voz" => s.extra.voice.ear = Ear::Listening,
                _ => s.extra.voice.said = Some(("Más volumen".into(), now.t + 2.0)),
            }
        }
        View::Settings if variant.starts_with("modulos-") => {
            ui.section = Section::Modules;
            match variant {
                "modulos-medio" => {
                    ui.scrolls.insert(id("ajustes", Section::Modules as u64), Spring { target: 330.0, ..Spring::new(0.0, 0.2, 1.0) });
                }
                "modulos-aviso" => s.extra.asking = Some(Module::Translate),
                "modulos-encendidos" => Module::ALL.into_iter().for_each(|m| *m.field(&mut s.base.config.tools) = true),
                _ => return None,
            }
        }
        _ => return Some(false),
    }
    Some(true)
}
