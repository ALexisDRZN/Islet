//! Datos inventados para `--shot` y las pruebas. Nada de aquí lee la PC.
use crate::{clock::{to_local, to_unix, Local, Now}, state::{Fps, Job, Meter, Notes, State}};
use islet_convert::{Failure, JobId, Outcome, Target};
use islet_core::{config, Agent, AgentStatus, AudioDevice, AudioState, Battery, ClipContent, ClipItem, Config, MediaState, Pixels, Place, Reminder, ShelfItem, SystemStats};
use islet_live::{fps::{FpsSample, Rate}, gpu::GpuReading, notifications::{Access, Notification}};
use islet_weather::{Condition, Current, Date, Day, Forecast, Hour};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

/// Portada abstracta: un sol bajo sobre bandas de mar.
pub fn cover(top: [f32; 3], low: [f32; 3], sun: [f32; 3]) -> Arc<Pixels> {
    const N: u32 = 256;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (u, v) = (x as f32 / N as f32, y as f32 / N as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
            let mut c = mix(top, low, v * 1.1);
            let d = ((u - 0.5).powi(2) + (v - 0.44).powi(2)).sqrt();
            c = mix(c, sun, (1.0 - d * 1.7).max(0.0).powi(3) * 0.7);
            c = mix(c, sun, ((0.2 - d) * 160.0).clamp(0.0, 1.0));
            for (i, base) in [0.60f32, 0.71, 0.82].iter().enumerate() {
                let wave = base + 0.018 * (u * 9.0 + i as f32 * 2.1).sin();
                c = mix(c, mix(low, [0.02, 0.03, 0.07], 0.25 + 0.28 * i as f32), ((v - wave) * 160.0).clamp(0.0, 1.0));
            }
            data.extend([c[2], c[1], c[0]].map(|k| (k.clamp(0.0, 1.0) * 255.0) as u8));
            data.push(255);
        }
    }
    Arc::new(Pixels { width: N, height: N, data })
}
/// Icono de archivo de ejemplo: hoja de color con la esquina clara.
fn file_icon(c: [u8; 3], dir: bool) -> Arc<Pixels> {
    const N: i32 = 96;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    let inside = |x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, q: f32| {
        let (dx, dy) = ((l + q - x).max(x - (r - q)).max(0.0), (t + q - y).max(y - (b - q)).max(0.0));
        (q + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0)
    };
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (a, k) = if dir {
                let tab = inside(fx, fy, 8.0, 18.0, 48.0, 50.0, 8.0);
                let body = inside(fx, fy, 8.0, 27.0, 88.0, 80.0, 9.0);
                (tab.max(body), if body > 0.5 { 1.0 - (fy - 27.0) * 0.003 } else { 0.78 })
            } else {
                let fold = ((fx - fy) - 40.0).clamp(0.0, 1.0);
                (inside(fx, fy, 18.0, 6.0, 78.0, 90.0, 9.0) * (1.0 - fold), if fx > 54.0 && fy < 30.0 { 0.72 } else { 1.0 })
            };
            data.extend([c[2], c[1], c[0]].map(|v| (v as f32 * k * a) as u8));
            data.push((a * 255.0) as u8);
        }
    }
    Arc::new(Pixels { width: N as u32, height: N as u32, data })
}

pub fn now() -> Now {
    let unix = to_unix(&Local { year: 2026, month: 12, day: 29, weekday: 2, hour: 14, minute: 32, second: 8 }).unwrap_or(1_798_576_328);
    Now { unix: unix as f64, local: to_local(unix), inst: Instant::now(), t: 7.3 }
}

