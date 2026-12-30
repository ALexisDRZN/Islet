//! Órdenes por consola: `agent`, `--shot`, `--help`.
use crate::{activity::{self, Live, Notice}, buddy, demo, demo_b, hud, place::{self, Area}, shell::{Shell, CANVAS}, state::{Meter, Offer, State}, style::seasons, theme, ui::{id, FieldId, Knob, SortList, Sorting, Ui, Zone}, views::{settings::Section, weather, View}};
use islet_convert::{JobId, Target};
use islet_core::{Agent, AgentStatus, Shortcut, Theme, Wear};
use islet_live::notifications::Access;
use islet_weather::WeatherError;
use islet_gfx::{Canvas, Color, Gfx, Rect};
use std::path::Path;

pub const HELP: &str = "Islet, una isla flotante para Windows.

  islet                                      abre la isla (si ya corre, la muestra)
  islet agent <id> <working|needs|done> [--title T] [--detail D] [--project P]
                                             avisa del estado de un agente
  islet --shot <vista> <salida.png> [--theme ink|aurora|ember|moss|paper|spring|summer|autumn|winter|night|sea]
                                             [--scale 2] [--clear]
                                             dibuja una vista con datos de ejemplo
  islet --shot todas <carpeta>               dibuja todas
  islet --exit-after <segundos>              cierra sola (pruebas)";

pub fn agent(args: &[String]) -> Result<(), String> {
    let usage = "uso: islet agent <id> <working|needs|done> [--title T] [--detail D] [--project P]";
    let [id, status, rest @ ..] = args else { return Err(usage.into()) };
    let status = match status.as_str() {
        "working" => AgentStatus::Working,
        "needs" => AgentStatus::Needs,
        "done" => AgentStatus::Done,
        s => return Err(format!("estado desconocido: {s}\n{usage}")),
    };
    let mut a = Agent { id: id.clone(), title: String::new(), detail: String::new(), project: String::new(), status, updated: 0 };
    let mut it = rest.iter();
    while let Some(k) = it.next() {
        let v = it.next().ok_or_else(|| format!("falta el valor de {k}"))?.clone();
        match k.as_str() {
            "--title" => a.title = v,
            "--detail" => a.detail = v,
            "--project" => a.project = v,
            _ => return Err(format!("opción desconocida: {k}\n{usage}")),
        }
    }
    if let Some(old) = islet_system::read_agent(id) {
        inherit(&mut a, old);
    }
    if a.title.is_empty() {
        a.title = if a.project.is_empty() { a.id.clone() } else { a.project.clone() };
    }
    islet_system::write_agent(&a).map_err(|e| e.to_string())
}

/// `done` a secas conserva el título y el proyecto. El detalle no: ya no describe el estado nuevo.
fn inherit(a: &mut Agent, old: Agent) {
    if a.title.is_empty() {
        a.title = old.title;
    }
    if a.project.is_empty() {
        a.project = old.project;
    }
}

/// Una escena de prueba: estado, vista o actividad y retoques de interfaz.
struct Scene {
    state: State,
    now: crate::clock::Now,
    view: Option<View>,
    live: (Live, Option<Live>),
    ui: Ui,
}

