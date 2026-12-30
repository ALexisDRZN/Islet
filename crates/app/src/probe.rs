//! Comprobación en vivo para desarrollo (`--exit-after N --probe archivo`): abre, cambia de vista y cierra sin tocar
//! el ratón ni el foco, y revisa con Windows quién recibiría un clic en cada punto. No registra nada del usuario.
use crate::{app::Key, clock::Now, services::News, shell::CANVAS, state::{file_name, Meter}, ui::{id, FieldId}, views::View, window::Main};
use islet_convert::Target;
use islet_live::fps::{FpsEvent, FpsSample};
use std::{cell::Cell, collections::HashMap, fmt::Write, path::PathBuf, time::{Duration, Instant}};
use windows::Win32::Foundation::{CloseHandle, LocalFree, FILETIME, HLOCAL, LPARAM, POINT, WPARAM};
use windows::Win32::System::{Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32}, ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX}, Threading::{GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION}};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowLongW, PostMessageW, WindowFromPoint, GA_ROOT, GWL_EXSTYLE, WS_EX_TOPMOST, WM_LBUTTONDOWN, WM_LBUTTONUP};

mod style;
#[path = "probe_b.rs"]
mod tools;
/// Paso que espera a que pase algo de verdad. Devuelve qué anotar cuando termina.
pub type Wait = Box<dyn FnMut(&mut Main) -> Option<String>>;

pub struct Probe {
    steps: &'static [Step],
    /// Pruebas que dependen de cuánto tarde cada cosa.
    script: std::collections::VecDeque<(String, Wait)>,
    script_at: Option<f64>,
    out: PathBuf,
    stage: usize,
    since: (f64, f64, u32),
    frames: u32,
    slow: Duration,
    /// Tiempo dibujando y tiempo de la propia revisión de clics, que no es de la app.
    spent: (Duration, Duration),
    log: String,
    /// Puntos, clics robados, clics perdidos y puntos tapados por otra ventana que va encima de todas.
    checked: [u32; 5],
    /// Revisiones saltadas porque la isla se había quitado de en medio (algo a pantalla completa).
    away: u32,
    turn: u32,
    look_at: f32,
}

fn cpu() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
    }
    seconds(&t[2..])
}
fn seconds(t: &[FILETIME]) -> f64 {
    t.iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum()
}
fn memory() -> (f64, f64) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let n = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast::<PROCESS_MEMORY_COUNTERS>(), n);
    }
    (m.WorkingSetSize as f64 / 1048576.0, m.PrivateUsage as f64 / 1048576.0)
}