/// Un día normal, con algo en cada vista.
pub fn state() -> (State, Now) {
    let now = now();
    let t = now.secs();
    let at = |ago: u64| UNIX_EPOCH + Duration::from_secs(t - ago);
    let clip = |id, content, ago, pinned| ClipItem { id, content, at: at(ago), pinned };
    let file = |id, name: &str, c, dir| ShelfItem { id, path: PathBuf::from(r"C:\Ejemplo").join(name), name: name.into(), is_dir: dir, icon: Some(file_icon(c, dir)) };
    let agent = |id: &str, title: &str, detail: &str, project: &str, status, ago| Agent { id: id.into(), title: title.into(), detail: detail.into(), project: project.into(), status, updated: t - ago };
    let wave = |i: f32, a: f32, b: f32| (0.5 + 0.5 * (i * a + b).sin()) * (0.6 + 0.4 * (i * 0.71 + b).cos().abs());
    let stats_history: Vec<SystemStats> = (0..60)
        .map(|i| {
            let i = i as f32;
            SystemStats {
                cpu: 0.10 + 0.42 * wave(i, 0.23, 0.4).powi(2),
                gpu: Some(0.06 + 0.62 * wave(i, 0.12, 4.0).powi(3)),
                gpu_waits: false,
                memory: 0.55 + 0.05 * wave(i, 0.07, 1.0),
                memory_used_gb: 18.3,
                memory_total_gb: 31.8,
                net_down: 2_400_000.0 * (0.2 + 1.6 * wave(i, 0.31, 2.0).powi(3)) as f64,
                net_up: 310_000.0 * (0.3 + wave(i, 0.27, 0.7)) as f64,
            }
        })
        .collect();
    let base = islet_core::State {
        config: Config {
            welcomed: true,
            notifications: true,
            place: Some(place()),
            todos: ["Mandar el presupuesto", "Comprar café en grano", "Respaldar las fotos"].iter().enumerate().map(|(i, x)| config::Todo { text: x.to_string(), done: i == 2 }).collect(),
            ..Config::default()
        },
        media: Some(MediaState {
            kind: islet_core::MediaKind::Music,
            title: "Marea baja".into(),
            artist: "Los Faros del Sur".into(),
            app: "Reproductor".into(),
            art: Some(cover([0.16, 0.13, 0.36], [0.93, 0.42, 0.36], [1.0, 0.86, 0.62])),
            accent: Some([1.0, 0.65, 0.52]),
            playing: true,
            position: Duration::from_secs(84),
            duration: Duration::from_secs(238),
            sampled_at: Some(now.inst),
            can_seek: true,
            can_next: true,
            can_previous: true,
        }),
        audio: AudioState {
            volume: 0.62,
            muted: false,
            mic_present: true,
            mic_muted: false,
            mic_volume: 0.8,
            mic_in_use: false,
            outputs: ["Altavoces (Realtek Audio)", "Audífonos inalámbricos", "Monitor LG (HDMI)"]
                .iter()
                .enumerate()
                .map(|(i, n)| AudioDevice { id: i.to_string(), name: n.to_string(), is_default: i == 0 })
                .collect(),
        },
        stats: stats_history[59].clone(),
        stats_history,
        battery: Some(Battery { percent: 82, charging: false, minutes_left: Some(215) }),
        clips: vec![
            clip(9, ClipContent::Text("La reunión se mueve al jueves a las 11. Lleva las muestras de color y la lista de precios.".into()), 40, false),
            clip(8, ClipContent::Link("https://ejemplo.mx/articulos/como-cuidar-plantas-de-interior".into()), 320, false),
            clip(7, ClipContent::Image(cover([0.10, 0.30, 0.42], [0.36, 0.78, 0.68], [0.98, 0.93, 0.75])), 900, false),
            clip(6, ClipContent::Files(vec![r"C:\Ejemplo\Presupuesto 2027.xlsx".into(), r"C:\Ejemplo\Logo.svg".into(), r"C:\Ejemplo\Notas.txt".into()]), 2400, false),
            clip(5, ClipContent::Text("Av. de los Fresnos 214, interior 3".into()), 7800, true),
            clip(4, ClipContent::Text("fn main() {\n    println!(\"hola\");\n}".into()), 9000, false),
            clip(3, ClipContent::Text("Receta: 250 g de harina, 5 g de sal, 160 ml de agua tibia".into()), 12_000, false),
        ],
        shelf: vec![
            file(1, "Presupuesto 2027.xlsx", [92, 184, 128], false),
            file(2, "Fotos del viaje", [240, 190, 96], true),
            file(3, "Contrato firmado.pdf", [232, 110, 100], false),
            file(4, "Logo final definitivo v3.svg", [150, 140, 240], false),
            file(5, "Presentación.pptx", [240, 148, 90], false),
            file(6, "Notas.txt", [168, 178, 190], false),
            file(7, "Referencias", [240, 190, 96], true),
        ],
        reminders: vec![
            Reminder { id: 1, text: "Té verde".into(), due: t + 272, is_timer: true, total_secs: 600, fired: false },
            Reminder { id: 2, text: "Llamar a Ana".into(), due: t + 10_672, is_timer: false, total_secs: 0, fired: false },
            Reminder { id: 3, text: "Dentista".into(), due: t + 86_400 - 19_928, is_timer: false, total_secs: 0, fired: false },
        ],
        agents: vec![
            agent("a", "Permiso para ejecutar pruebas", "Quiere correr «cargo test --workspace»", "Islet", AgentStatus::Needs, 25),
            agent("b", "Rehaciendo la página de inicio", "Editando estilos.css", "Tienda", AgentStatus::Working, 130),
            agent("c", "Informe de ventas listo", "3 archivos creados", "Reportes", AgentStatus::Done, 420),
        ],
    };
    let s = State { base, sky: crate::state::Sky { forecast: Some(Arc::new(forecast(t as i64, true))), ..Default::default() }, notes: notes(t), hub: crate::hub::demo::hub(t), ..Default::default() };
    (s, now)
}