const COMPACT: &[&str] = &[
    "compact-reloj", "compact-musica", "compact-cuenta", "compact-agente", "compact-aviso-agente", "compact-aviso-listo", "compact-vence", "compact-recordatorio", "compact-carga",
    "compact-sin-cargador", "compact-bateria-baja", "compact-copiado", "compact-volumen", "compact-mudo", "compact-micro", "compact-musica+cuenta", "compact-cuenta+musica", "compact-vence+agente",
    "compact-musica+micro", "compact-largo", "compact-musica-sin-portada", "compact-muesca", "compact-muesca+cuenta", "compact-12h", "compact-sin-guardar",
    "compact-reloj-sin-clima", "compact-convirtiendo", "compact-convirtiendo+musica", "compact-convertido", "compact-convertido-varios", "compact-convertido-errores", "compact-convertido-mal",
    "compact-notificacion", "compact-notificacion-contenido", "compact-fps", "compact-sin-navegador",
    "compact-tira", "compact-tira-puntero", "compact-ancha", "compact-ancha-musica", "compact-tenue", "compact-sin-sombra", "compact-segundos", "compact-fecha", "compact-bateria", "compact-abajo", "compact-abajo+cuenta",
    "compact-widgets", "compact-dormido", "compact-pensando", "compact-sin-personaje", "compact-musica-sin-personaje", "compact-convertido-sin-personaje",
];
const EXTRA: &[&str] = &[
    "inicio-vacio", "inicio-largo", "inicio-escribiendo", "inicio-sin-musica", "inicio-12h", "musica-vacio", "musica-largo", "musica-pausa", "musica-vivo", "portapapeles-vacio", "portapapeles-apagado",
    "portapapeles-largo", "portapapeles-puntero", "portapapeles-busca", "estante-vacio", "estante-puntero", "tiempo-vacio", "tiempo-largo", "tiempo-escribiendo", "tiempo-duda",
    "tiempo-vencido", "inicio-vencido", "inicio-pista", "estante-vaciar", "portapapeles-teclado", "estante-largo", "sonido-mudo", "sonido-largo", "sonido-vacio", "sistema-vacio", "agentes-vacio", "agentes-largo", "ajustes-teclado",
    "convertir-vacio", "convertir-elegir", "convertir-elegir-varios", "convertir-elegir-pocos", "convertir-elegir-largo", "convertir-preparando", "convertir-imposible", "convertir-avance", "convertir-listo", "convertir-error", "convertir-largo",
    "soltar-preparando", "soltar-formato", "soltar-estante", "soltar-imposible", "soltar-largo",
    "clima-noche", "clima-sin-ciudad", "clima-buscando", "clima-ciudades", "clima-no-existe", "clima-sin-red", "clima-sin-internet", "clima-apagado", "clima-viejo", "clima-cargando", "clima-f", "clima-largo", "clima-cambiar",
    "notificaciones-apagado", "notificaciones-permiso", "notificaciones-negado", "notificaciones-nada", "notificaciones-molestar", "notificaciones-largo", "notificaciones-puntero",
    "mas-sin-internet", "mas-lleno", "mas-escribiendo", "inicio-sin-internet", "inicio-sin-ciudad", "sistema-fps", "sistema-midiendo", "sistema-fps-pide", "sistema-fps-negado", "sistema-fps-error", "sonido-extra",
    "ajustes-apariencia", "ajustes-deslizando", "ajustes-isla", "ajustes-isla-fin", "ajustes-movida", "ajustes-muesca", "ajustes-atajos", "ajustes-atajos-graba", "ajustes-atajos-fin", "ajustes-privacidad", "ajustes-privacidad-fin", "ajustes-modulos",
    "inicio-abajo", "inicio-ordena", "inicio-favoritos", "inicio-sin-botones", "musica-abajo", "ajustes-abajo", "inicio-lado",
    "ajustes-temas", "ajustes-temas-error", "ajustes-tema", "ajustes-tema-fin", "ajustes-personaje", "inicio-sin-personaje", "inicio-tema", "widgets-puestos", "widgets-pausa", "widgets-error", "widgets-quitar",
];
pub fn names() -> impl Iterator<Item = &'static str> {
    View::all().map(|v| v.page().slug).chain([EXTRA, COMPACT, crate::hub::scenes::NAMES, demo_b::VIEWS, demo_b::COMPACT].into_iter().flatten().copied())
}