type Step = (f32, &'static str, fn(&mut Main));
const STEPS: &[Step] = &[
    (1.2, "arranque", |_| {}),
    (2.6, "reposo compacta", |m| m.app.open(View::Home, true)),
    (3.2, "abrir", |m| click(m, id("ir", View::Stats as u64))),
    (3.8, "clic en Sistema", |m| click(m, id("ir", View::Home as u64))),
    (4.4, "clic en Inicio", |_| {}),
    (4.9, "abierta quieta", |m| m.app.close()),
    (5.5, "cerrar", |_| {}),
];
/// `ISLET_PRUEBA=musica`: el ecualizador con una canción inventada, sin tocar la real.
const MUSIC: &[Step] = &[
    (1.6, "arranque", |m| m.app.event(islet_core::Event::Media(crate::demo::state().0.base.media))),
    (2.4, "aparece la música", |_| {}),
    (5.5, "música compacta", |_| {}),
];
/// Clic de verdad por la cola de mensajes, solo en la ventana propia.
fn click(m: &mut Main, target: u64) {
    let Some(h) = m.app.ui.hits.iter().find(|h| h.id == target) else { return };
    let (x, y) = h.rect.center();
    let l = LPARAM(((x * m.scale) as isize) | (((y * m.scale) as isize) << 16));
    unsafe {
        let _ = PostMessageW(Some(m.input), WM_LBUTTONDOWN, WPARAM(1), l);
        let _ = PostMessageW(Some(m.input), WM_LBUTTONUP, WPARAM(0), l);
    }
}

fn at(m: &Main, target: u64) -> Option<(f32, f32)> {
    m.app.ui.hits.iter().find(|h| h.id == target).map(|h| h.rect.center())
}
thread_local! {
    /// Cuánto puede dormir la isla antes de volver a mirar el guion; así la prueba no la mantiene despierta.
    static PAUSE: Cell<f32> = const { Cell::new(0.03) };
}
/// Segundos de procesador de cada hilo, con su nombre.
fn threads() -> HashMap<u32, (String, f64)> {
    let mut all = HashMap::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return all };
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(list, &mut e).is_ok();
        while more {
            if e.th32OwnerProcessID == GetCurrentProcessId() {
                if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let name = GetThreadDescription(h).map_or(String::new(), |p| {
                        let s = p.to_string().unwrap_or_default();
                        let _ = LocalFree(Some(HLOCAL(p.0.cast())));
                        s
                    });
                    let mut t = [FILETIME::default(); 4];
                    let [a, b, k, u] = &mut t;
                    let _ = GetThreadTimes(h, a, b, k, u);
                    all.insert(e.th32ThreadID, (name, seconds(&t[2..])));
                    let _ = CloseHandle(h);
                }
            }
            more = Thread32Next(list, &mut e).is_ok();
        }
        let _ = CloseHandle(list);
    }
    all
}
/// Espera `secs` sin hacer nada, para medir el reposo. Si algo gastó, dice qué hilos.
pub fn rest(secs: f64) -> Wait {
    let mut start = None;
    Box::new(move |_| {
        let (t, c, before) = start.get_or_insert_with(|| {
            // Primero: listar los hilos del sistema gasta unos 40 ms que no son de la isla.
            let before = threads();
            (Instant::now(), cpu(), before)
        });
        let took = t.elapsed().as_secs_f64();
        PAUSE.set((secs - took).max(0.02) as f32);
        if took < secs {
            return None;
        }
        let used = (cpu() - *c) / took * 100.0;
        let mut who: Vec<(String, f64)> = threads().into_iter().map(|(id, (name, s))| (name, (s - before.get(&id).map_or(0.0, |b| b.1)) / took * 100.0)).filter(|w| w.1 > 0.5).collect();
        who.sort_by(|a, b| b.1.total_cmp(&a.1));
        let who: String = who.iter().take(4).map(|(n, s)| format!(", {} {s:.1}", if n.is_empty() { "sin nombre" } else { n })).collect();
        Some(format!("reposo: {used:.2} % de un núcleo{who}"))
    })
}
/// `ISLET_ARCHIVOS="a.jpg>pdf|b.png;c.png>unir"`: arrastra cada grupo sobre la isla, lo suelta en su formato (o en
/// Convertir y pulsa el botón) y espera el resultado, por el mismo camino que un arrastre de verdad.
fn convert_script() -> Vec<(String, Wait)> {
    let list = std::env::var("ISLET_ARCHIVOS").unwrap_or_default();
    let mut v: Vec<(String, Wait)> = Vec::new();
    for job in list.split('|').filter(|j| !j.is_empty()) {
        let (files, to) = job.split_once('>').unwrap_or((job, "pdf"));
        let files: Vec<PathBuf> = files.split(';').map(PathBuf::from).collect();
        let target = match to {
            "unir" => Target::MergePdf,
            "separar" => Target::SplitPdf,
            e => Target::ALL.iter().copied().find(|t| t.extension() == e && !matches!(t, Target::MergePdf | Target::SplitPdf)).unwrap_or(Target::Pdf),
        };
        let name = format!("{} -> {to}", files.iter().map(|f| file_name(f)).collect::<Vec<_>>().join(" + "));
        let given = files.clone();
        v.push((format!("{name}: arrastrar y saber formatos"), Box::new(move |m| {
            if m.app.shell.view != View::Drop {
                m.app.drag_enter(given.clone());
            }
            let t = m.app.s.convert.drag.as_ref()?.targets.clone()?;
            (!m.app.moving()).then(|| format!("{} formatos", t.len()))
        })));
        let mut dropped = false;
        v.push((format!("{name}: soltar y convertir"), Box::new(move |m| {
            if !dropped {
                let direct = at(m, id("z-formato", target as u64));
                let (x, y) = direct.or(at(m, id("z-convertir", 0)))?;
                m.app.drag_move(x, y);
                m.app.drop_files(x, y, files.clone());
                dropped = true;
                return None;
            }
            if m.app.s.convert.choice.is_some() {
                if !m.app.moving() {
                    click(m, id("c-formato", target as u64));
                }
                return None;
            }
            let o = m.app.s.convert.jobs.first()?.outcome.clone()?;
            let made: Vec<String> = o.outputs.iter().map(|p| format!("{} ({} KB)", file_name(p), std::fs::metadata(p).map_or(0, |m| m.len() / 1024))).collect();
            let bad: Vec<&str> = o.failures.iter().map(|f| f.message.as_str()).collect();
            Some(format!("salió {made:?} en {:.2} s, errores {bad:?}, notas {:?}", o.elapsed.as_secs_f32(), o.notes))
        })));
    }
    v.push(("cerrada".into(), Box::new(|m| {
        m.app.close();
        Some(String::new())
    })));
    v.push(("con el convertidor en espera".into(), rest(4.0)));
    v
}
/// Escribe una ciudad conocida, elige la primera y espera el pronóstico.
fn weather_script() -> Vec<(String, Wait)> {
    let mut asked = false;
    let mut chosen = false;
    vec![
        ("buscar Tokyo".into(), Box::new(move |m| {
            if !asked {
                m.app.run(crate::ui::Cmd::EditCity(true));
                m.app.insert("Tokyo");
                m.app.key(Key::Enter, false, false);
                asked = true;
            }
            let r = m.app.s.sky.found.clone()?;
            Some(r.map_or_else(|e| e.message().to_owned(), |v| format!("{} ciudades, la primera {}", v.len(), v[0].label())))
        })),
        ("elegirla y recibir el pronóstico".into(), Box::new(move |m| {
            if !chosen {
                if !m.app.moving() && at(m, id("ciudad", 0)).is_some() {
                    click(m, id("ciudad", 0));
                    chosen = true;
                }
                return None;
            }
            let f = m.app.s.sky.forecast.clone()?;
            Some(format!("{:.0} °C, {}, {} horas, {} días", f.current.temp, f.current.condition.text(f.current.is_day), f.hours.len(), f.days.len()))
        })),
        ("cerrada".into(), Box::new(|m| {
            m.app.close();
            Some(String::new())
        })),
        ("asentarse".into(), rest(2.0)),
        ("con el clima encendido".into(), rest(6.0)),
    ]
}
/// Abre https://example.com desde el campo de "Más" y luego enciende "Sin internet".
fn web_script() -> Vec<(String, Wait)> {
    let mut asked = false;
    vec![
        ("abrir example.com desde el campo".into(), Box::new(move |m| {
            if !asked {
                m.app.open(View::More, false);
                m.app.ui.focus = Some(FieldId::Web);
                m.app.insert("https://example.com");
                m.app.key(Key::Enter, false, false);
                asked = true;
            }
            m.app.s.page_open.then(|| format!("isla abierta: {}", m.app.shell.open))
        })),
        ("navegador a la vista".into(), rest(3.0)),
        ("ocultarlo desde la barra".into(), Box::new(|m| {
            m.app.run(crate::ui::Cmd::Go(View::Web));
            Some(String::new())
        })),
        ("navegador oculto".into(), rest(2.0)),
        ("encender Sin internet".into(), Box::new(|m| {
            let c = islet_core::Config { offline: true, ..m.app.s.config.clone() };
            m.app.run(crate::ui::Cmd::Act(islet_core::Action::SetConfig(Box::new(c))));
            Some(String::new())
        })),
        ("sin internet".into(), rest(3.0)),
    ]
}