/// Todo vacío, como recién instalado (con la bienvenida ya leída).
pub fn empty() -> (State, Now) {
    let base = islet_core::State { config: Config { welcomed: true, ..Config::default() }, ..Default::default() };
    (State { base, ..Default::default() }, now())
}

pub fn place() -> Place {
    Place { name: "Madrid".into(), region: "Comunidad de Madrid".into(), country: "España".into(), lat: 40.4, lon: -3.7 }
}
pub fn cities() -> Vec<Place> {
    [("Guadalajara", "Jalisco", "México", 20.7, -103.3), ("Guadalajara", "Castilla-La Mancha", "España", 40.6, -3.2), ("Guadalajara de Buga", "Valle del Cauca", "Colombia", 3.9, -76.3)]
        .map(|(n, r, c, lat, lon)| Place { name: n.into(), region: r.into(), country: c.into(), lat, lon })
        .into()
}
/// Un día variado, para ver muchos cielos a la vez.
pub fn forecast(now: i64, day: bool) -> Forecast {
    use Condition::*;
    let sky = if day { [PartlyCloudy, Cloudy, LightRain, Rain, Thunderstorm, Showers, Cloudy, MostlyClear, Clear] } else { [Clear, MostlyClear, PartlyCloudy, Fog, Drizzle, Snow, Cloudy, MostlyClear, Clear] };
    let temps = [13.4, 13.0, 12.1, 10.6, 9.8, 9.1, 8.4, 7.9, 7.2];
    let hour = now / 3600 * 3600;
    Forecast {
        place: place(),
        current: Current { temp: if day { 14.2 } else { 5.6 }, feels_like: Some(if day { 12.8 } else { 3.1 }), condition: sky[0], is_day: day, humidity: Some(58), wind: Some(14.0), rain_chance: Some(20) },
        observed_at: now - 420,
        utc_offset: -6 * 3600,
        hours: (0..24).map(|i| Hour { time: hour + i * 3600, temp: temps[(i as usize).min(8)], condition: sky[(i as usize + 8) % 9], is_day: day && i < 5, rain_chance: Some([5, 10, 45, 80, 90, 60, 20, 5, 0][(i as usize + 8) % 9]) }).collect(),
        days: [(29, PartlyCloudy, 15.0, 4.0), (30, Rain, 11.0, 6.0), (31, Thunderstorm, 9.0, 3.0), (1, Snow, 3.0, -2.0), (2, Fog, 7.0, -1.0), (3, Clear, 12.0, 1.0)]
            .map(|(d, condition, high, low)| Day { date: Date { year: if d > 20 { 2026 } else { 2027 }, month: if d > 20 { 12 } else { 1 }, day: d }, condition, high, low, rain_chance: None })
            .into(),
    }
}
fn notes(t: u64) -> Notes {
    let note = |id, app: &str, c: [u8; 3], title: &str, body: &str, ago| {
        Arc::new(Notification { id, aumid: String::new(), app: app.into(), icon: Some(app_icon(c)), title: title.into(), body: body.into(), at: UNIX_EPOCH + Duration::from_secs(t - ago) })
    };
    Notes {
        access: Some(Access::Allowed),
        list: vec![
            note(1, "Mensajes", [88, 200, 130], "Lucía", "¿Llegas a las 6? Ya aparté la mesa de la terraza.", 20),
            note(2, "Correo", [92, 150, 240], "Tu pedido va en camino", "Llega mañana entre 9:00 y 14:00. Puedes seguirlo desde la aplicación.", 840),
            note(3, "Calendario", [240, 120, 104], "Junta con diseño", "En 15 minutos · Sala 2", 2700),
            note(4, "Descargas", [180, 150, 240], "Descarga completa", "catalogo-invierno.pdf", 9000),
        ],
        quiet: false,
        fresh: false,
    }
}
/// Cuadro redondeado de un color con un punto claro.
fn app_icon(c: [u8; 3]) -> Arc<Pixels> {
    const N: i32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (u, v) = (x as f32 - 31.5, y as f32 - 31.5);
            let k = if (u * u + v * v).sqrt() < 13.0 { [255.0; 3] } else { c.map(|c| c as f32 * (1.08 - y as f32 * 0.004)) };
            data.extend([k[2], k[1], k[0]].map(|v| v.min(255.0) as u8));
            data.push(255);
        }
    }
    Arc::new(Pixels { width: N as u32, height: N as u32, data })
}
/// Conversiones en todos los estados: en curso, lista, con errores y fallida.
pub fn jobs() -> Vec<Job> {
    let p = |n: &str| PathBuf::from(r"C:\Ejemplo").join(n);
    let job = |id, files: &[&str], target, fraction, outcome| Job { id: JobId(id), files: files.iter().map(|f| p(f)).collect(), target, fraction, done: 3, outcome };
    let secs = Duration::from_millis(640);
    let bad = |f: &str, m: &str| Failure { file: p(f), message: m.into() };
    vec![
        job(4, &["Playa.png", "Cena.png", "Perro.png", "Lago.png", "Tren.png"], Target::Jpg, 0.64, None),
        job(3, &["Contrato firmado.docx"], Target::Pdf, 1.0, Some(Outcome { outputs: vec![p("Contrato firmado.pdf")], elapsed: secs, ..Default::default() })),
        job(2, &["Logo.webp", "Portada.webp"], Target::Png, 1.0, Some(Outcome { outputs: vec![p("Logo.png")], failures: vec![bad("Portada.webp", "El archivo está dañado o incompleto.")], elapsed: secs, ..Default::default() })),
        job(1, &["Nota de voz.m4a"], Target::Mp3, 1.0, Some(Outcome { failures: vec![bad("Nota de voz.m4a", "Para audio y video hace falta ffmpeg y no está en esta PC.")], elapsed: secs, ..Default::default() })),
    ]
}
pub fn playing() -> Fps {
    Fps { meter: Meter::Running, sample: Some(FpsSample { rate: Rate { pid: 1, fps: 143.6, frame_ms: 6.96, low_1: Some(118.2) }, app: "Ejemplo".into(), fullscreen: true, game: true }) }
}
pub fn gpu() -> GpuReading {
    GpuReading { name: "GPU de ejemplo".into(), celsius: Some(67), watts: Some(182.0) }
}