fn scene(name: &str) -> Option<Scene> {
    let (base, variant) = name.strip_prefix("compact-").map_or_else(|| name.split_once('-').unwrap_or((name, "")), |v| ("compact", v));
    let (mut s, now) = match variant {
        "vacio" => demo::empty(),
        "apagado" if base == "portapapeles" => demo::empty(),
        "largo" => demo::long(),
        _ => demo::state(),
    };
    let mut ui = Ui::still();
    if variant == "vacio" {
        s.audio.volume = 0.5;
    }
    let mut live = (Live::Clock, None);
    let mut view = None;
    let timer = Live::Timer(1);
    let need = Live::Agent("a".into());
    if let Some(l) = crate::hub::scenes::compact(name, &mut s, &now) {
        live = l;
    } else if base == "compact" {
        let notice = |n| Live::Notice(n);
        live = match variant {
            "reloj" => (Live::Clock, None),
            "12h" => {
                s.config.clock_24h = false;
                (Live::Clock, None)
            }
            "musica" => (Live::Music, None),
            "cuenta" => (timer, None),
            "agente" => (need, None),
            "aviso-agente" => (notice(Notice::Agent("a".into())), None),
            "aviso-listo" => (notice(Notice::Agent("c".into())), None),
            "vence" | "recordatorio" | "vence+agente" => {
                let r = s.reminders.iter_mut().find(|r| r.id == if variant == "recordatorio" { 2 } else { 1 })?;
                r.fired = true;
                let id = r.id;
                (Live::Due(id), (variant == "vence+agente").then_some(need))
            }
            "carga" | "sin-cargador" => {
                if let Some(b) = &mut s.battery {
                    b.charging = variant == "carga";
                }
                (notice(Notice::Charging(variant == "carga")), None)
            }
            "bateria-baja" => {
                if let Some(b) = &mut s.battery {
                    b.percent = 9;
                }
                (notice(Notice::LowBattery), None)
            }
            "reloj-sin-clima" => {
                s.config.weather_in_clock = false;
                (Live::Clock, None)
            }
            "convirtiendo" | "convirtiendo+musica" | "convertido" | "convertido-varios" | "convertido-errores" | "convertido-mal" => {
                s.convert.jobs = demo::jobs();
                match variant {
                    "convertido" => (notice(Notice::Converted(JobId(3))), None),
                    "convertido-errores" => (notice(Notice::Converted(JobId(2))), None),
                    "convertido-mal" => (notice(Notice::Converted(JobId(1))), None),
                    "convertido-varios" => {
                        let o = s.convert.jobs[1].outcome.as_mut()?;
                        o.outputs = (1..13).map(|i| format!("C:/Ejemplo/Página {i}.png").into()).collect();
                        (notice(Notice::Converted(JobId(3))), None)
                    }
                    v => (Live::Convert(JobId(4)), (v != "convirtiendo").then_some(Live::Music)),
                }
            }
            "notificacion" | "notificacion-contenido" => {
                s.config.notifications_content = variant != "notificacion";
                (notice(Notice::Toast(s.notes.list[0].clone())), None)
            }
            "fps" => {
                s.fps = demo::playing();
                (Live::Fps, None)
            }
            "sin-navegador" => (notice(Notice::NoBrowser), None),
            "widgets" => (notice(Notice::Widgets("No se pudo guardar la disposición de los widgets".into())), None),
            "dormido" => {
                (s.media, s.config.weather_in_clock) = (None, false);
                s.agents.clear();
                (Live::Clock, None)
            }
            "pensando" => {
                s.media = None;
                (Live::Clock, None)
            }
            "sin-personaje" | "musica-sin-personaje" => {
                s.config.style.buddy = false;
                (if variant == "sin-personaje" { Live::Clock } else { Live::Music }, None)
            }
            "convertido-sin-personaje" => {
                (s.config.style.buddy, s.convert.jobs) = (false, demo::jobs());
                (notice(Notice::Converted(JobId(3))), None)
            }
            "tira" | "tira-puntero" => {
                s.config.tucked = true;
                ui.hover = (variant == "tira-puntero").then_some(id("tira", 0));
                (Live::Clock, None)
            }
            "ancha" | "ancha-musica" => {
                s.config.extra_width = 150.0;
                (if variant == "ancha" { Live::Clock } else { Live::Music }, None)
            }
            "tenue" | "sin-sombra" | "segundos" | "fecha" | "bateria" => {
                let c = &mut s.config;
                match variant {
                    "tenue" => c.rest_opacity = 40,
                    "sin-sombra" => c.shadow = false,
                    "segundos" => (c.clock_seconds, c.rest_date) = (true, true),
                    "fecha" => (c.rest_time, c.weather_in_clock, c.rest_date) = (false, false, true),
                    _ => (c.rest_time, c.weather_in_clock, c.rest_battery) = (false, false, true),
                }
                (Live::Clock, None)
            }
            "abajo" | "abajo+cuenta" => {
                s.config.set_spot("", Some((0.8, 1.0)));
                (Live::Music, (variant != "abajo").then_some(timer))
            }
            "copiado" => (notice(Notice::Copied("3 archivos".into())), None),
            "volumen" => (notice(Notice::Volume), None),
            "sin-guardar" => (notice(Notice::Unsaved), None),
            "mudo" => {
                s.audio.muted = true;
                (notice(Notice::Volume), None)
            }
            "micro" => (Live::Mic, None),
            "musica+cuenta" => (Live::Music, Some(timer)),
            "cuenta+musica" => (timer, Some(Live::Music)),
            "musica+micro" => (Live::Music, Some(Live::Mic)),
            "largo" => (Live::Music, Some(need)),
            "musica-sin-portada" => {
                let m = s.media.as_mut()?;
                (m.art, m.accent) = (None, None);
                (Live::Music, None)
            }
            "muesca" | "muesca+cuenta" => {
                s.config.top_margin = 0.0;
                (Live::Music, (variant == "muesca+cuenta").then_some(timer))
            }
            v => demo_b::compact(v, &mut s, &now)?,
        };
    } else {
        match variant {
            "abajo" => s.config.set_spot("", Some((0.8, 1.0))),
            "lado" => s.config.set_spot("", Some((0.0, 0.3))),
            _ => {}
        }
        let v = View::all().find(|v| v.page().slug == base)?;
        view = Some(v);
        if crate::hub::scenes::open(name, &mut s, &mut ui, &now) || demo_b::view(v, variant, &mut s, &mut ui, &now)? || special(v, variant, &mut s, &mut ui, &now)? {
            pose(&s, &live.0, variant, &mut ui, &now);
            return Some(Scene { state: s, now, view, live, ui });
        }
        match variant {
            "" | "vacio" | "largo" | "abajo" | "lado" => {}
            "escribiendo" => {
                let (f, t) = if base == "inicio" { (FieldId::Todo, "Llevar el coche a verificar") } else { (FieldId::Timer, "mañana 9:00 junta con diseño") };
                ui.field(f).insert(t);
                ui.focus = Some(f);
                ui.typed_at = now.t;
            }
            "duda" => ui.field(FieldId::Timer).insert("comprar pan"),
            "sin-musica" => s.media = None,
            "12h" => s.config.clock_24h = false,
            "pausa" => s.media.as_mut()?.playing = false,
            "vivo" => s.media.as_mut()?.duration = std::time::Duration::ZERO,
            "apagado" => s.config.clipboard_history = false,
            "puntero" => ui.hover = Some(id(if base == "estante" { "archivo" } else { "clip" }, if base == "estante" { 2 } else { 8 })),
            "busca" => ui.field(FieldId::Search).insert("casa"),
            "vencido" => s.reminders[0].fired = true,
            "mudo" => {
                s.audio.muted = true;
                s.audio.mic_muted = true;
            }
            "teclado" => ui.key_focus = Some(if base == "portapapeles" { id("clip", 6) ^ 2 } else { id("apartado", 1) }),
            "pista" => (ui.hover, ui.tip_on) = (Some(id("ir", View::Shelf as u64)), true),
            "vaciar" => ui.asking = Some((id("e-vaciar", 0), now.t)),
            _ => return None,
        }
        if variant == "vacio" && base == "sonido" {
            s.audio = Default::default();
        }
    }
    pose(&s, &live.0, variant, &mut ui, &now);
    Some(Scene { state: s, now, view, live, ui })
}
/// El ánimo que tendría el personaje en esa escena.
fn pose(s: &State, live: &Live, variant: &str, ui: &mut Ui, now: &crate::clock::Now) {
    let notice = if let Live::Notice(n) = live { buddy::reaction(n, s) } else { None };
    let mood = notice.map_or_else(|| buddy::mood(s, ui.focus.is_some(), if variant == "dormido" { buddy::SLEEPY } else { 0.0 }), |r| r.0);
    ui.buddy.pose(mood, s.config.style.pal, now.local.hour as f32);
}
/// La isla con su tema propio, si lleva uno. Sin ventana no hay vidrio: se ve su color.
fn dress(shell: &mut Shell, s: &State) -> theme::Palette {
    shell.look = s.looks.worn(&s.config.style).map(|o| islet_look::Look::new(&o.theme, Default::default(), || {}));
    shell.look.as_ref().map_or_else(|| theme::palette(s.config.theme), |l| l.palette().into())
}