/// El contador sobre un juego inventado, sin ayudante ni permiso de administrador.
fn game_script() -> Vec<(String, Wait)> {
    let tell = |s: Option<FpsSample>| -> Wait {
        Box::new(move |m| {
            // Directo al estado: pedirlo como el usuario lanzaría el aviso de administrador.
            m.app.s.fps.meter = Meter::Running;
            m.app.news(News::Fps(FpsEvent::Sample(s.clone())));
            Some(String::new())
        })
    };
    let look = || -> Wait { Box::new(|m| Some(m.windows())) };
    let game = |fps: f32| crate::demo::playing().sample.map(|mut s| { s.rate.fps = fps; s });
    let full = |on: bool| -> Wait { Box::new(move |m| { m.pretend_game(on); Some(String::new()) }) };
    let mut v: Vec<(String, Wait)> = vec![("empieza el juego".into(), tell(game(143.6))), ("pantalla completa".into(), full(true)), ("un momento".into(), rest(0.3)), ("contador".into(), look())];
    for fps in [97.0, 61.0, 240.0] {
        v.push((format!("{fps} FPS"), tell(game(fps))));
        v.push(("un segundo así".into(), rest(1.0)));
    }
    v.extend([("termina el juego, sigue la pantalla completa".into(), tell(None)), ("un momento".into(), rest(0.3)), ("nada".into(), look()),
        ("sale de pantalla completa".into(), full(false)), ("un momento".into(), rest(0.6)), ("isla".into(), look())]);
    v
}