/// Temas propios de ejemplo; el segundo, a medio editar.
pub fn themes(s: &mut State) {
    use islet_look::{Rgb, Theme};
    for (name, bg, accent) in [("Café de olla", 0x2A1A12, 0xFFB26B), ("Bugambilia", 0x2B0F24, 0xFF6FB5), ("Nieve de limón", 0xF3F7E6, 0x3E7A1E), ("Un nombre larguísimo aquí", 0x101A3A, 0x7FD4FF)] {
        s.looks.add(Theme::new(name, Rgb::hex(bg), Rgb::hex(accent)));
    }
    s.config.style.wear = islet_core::Wear::Own(2);
}

/// Textos absurdamente largos y listas llenas.
pub fn long() -> (State, Now) {
    let (mut s, now) = state();
    let t = "Concierto para piano y orquesta n.º 2 en do menor, op. 18: Adagio sostenuto (Grabación remasterizada de 1959)";
    if let Some(m) = &mut s.media {
        m.title = t.into();
        m.artist = "Orquesta Filarmónica de la Universidad Nacional y Coro de Niños Cantores del Valle".into();
        m.app = "Reproductor con un nombre bastante largo".into();
        m.duration = Duration::from_secs(4210);
        m.position = Duration::from_secs(3725);
    }
    for i in 0..9 {
        s.config.todos.insert(0, config::Todo { text: format!("Pendiente número {} con una explicación que no cabe en un solo renglón de la isla", 9 - i), done: false });
        s.reminders.push(Reminder { id: 20 + i, text: format!("Revisar el horno y sacar la segunda charola de galletas, tanda {}", i + 1), due: now.secs() + 4000 + i * 700, is_timer: i % 2 == 0, total_secs: 9000, fired: false });
        s.agents.push(Agent { id: format!("x{i}"), title: "Migrando la base de datos de clientes a la versión nueva del esquema".into(), detail: "Leyendo D:/Proyectos/una/ruta/muy/larga/que/no/termina/nunca/de/verdad/esquema.sql".into(), project: "Administración central".into(), status: AgentStatus::Working, updated: now.secs() - 900 });
        s.audio.outputs.push(AudioDevice { id: format!("y{i}"), name: format!("Interfaz de audio profesional de ocho canales, salida {}", i + 1), is_default: false });
        s.shelf.push(ShelfItem { id: 20 + i, name: format!("Documento con un nombre larguísimo que no cabe {}.docx", i + 1), path: PathBuf::from(format!(r"C:\Ejemplo\Documento {i}.docx")), is_dir: false, icon: None });
        s.clips.push(ClipItem { id: 40 + i, content: ClipContent::Text(t.into()), at: SystemTime::UNIX_EPOCH + Duration::from_secs(now.secs() - 90_000), pinned: false });
    }
    for i in 0..6 {
        let mut n = (*s.notes.list[i % 4]).clone();
        (n.id, n.title, n.body, n.app) = (30 + i as u32, "Actualización de la política de uso del servicio de mensajería interna".into(), t.into(), "Programa con nombre larguísimo de verdad".into());
        s.notes.list.insert(0, Arc::new(n));
        let mut j = jobs()[i % 4].clone();
        j.id = JobId(50 + i as u64);
        j.files = vec![PathBuf::from(format!(r"C:\Ejemplo\Escaneo de la escritura de la casa y todos sus anexos notariales {i}.tiff"))];
        s.convert.jobs.push(j);
    }
    crate::hub::demo::long(&mut s.hub, now.secs());
    if let Some(p) = &mut s.config.place {
        p.name = "San Cristóbal de las Casas".into();
    }
    if let Some(f) = &s.sky.forecast {
        let mut f = (**f).clone();
        f.place.name = "San Cristóbal de las Casas".into();
        (f.current.temp, f.current.condition) = (-28.4, Condition::MostlyClear);
        s.sky.forecast = Some(Arc::new(f));
    }
    if let Some(r) = s.reminders.first_mut() {
        r.text = "Revisar el horno y sacar la primera charola".into();
    }
    if let Some(a) = s.agents.first_mut() {
        a.title = "Permiso para borrar la carpeta temporal del proyecto anterior".into();
        a.detail = "Quiere ejecutar un comando larguísimo que no cabe en este espacio de ninguna manera".into();
    }
    (s, now)
}