/// Estados propios de las vistas de la fase 2. Some(true): escena lista.
fn special(v: View, variant: &str, s: &mut State, ui: &mut Ui, now: &crate::clock::Now) -> Option<bool> {
    let photo = || Offer { files: vec![r"C:\Ejemplo\Vacaciones en la playa.png".into()], targets: Some(vec![Target::Pdf, Target::Jpg, Target::Webp, Target::Ico, Target::Bmp, Target::Tiff, Target::Gif]) };
    let long = || vec![std::path::PathBuf::from(r"C:\Ejemplo\Escaneo de la escritura de la casa y de todos sus anexos notariales, versión final definitiva (3).tiff")];
    let end = |ui: &mut Ui, s: Section| {
        ui.section = s;
        ui.scrolls.insert(id("ajustes", s as u64), islet_core::Spring { target: 9999.0, ..islet_core::Spring::new(0.0, 0.2, 1.0) });
    };
    match (v, variant) {
        (View::Convert, "") => s.convert.jobs = demo::jobs(),
        (View::Convert, "vacio") => {}
        (View::Convert, "largo") => {}
        (View::Convert, "elegir") => s.convert.choice = Some(photo()),
        (View::Convert, "elegir-varios") => {
            let files = (1..6).map(|i| format!(r"C:\Ejemplo\Foto {i}.jpg").into()).collect();
            s.convert.choice = Some(Offer { files, targets: Some(vec![Target::MergePdf, Target::Pdf, Target::Png, Target::Webp, Target::Bmp, Target::Tiff, Target::Gif, Target::Ico]) });
        }
        (View::Convert, "elegir-pocos") => s.convert.choice = Some(Offer { files: vec![r"C:\Ejemplo\Presupuesto 2027.xlsx".into()], targets: Some(vec![Target::Pdf]) }),
        (View::Convert, "elegir-largo") => s.convert.choice = Some(Offer { files: long(), targets: Some(vec![Target::SplitPdf, Target::Jpg, Target::Png, Target::Docx, Target::Txt]) }),
        (View::Convert, "preparando") => s.convert.choice = Some(Offer { targets: None, ..photo() }),
        (View::Convert, "imposible") => s.convert.choice = Some(Offer { files: vec!["C:/a.zip".into(), "C:/b.png".into()], targets: Some(Vec::new()) }),
        (View::Convert, "avance") => s.convert.jobs = demo::jobs().into_iter().take(1).collect(),
        (View::Convert, "listo") => s.convert.jobs = demo::jobs().into_iter().skip(1).take(1).collect(),
        (View::Convert, "error") => s.convert.jobs = demo::jobs().into_iter().skip(3).collect(),
        (View::Drop, _) => {
            ui.dropping = true;
            s.convert.drag = Some(match variant {
                "preparando" => Offer { targets: None, ..photo() },
                "imposible" => Offer { files: vec!["C:/Ejemplo/respaldo.zip".into()], targets: Some(Vec::new()) },
                "largo" => Offer { files: long(), targets: Some(vec![Target::MergePdf, Target::SplitPdf, Target::Docx, Target::Txt]) },
                _ => photo(),
            });
            ui.zone = match variant {
                "formato" => Some(Zone::To(Target::Jpg)),
                "estante" => Some(Zone::Shelf),
                "" => Some(Zone::Convert),
                _ => None,
            };
        }
        (View::Weather, "noche") => s.sky.forecast = Some(std::sync::Arc::new(demo::forecast(now.secs() as i64, false))),
        (View::Weather, "sin-ciudad" | "buscando" | "ciudades" | "no-existe" | "sin-red") => {
            s.config.place = None;
            s.sky = Default::default();
            if variant != "sin-ciudad" {
                ui.field(FieldId::City).insert(if variant == "no-existe" { "Guadalajarra" } else { "Guadalajara" });
            }
            match variant {
                "buscando" => s.sky.waiting = Some(1),
                "ciudades" => s.sky.found = Some(Ok(demo::cities())),
                "no-existe" => s.sky.found = Some(Ok(Vec::new())),
                "sin-red" => s.sky.found = Some(Err(WeatherError::NoConnection)),
                _ => {}
            }
        }
        (View::Weather, "cambiar") => (s.sky.editing, s.sky.found) = (true, Some(Ok(demo::cities()))),
        (View::Weather, "sin-internet") => s.config.offline = true,
        (View::Weather, "apagado") => (s.config.offline, s.sky.forecast) = (true, None),
        (View::Weather, "viejo") => {
            let mut f = demo::forecast(now.secs() as i64, true);
            f.observed_at -= 3 * 3600;
            (s.sky.forecast, s.sky.error) = (Some(std::sync::Arc::new(f)), Some(WeatherError::NoConnection));
        }
        (View::Weather, "cargando") => s.sky.forecast = None,
        (View::Weather, "f") => (s.config.units, s.config.clock_24h) = (islet_core::Units::Fahrenheit, false),
        (View::Notifications, "apagado") => s.config.notifications = false,
        (View::Notifications, "permiso") => s.notes.access = Some(Access::NotAsked),
        (View::Notifications, "negado") => s.notes.access = Some(Access::Denied),
        (View::Notifications, "nada") => s.notes.list.clear(),
        (View::Notifications, "molestar") => s.notes.quiet = true,
        (View::Notifications, "puntero") => ui.hover = Some(id("aviso-windows", 2)),
        (View::More, "sin-internet") => s.config.offline = true,
        (View::More, "lleno") => ui.full = Some(now.t),
        (View::More, "escribiendo") => {
            ui.field(FieldId::Web).insert("receta de pan de muerto");
            (ui.focus, ui.typed_at) = (Some(FieldId::Web), now.t);
        }
        (View::Home, "sin-internet") => s.config.offline = true,
        (View::Home, "sin-ciudad") => (s.config.place, s.sky.forecast) = (None, None),
        (View::Stats, "") => s.gpu = Some(demo::gpu()),
        (View::Stats, "fps") => (s.fps, s.gpu) = (demo::playing(), Some(demo::gpu())),
        (View::Stats, "midiendo") => {
            s.stats_history.iter_mut().for_each(|x| (x.gpu, x.gpu_waits) = (None, true));
            (s.stats.gpu, s.stats.gpu_waits) = (None, true);
        }
        (View::Stats, "fps-pide") => s.fps.meter = Meter::Asking,
        (View::Stats, "fps-negado") => s.fps.meter = Meter::Declined,
        (View::Stats, "fps-error") => s.fps.meter = Meter::Failed(5),
        (View::Settings, "apariencia") => ui.section = Section::Look,
        (View::Settings, "deslizando") => (ui.section, ui.knob) = (Section::Look, Some((Knob::Size, 0.8))),
        (View::Settings, "isla") => ui.section = Section::Island,
        (View::Settings, "isla-fin") => {
            s.config.favorites = favorites();
            end(ui, Section::Island);
        }
        (View::Settings, "movida") => {
            ui.section = Section::Island;
            s.config.set_spot("", Some((0.3, 0.2)));
            s.config.extra_width = 64.0;
        }
        (View::Settings, "muesca") => (ui.section, s.config.top_margin) = (Section::Island, 0.0),
        (View::Settings, "atajos") => {
            ui.section = Section::Keys;
            s.busy_keys = vec![Shortcut::Open];
        }
        (View::Settings, "atajos-graba") => (ui.section, ui.learning) = (Section::Keys, Some(Shortcut::Open)),
        (View::Settings, "atajos-fin") => {
            end(ui, Section::Keys);
            ui.refused = Some((Shortcut::Tuck, "Ya es de «Abrir la isla»".into()));
        }
        (View::Settings, "privacidad") => ui.section = Section::Privacy,
        (View::Settings, "privacidad-fin") => {
            s.config.hide_apps = vec!["juego.exe".into(), r"D:\Juegos\Carreras".into()];
            s.config.hide_in_capture = true;
            end(ui, Section::Privacy);
        }
        (View::Settings, "temas" | "temas-error" | "tema" | "tema-fin") => {
            demo::themes(s);
            ui.section = Section::Look;
            match variant {
                "temas" => {
                    s.looks.add(islet_look::Theme::seasons()[2].clone());
                    ui.scrolls.insert(id("ajustes", Section::Look as u64), islet_core::Spring { target: 190.0, ..islet_core::Spring::new(0.0, 0.2, 1.0) });
                }
                "temas-error" => {
                    s.looks.refused = Some("Eso no es un tema de Islet");
                    ui.scrolls.insert(id("ajustes", Section::Look as u64), islet_core::Spring { target: 250.0, ..islet_core::Spring::new(0.0, 0.2, 1.0) });
                }
                _ => {
                    s.looks.edit(2);
                    if variant == "tema-fin" {
                        s.looks.material(islet_look::Material::Liquid);
                        s.looks.blocked = Some(islet_look::Blocked::Transparency);
                        end(ui, Section::Look);
                    }
                    ui.field(FieldId::ThemeName).insert("Bugambilia");
                    ui.field(FieldId::ThemeColor).insert("2B0F24");
                }
            }
        }
        (View::Settings, "personaje") => {
            s.config.style.pal = islet_core::Pal::Cone;
            end(ui, Section::Look);
        }
        (View::Home, "sin-personaje") => s.config.style.buddy = false,
        (View::Home, "tema") => demo::themes(s),
        (View::Widgets, "puestos" | "pausa" | "error" | "quitar") => {
            use islet_widgets::Kind;
            s.desk.placed = vec![Kind::Clock, Kind::Weather, Kind::Music, Kind::Month];
            match variant {
                "pausa" => s.config.style.widgets = false,
                "error" => s.desk.failed = Some("No se pudo guardar la disposición de los widgets".into()),
                "quitar" => ui.asking = Some((id("w-quitar", 0), now.t)),
                _ => {}
            }
        }
        (View::Settings, "modulos") => ui.section = Section::Modules,
        (View::Home, "favoritos") => {
            s.config.favorites = favorites();
            ui.hover = Some(id("favorito", id(r"C:\Ejemplo\Editor de código.exe", 0)));
        }
        (View::Home, "sin-botones") => s.config.home_buttons.clear(),
        (View::Home, "ordena") => ui.sorting = Some(Sorting { list: SortList::Bar, id: id("ir", View::Shelf as u64), x: 330.0, grip: 17.0 }),
        // Una sección sin icono fijo, con la hora fuera por falta de sitio.
        (View::Sound, "extra") => s.config.clock_24h = false,
        _ => return Some(false),
    }
    Some(true)
}