/// Sitio, tira, tamaño, arrastre con un puntero inventado, ceder el paso, ocultarse y capturas.
fn window_script() -> Vec<(String, Wait)> {
    use islet_core::Config;
    fn set(name: &str, f: fn(&mut Config, &str)) -> (String, Wait) {
        (name.into(), Box::new(move |m| {
            let mut c = m.app.s.config.clone();
            f(&mut c, &m.app.s.screen);
            m.app.run(crate::ui::Cmd::Act(islet_core::Action::SetConfig(Box::new(c))));
            Some(String::new())
        }))
    }
    /// Espera a que todo se quede quieto y dice dónde quedó, respecto al área útil.
    fn still(what: &'static str) -> (String, Wait) {
        let mut quiet = 0;
        (format!("  {what}"), Box::new(move |m| {
            quiet = if m.moving() { 0 } else { quiet + 1 };
            if quiet < 4 {
                return None;
            }
            let (s, k) = (m.screen()?.clone(), m.scale);
            let (x, y) = m.anchor_px();
            let r = m.app.shell.silhouettes().first()?.rect;
            let (l, t) = (m.origin.0 as f32 + r.x * k, m.origin.1 as f32 + r.y * k);
            let inside = l >= s.work.left as f32 - 1.0 && t >= s.work.top as f32 - 1.0 && l + r.w * k <= s.work.right as f32 + 1.0 && t + r.h * k <= s.work.bottom as f32 + 1.0;
            let c = &m.app.s.config;
            Some(format!("ancla ({:.0}, {:.0}) de {}x{}, forma {:.0}x{:.0}, cabe {inside}, hacia arriba {}, escondida {}, guardado {:?}", x - s.work.left as f32, y - s.work.top as f32,
                s.work.right - s.work.left, s.work.bottom - s.work.top, r.w * k, r.h * k, m.app.shell.frame().up, c.tucked, c.spot(&s.id)))
        }))
    }
    fn act(name: &str, f: fn(&mut Main) -> String) -> (String, Wait) {
        (name.into(), Box::new(move |m| Some(f(m))))
    }
    /// Toma la compacta y la lleva a esa fracción del área útil en `secs`, tras quedarse un momento si `hold`.
    fn drag(name: &str, to: (f32, f32), secs: f32, hold: f32) -> (String, Wait) {
        let mut from: Option<(Instant, (f32, f32))> = None;
        (format!("arrastrar: {name}"), Box::new(move |m| {
            let s = m.screen()?.clone();
            let (t0, a) = *from.get_or_insert_with(|| {
                let (x, y) = m.anchor_px();
                let p = (x, y + 18.0 * m.scale);
                crate::os::pretend_cursor(Some((p.0 as i32, p.1 as i32)));
                let q = m.screen_point(p.0 as i32, p.1 as i32);
                m.app.pointer(Some(q));
                m.app.press(q.0, q.1, false);
                m.app.pointer(Some((q.0 + 10.0, q.1)));
                (Instant::now(), p)
            });
            PAUSE.set(0.005);
            let k = (t0.elapsed().as_secs_f32() / secs).min(1.0);
            let b = (s.work.left as f32 + to.0 * (s.work.right - s.work.left) as f32, s.work.top as f32 + to.1 * (s.work.bottom - s.work.top) as f32);
            crate::os::pretend_cursor(Some(((a.0 + (b.0 - a.0) * k) as i32, (a.1 + (b.1 - a.1) * k) as i32)));
            (t0.elapsed().as_secs_f32() >= secs + hold).then(|| {
                m.app.release(0.0, 0.0);
                String::new()
            })
        }))
    }
    fn free() -> (String, Wait) {
        act("  puntero lejos", |m| {
            crate::os::pretend_cursor(Some((-30_000, -30_000)));
            m.app.pointer(None);
            String::new()
        })
    }
    let count = |m: &mut Main| {
        let busy = m.app.s.busy_keys.len();
        format!("{} monitores, {busy} atajos ocupados, escala {}", crate::os::screens().len(), m.scale)
    };
    let capture = |m: &mut Main| format!("excluida de capturas: {}, rechazado: {}", m.hidden_from_capture(), m.app.s.capture_refused);
    let hit = |m: &mut Main| {
        let (x, y) = m.anchor_px();
        let h = unsafe { WindowFromPoint(POINT { x: x as i32, y: (y + 18.0 * m.scale) as i32 }) };
        format!("cediendo {}, el clic es de la isla {}, abierta {}", m.app.yielding(), h == m.input, m.app.shell.open)
    };
    vec![
        ("arranque".into(), rest(0.5)), free(), act("equipo", count), still("de siempre"),
        set("abajo a la derecha", |c, s| c.set_spot(s, Some((1.0, 1.0)))), still("compacta"),
        act("abrir Ajustes", |m| { m.app.open(View::Settings, true); String::new() }), still("abierta"),
        act("cerrar", |m| { m.app.close(); String::new() }), still("compacta"),
        set("a la izquierda", |c, s| c.set_spot(s, Some((0.0, 0.5)))), still("compacta"),
        act("abrir Inicio", |m| { m.app.open(View::Home, true); String::new() }), still("abierta"),
        act("cerrar", |m| { m.app.close(); String::new() }),
        set("tamaño 130 %", |c, _| c.size = 130), still("compacta"), set("tamaño 80 %", |c, _| c.size = 80), still("compacta"), set("tamaño 100 %, tenue, sin sombra", |c, _| (c.size, c.rest_opacity, c.shadow) = (100, 40, false)), still("compacta"),
        drag("a la derecha, con calma", (0.7, 0.4), 0.5, 0.25), free(), still("suelta"),
        drag("lanzada arriba", (0.7, 0.05), 0.12, 0.0), free(), still("escondida"),
        act("sacarla", |m| { m.app.tuck(false); String::new() }), still("compacta"),
        drag("cerca del centro", (0.507, 0.03), 0.5, 0.3), free(), still("imán"),
        act("el puntero pasa volando", |m| {
            let (x, y) = m.anchor_px();
            let p = (x as i32, (y + 18.0 * m.scale) as i32);
            crate::os::pretend_cursor(Some(p));
            let q = m.screen_point(p.0, p.1);
            m.app.give_way(q.0, q.1);
            String::new()
        }),
        ("  un instante".into(), rest(0.12)), act("  ", hit), ("  se detiene".into(), rest(0.6)), act("  ", hit), free(), ("  se va".into(), rest(1.0)), act("  ", hit),
        act("pasa otra vez y se va", |m| {
            let (x, y) = m.anchor_px();
            let q = m.screen_point(x as i32, (y + 18.0 * m.scale) as i32);
            m.app.give_way(q.0, q.1);
            String::new()
        }),
        // En la misma vuelta en que deja de ceder, antes de dibujarse.
        ("  enseguida".into(), Box::new(move |m| if m.app.yielding() { None } else { Some(hit(m)) })),
        set("fuera de capturas", |c, _| c.hide_in_capture = true), ("  ".into(), rest(0.1)), act("  ", capture), set("de nuevo en capturas", |c, _| c.hide_in_capture = false), ("  ".into(), rest(0.1)), act("  ", capture),
        // Cualquier programa instalado vale: ni hace falta saber cuál está delante, ni se anota.
        set("ocultarse ante lo que haya", |c, _| c.hide_apps = ('A'..='Z').map(|d| format!("{d}:")).collect()), ("  ".into(), rest(0.5)), act("  ", |m| format!("a la vista {}", m.on_screen())),
        set("y volver", |c, _| c.hide_apps.clear()), ("  ".into(), rest(0.5)), act("  ", |m| format!("a la vista {}", m.on_screen())),
        set("segundos en el reloj", |c, _| c.clock_seconds = true), ("  asentarse".into(), rest(1.5)), ("  ".into(), rest(5.0)),
        set("sin segundos", |c, _| c.clock_seconds = false), ("  asentarse".into(), rest(1.5)), ("  ".into(), rest(5.0)),
        set("seguir al ratón", |c, _| c.follow_mouse = true), ("  ".into(), rest(5.0)),
    ]
}

impl Probe {
    pub fn new(out: PathBuf) -> Self {
        let what = std::env::var("ISLET_PRUEBA").unwrap_or_default();
        let script = match what.as_str() {
            "reposo" => {
                let open = |v: View| -> (String, Wait) { ("abrir".into(), Box::new(move |m| { m.app.open(v, true); Some(format!("{v:?}")) })) };
                vec![("arranque".into(), rest(1.5)), ("todo apagado".into(), rest(5.0)), open(View::Home), ("asentarse".into(), rest(1.5)), ("Inicio quieta".into(), rest(2.0)),
                    open(View::Convert), ("asentarse".into(), rest(1.5)), ("Convertir quieta".into(), rest(2.0)), open(View::More), ("asentarse".into(), rest(1.5)), ("Más quieta".into(), rest(2.0))]
            }
            "juego" => game_script(),
            "convertir" => convert_script(),
            "clima" => weather_script(),
            "navegador" => web_script(),
            "ventana" => window_script(),
            "herramientas" => tools::script(),
            "control" => crate::hub::probe::script(),
            "aspecto" => style::look_script(),
            "widgets" => style::widgets_script(),
            _ => Vec::new(),
        };
        let steps = match what.as_str() {
            "musica" => MUSIC,
            "" => STEPS,
            _ => &[],
        };
        Self { steps, script: script.into(), script_at: None, out, stage: 0, since: (0.0, cpu(), 0), frames: 0, slow: Duration::ZERO, spent: Default::default(), log: String::new(), checked: [0; 5], away: 0, turn: 0, look_at: 1.0 }
    }
    pub fn mark(&mut self, what: &str, at: Duration) {
        let _ = writeln!(self.log, "{what}: a los {:.0} ms, CPU {:.0} ms", at.as_secs_f32() * 1000.0, cpu() * 1000.0);
    }
    /// Cuándo toca el paso siguiente.
    pub fn next(&self) -> Option<f32> {
        self.steps.get(self.stage).map(|s| s.0).or((!self.script.is_empty()).then_some(self.look_at))
    }
    fn run_script(&mut self, m: &mut Main, now: &Now) {
        if now.t < 1.0 {
            return;
        }
        let Some((name, f)) = self.script.front_mut() else { return };
        let began = *self.script_at.get_or_insert(now.t);
        let late = now.t - began > 60.0;
        PAUSE.set(0.03);
        let note = f(m);
        self.look_at = now.t as f32 + PAUSE.get();
        let Some(note) = note.or(late.then(|| "NO TERMINÓ".into())) else { return };
        let (ws, private) = memory();
        let _ = writeln!(self.log, "{name}: {:.2} s. {note} [{} cuadros, CPU {:.0} ms, memoria {ws:.0} MB, {private:.0} privada]", now.t - began, self.frames - self.since.2, cpu() * 1000.0);
        self.since.2 = self.frames;
        self.script.pop_front();
        self.script_at = None;
        let clicks = self.verdict();
        let _ = std::fs::write(&self.out, format!("{}{clicks}", self.log));
        if self.script.is_empty() {
            m.stop();
        }
    }
    fn verdict(&self) -> String {
        let [all, stolen, lost, covered, out] = self.checked;
        format!("clics: {all} puntos revisados ({out} fuera de la silueta), {stolen} robados, {lost} perdidos, {covered} tapados por otro programa; {} revisiones con la isla oculta\n", self.away)
    }
    pub fn frame(&mut self, d: Duration) {
        self.frames += 1;
        self.slow = self.slow.max(d);
        self.spent.0 += d;
    }
    pub fn step(&mut self, m: &mut Main, now: &Now) {
        self.turn += 1;
        if m.app.moving() && self.turn.is_multiple_of(4) || self.turn.is_multiple_of(40) {
            let began = Instant::now();
            self.clicks(m);
            self.spent.1 += began.elapsed();
        }
        self.run_script(m, now);
        let Some((at, name, act)) = self.steps.get(self.stage) else { return };
        if now.t < *at as f64 {
            return;
        }
        let c = cpu();
        let (t0, c0, f0) = self.since;
        let (ws, private) = memory();
        let _ = writeln!(
            self.log,
            "{name}: {:.2} s, {} cuadros, CPU {:.1} ms ({:.2} % de un núcleo), dibujar {:.1} ms (el peor {:.1}), revisar clics {:.1} ms, memoria {ws:.1} MB ({private:.1} privada), vista {:?}",
            now.t - t0,
            self.frames - f0,
            (c - c0) * 1000.0,
            (c - c0) / (now.t - t0) * 100.0,
            self.spent.0.as_secs_f32() * 1000.0,
            self.slow.as_secs_f32() * 1000.0,
            self.spent.1.as_secs_f32() * 1000.0,
            m.app.shell.view
        );
        self.since = (now.t, c, self.frames);
        (self.slow, self.spent) = Default::default();
        self.stage += 1;
        act(m);
        let clicks = self.verdict();
        let _ = std::fs::write(&self.out, format!("{}{clicks}", self.log));
    }
    /// Cada punto de la ventana: dentro de la silueta debe recibirlo la entrada; fuera, cualquier otra ventana.
    fn clicks(&mut self, m: &Main) {
        if !m.on_screen() {
            self.away += 1;
            return;
        }
        // Mientras cede el paso no debe recibir nada, y eso lo mira su propio guion.
        if m.app.yielding() {
            return;
        }
        for i in 0..28 {
            for j in 0..16 {
                let (x, y) = ((i as f32 + 0.5) * CANVAS.0 / 28.0, (j as f32 + 0.5) * CANVAS.1 / 16.0);
                let inside = m.app.shell.contains(x, y);
                // A menos de un píxel del borde, el redondeo puede ir a cualquier lado.
                if [(-1.2, 0.0), (1.2, 0.0), (0.0, -1.2), (0.0, 1.2)].iter().any(|d| m.app.shell.contains(x + d.0, y + d.1) != inside) {
                    continue;
                }
                let p = POINT { x: m.origin.0 + (x * m.scale) as i32, y: m.origin.1 + (y * m.scale) as i32 };
                let h = unsafe { WindowFromPoint(p) };
                let hit = h == m.input;
                // Lo mira cualquiera de fuera: un aviso, un menú o el reproductor en miniatura también van encima.
                let covered = !hit && inside && unsafe { GetWindowLongW(GetAncestor(h, GA_ROOT), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
                for (n, yes) in [true, hit && !inside, !hit && inside && !covered, covered, !inside].into_iter().enumerate() {
                    self.checked[n] += yes as u32;
                }
            }
        }
    }
}