fn favorites() -> Vec<std::path::PathBuf> {
    ["Dibujo", "Editor de código", "Música"].map(|n| format!(r"C:\Ejemplo\{n}.exe").into()).into()
}
/// La isla acomodada como lo haría la ventana en una pantalla corriente.
fn arrange(k: &Scene) -> Shell {
    let c = &k.state.config;
    let a = Area::default();
    let mut shell = Shell::at(k.view.unwrap_or_default());
    shell.reframe(place::frame(&a, c.top_margin, place::anchor(&a, c.top_margin, c.spot(&k.state.screen)), c.tucked).1, false);
    shell.set_open(k.view.is_some());
    if k.view.is_none() && matches!(k.live.0, Live::Clock) {
        shell.fade.snap(c.rest_opacity as f32 / 100.0);
    }
    shell
}

/// Escritorio inventado, para juzgar sombra y borde.
fn backdrop(c: &Canvas) {
    let b = c.bounds();
    c.fill_gradient(b, 0.0, Color::hex(0x8FA6C8), Color::hex(0xD9C3AE), 38.0);
}

pub struct Shot<'a> {
    pub theme: Theme,
    pub wear: Wear,
    pub scale: f32,
    pub clear: bool,
    pub gfx: &'a Gfx,
}
impl Shot<'_> {
    pub fn save(&self, name: &str, out: &Path) -> Result<(), String> {
        let fail = |e: windows::core::Error| format!("no se pudo dibujar {name}: {}", e.message());
        if name == "tira" || name == "tira-cierre" {
            return self.strip(name == "tira", out).map_err(fail);
        }
        if name == "cielos" || name == "contador" {
            return self.sheet(name, out).map_err(fail);
        }
        let Some(mut k) = scene(name) else {
            return Err(format!("vista desconocida: {name}\nDisponibles: {}, tira, tira-cierre", names().collect::<Vec<_>>().join(", ")));
        };
        k.state.config.theme = self.theme;
        if self.wear != Wear::Classic {
            k.state.config.style.wear = self.wear.clone();
        }
        let mut shell = arrange(&k);
        let p = dress(&mut shell, &k.state);
        let (main, second) = (activity::pill(&k.live.0, &k.state, &k.now, &p), k.live.1.as_ref().map(|l| activity::pill(l, &k.state, &k.now, &p)));
        let f = *shell.frame();
        let (size, (dx, dy)) = if k.view.is_none() {
            ((460, 96), (230.0 - f.x, if f.up { 60.0 - f.pill } else { 0.0 }))
        } else {
            ((CANVAS.0 as u32, 476), (0.0, if f.up { 476.0 - CANVAS.1 } else { 0.0 }))
        };
        // Dos pasadas: la primera registra las zonas y listas, y aún no sabe hasta dónde se desplazan; la segunda es la imagen.
        let scrolls = k.ui.scrolls.clone();
        for pass in 0..2 {
            k.ui.scrolls.extend(scrolls.clone());
            let mut draw = |c: &Canvas| {
                if !self.clear {
                    backdrop(c);
                }
                c.transform(1.0, (0.0, 0.0), dx, dy, |c| shell.draw(c, &k.state, &p, &mut k.ui, &k.now, main.clone(), second.clone()));
            };
            if pass == 0 {
                self.gfx.render_to_pixels(size.0, size.1, self.scale, &mut draw).map_err(fail)?;
            } else {
                self.gfx.render_to_png(size.0, size.1, self.scale, out, &mut draw).map_err(fail)?;
            }
        }
        Ok(())
    }

    /// Hojas sin isla: los dibujos del cielo y el contador de FPS sobre un fondo cualquiera.
    fn sheet(&self, name: &str, out: &Path) -> windows::core::Result<()> {
        let p = theme::palette(self.theme);
        if name == "cielos" {
            return self.gfx.render_to_png(1070, 280, self.scale, out, |c| weather::sheet(c, &p));
        }
        let (mut s, _) = demo::state();
        s.fps = demo::playing();
        let (w, h) = hud::SIZE;
        self.gfx.render_to_png(w as u32 * 2, h as u32 * 3, self.scale, out, |c| {
            backdrop(c);
            for (i, side) in [-1.0, 0.0, 1.0, 0.0, 0.0, 0.0].into_iter().enumerate() {
                match i {
                    1 => s.gpu = Some(demo::gpu()),
                    3.. => demo_b::taping(&mut s, i - 3),
                    _ => {}
                }
                c.transform(1.0, (0.0, 0.0), (i % 2) as f32 * w, (i / 2) as f32 * h, |c| hud::draw(c, &s, &p, side));
            }
        })
    }

    /// Ocho momentos de abrir (o cerrar) con los mismos resortes que la ventana.
    fn strip(&self, opening: bool, out: &Path) -> windows::core::Result<()> {
        const TIMES: [f32; 8] = [0.0, 0.03, 0.06, 0.10, 0.14, 0.20, 0.28, 0.60];
        let (mut s, now) = demo::state();
        s.config.theme = self.theme;
        let p = theme::palette(self.theme);
        let mut shell = Shell::at(View::Media);
        let mut ui = Ui::default();
        shell.set_open(!opening);
        let pill = || activity::pill(&Live::Music, &s, &now, &p);
        let second = || Some(activity::pill(&Live::Timer(1), &s, &now, &p));
        self.gfx.render_to_pixels(8, 8, 1.0, |c| shell.draw(c, &s, &p, &mut ui, &now, pill(), second()))?;
        shell.settle();
        shell.set_open(opening);
        self.gfx.render_to_pixels(8, 8, 1.0, |c| shell.draw(c, &s, &p, &mut ui, &now, pill(), second()))?;
        let (w, h) = (CANVAS.0, 300.0);
        self.gfx.render_to_png((w * 2.0) as u32, (h * 4.0) as u32, self.scale, out, |c| {
            backdrop(c);
            let mut t = 0.0;
            for (i, at) in TIMES.into_iter().enumerate() {
                while t + 0.0005 < at {
                    let dt = 1.0 / 144.0f32;
                    shell.step(dt);
                    ui.step(dt);
                    t += dt;
                }
                let (x, y) = ((i % 2) as f32 * w, (i / 2) as f32 * h);
                c.transform(1.0, (0.0, 0.0), x, y, |c| shell.draw(c, &s, &p, &mut ui, &now, pill(), second()));
                c.text(&format!("{} ms", (at * 1000.0) as u32), Rect::new(x + 12.0, y + h - 30.0, 100.0, 20.0), &islet_gfx::Text::new(13.0, Color::BLACK));
            }
        })
    }
}

pub fn shot(args: &[String]) -> Result<(), String> {
    let mut pos = Vec::new();
    let (mut theme, mut wear, mut scale, mut clear) = (Theme::Ink, Wear::Classic, 2.0f32, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--theme" => {
                let v = it.next().ok_or("falta el tema")?;
                let name = v.to_lowercase();
                if seasons().iter().any(|s| s.0 == name) {
                    wear = Wear::Season(name);
                } else {
                    theme = serde_json::from_value(name.into()).map_err(|_| format!("tema desconocido: {v}"))?;
                }
            }
            "--scale" => scale = it.next().and_then(|v| v.parse().ok()).filter(|v| (0.5..=4.0).contains(v)).ok_or("escala no válida (0.5 a 4)")?,
            "--clear" => clear = true,
            _ => pos.push(a),
        }
    }
    let [name, out] = pos[..] else { return Err("uso: islet --shot <vista> <salida.png>".into()) };
    let gfx = Gfx::new().map_err(|e| format!("no se pudo iniciar el dibujo: {}", e.message()))?;
    let shot = Shot { theme, wear, scale, clear, gfx: &gfx };
    let out = std::path::absolute(out).map_err(|e| e.to_string())?;
    if name == "todas" {
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        for n in names().chain(["tira", "tira-cierre", "cielos", "contador"]) {
            shot.save(n, &out.join(format!("{n}.png")))?;
        }
        return Ok(());
    }
    shot.save(name, &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Kind;

    /// Cada vista, en todos los temas y con datos vacíos, normales y excesivos: se dibuja, cabe y sus zonas quedan dentro.
    #[test]
    fn todo_se_dibuja_y_cabe() {
        // Son unas mil imágenes: se reparten entre hilos, cada uno con su dibujante.
        const THREADS: usize = 8;
        let all: Vec<_> = names().flat_map(|n| [Theme::Ink, Theme::Aurora, Theme::Paper].map(|t| (n, t))).collect();
        std::thread::scope(|s| {
            for part in 0..THREADS {
                let all = &all;
                s.spawn(move || {
                    let gfx = Gfx::new_warp().unwrap();
                    all.iter().skip(part).step_by(THREADS).for_each(|(name, theme)| fits(&gfx, name, *theme));
                });
            }
        });
    }
    fn fits(gfx: &Gfx, name: &str, theme: Theme) {
        let mut k = scene(name).unwrap_or_else(|| panic!("{name}"));
        k.state.config.theme = theme;
        let mut shell = arrange(&k);
        let p = dress(&mut shell, &k.state);
        let (a, b) = (activity::pill(&k.live.0, &k.state, &k.now, &p), k.live.1.as_ref().map(|l| activity::pill(l, &k.state, &k.now, &p)));
        let scrolls = k.ui.scrolls.clone();
        if !scrolls.is_empty() {
            gfx.render_to_pixels(8, 8, 1.0, |c| shell.draw(c, &k.state, &p, &mut k.ui, &k.now, a.clone(), b.clone())).unwrap();
            k.ui.scrolls.extend(scrolls);
        }
        gfx.render_to_pixels(CANVAS.0 as u32, CANVAS.1 as u32, 1.25, |c| shell.draw(c, &k.state, &p, &mut k.ui, &k.now, a, b)).unwrap();
        let main = shell.silhouettes()[0].rect;
        assert!(main.h <= crate::shell::MAX_H + 1.0 && main.w <= crate::shell::WIDTH + 1.0, "{name}: {main:?}");
        assert!(!k.ui.hits.is_empty(), "{name} sin zonas");
        for h in &k.ui.hits {
            let (x, y) = h.rect.center();
            assert!(shell.contains(x, y), "{name}: zona fuera de la silueta {h:?}");
            // Los controles cortados por una lista no cuentan.
            let cut = k.ui.areas.iter().any(|a| h.rect.y <= a.rect.y + 0.1 || h.rect.bottom() >= a.rect.bottom() - 0.1);
            if matches!(h.kind, Kind::Button(_)) && !cut {
                assert!(h.rect.w >= 27.0 && h.rect.h >= 26.5, "{name}: objetivo chico {h:?}");
            }
        }
    }
    #[test]
    fn un_aviso_nuevo_conserva_el_titulo() {
        let new = |t: &str, p: &str, d: &str| Agent { id: "x".into(), title: t.into(), detail: d.into(), project: p.into(), status: AgentStatus::Done, updated: 0 };
        let mut a = new("", "", "");
        inherit(&mut a, new("Revisión", "Islet", "viejo"));
        assert_eq!((a.title.as_str(), a.project.as_str(), a.detail.as_str()), ("Revisión", "Islet", ""));
        let mut b = new("Otro", "", "");
        inherit(&mut b, new("Revisión", "Islet", ""));
        assert_eq!((b.title.as_str(), b.project.as_str()), ("Otro", "Islet"));
        assert!(islet_system::read_agent("../config").is_none());
    }
    #[test]
    fn errores_de_consola() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(agent(&v("x")).is_err());
        assert!(agent(&v("x otro")).unwrap_err().contains("otro"));
        assert!(agent(&v("x done --title")).unwrap_err().contains("--title"));
        assert!(shot(&v("inicio")).is_err());
        assert!(scene("no-existe").is_none());
    }
}
