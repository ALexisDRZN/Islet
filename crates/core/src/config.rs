//! Configuración en %LOCALAPPDATA%\Islet\config.json. Lo que falte o esté dañado toma su valor por defecto.
use crate::{files, keys::Shortcuts, Modules, Place, Tab, Tools, Units};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering::Relaxed}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme { #[default] Ink, Aurora, Ember, Moss, Paper }
impl Theme { pub const ALL: [Theme; 5] = [Theme::Ink, Theme::Aurora, Theme::Ember, Theme::Moss, Theme::Paper]; }

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Config {
    pub theme: Theme,
    /// Abrir al pasar el puntero; si es false, se abre con clic.
    pub open_on_hover: bool,
    pub hide_in_fullscreen: bool,
    /// Historial del portapapeles: vive solo en memoria.
    pub clipboard_history: bool,
    pub clock_24h: bool,
    /// Distancia al borde superior, en píxeles lógicos. 0 = pegada, como muesca.
    pub top_margin: f32,
    pub todos: Vec<Todo>,
    /// Secciones con icono propio en la barra; el resto está en "Más". Inicio va siempre.
    pub bar: Vec<Tab>,
    /// "Sin internet": ni clima ni navegador abren conexiones.
    pub offline: bool,
    /// Sin ciudad, el clima está apagado.
    pub place: Option<Place>,
    pub units: Units,
    pub weather_in_clock: bool,
    /// Identificador del buscador del navegador; vacío = el predeterminado.
    pub search_engine: String,
    pub notifications: bool,
    /// Enseñar el texto en el aviso compacto. Apagado: solo qué programa avisa.
    pub notifications_content: bool,
    pub fps_corner: Corner,
    /// Ya se leyó la tarjeta de bienvenida.
    pub welcomed: bool,

    /// Milisegundos con el puntero quieto antes de abrirse.
    pub open_delay: u16,
    /// Tamaño de toda la isla, en tanto por ciento.
    pub size: u8,
    /// Opacidad de la compacta mientras nada pide atención, en tanto por ciento.
    pub rest_opacity: u8,
    pub shadow: bool,
    pub clock_seconds: bool,
    /// Qué enseña en reposo; el clima es `weather_in_clock`. Sin nada marcado, la hora.
    pub rest_time: bool,
    pub rest_date: bool,
    pub rest_battery: bool,
    /// Ancho que se le suma a la compacta, en píxeles lógicos.
    pub extra_width: f32,

    /// Fijada: no se arrastra ni cambia de ancho.
    pub locked: bool,
    /// Escondida: solo queda la tira.
    pub tucked: bool,
    /// Dónde la dejó el usuario en cada monitor. Sin entrada, centrada arriba.
    pub places: Vec<Spot>,
    /// Monitor en el que vive; vacío = el principal.
    pub screen: String,
    /// Irse al monitor donde está el ratón.
    pub follow_mouse: bool,
    /// Dejar pasar al puntero que cruza volando.
    pub give_way: bool,
    /// Programas ante los que se oculta: nombre ("juego.exe"), ruta completa o carpeta.
    pub hide_apps: Vec<String>,
    /// No salir en capturas ni grabaciones.
    pub hide_in_capture: bool,

    pub shortcuts: Shortcuts,
    /// Botones de Inicio, en su orden.
    pub home_buttons: Vec<Quick>,
    /// Programas (o accesos directos) a la mano en Inicio.
    pub favorites: Vec<PathBuf>,
    /// Captura, música, traducción, chats y voz.
    pub tools: Tools,
    pub modules: Modules,
    /// Tema puesto, personaje y widgets del escritorio.
    pub style: crate::Style,
}
/// Sitio de la isla en un monitor, como fracción de lo que puede moverse: aguanta cambios de resolución y de escala.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot { pub screen: String, pub x: f32, pub y: f32 }

/// Botones de Inicio. Lo que hace cada uno lo decide `app`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quick { Region, Convert, Mic, Mute, Tuck, Picker, Record, Command, ReadText, Screen, Code, Voice }
impl Quick { pub const ALL: [Quick; 12] = [Quick::Region, Quick::Convert, Quick::Mic, Quick::Mute, Quick::Tuck, Quick::Picker, Quick::Record, Quick::Command, Quick::ReadText, Quick::Screen, Quick::Code, Quick::Voice]; }
pub const QUICK_DEFAULT: [Quick; 4] = [Quick::Region, Quick::Convert, Quick::Mic, Quick::Tuck];

pub const SIZE: std::ops::RangeInclusive<u8> = 80..=130;
pub const REST_OPACITY: std::ops::RangeInclusive<u8> = 30..=100;
pub const OPEN_DELAY: std::ops::RangeInclusive<u16> = 0..=800;
pub const EXTRA_WIDTH: std::ops::RangeInclusive<f32> = 0.0..=320.0;
/// Listas que escribe el usuario: un archivo dañado no debe crecer sin fin.
pub const LIST_MAX: usize = 60;
pub const FAVORITES_MAX: usize = 8;
/// Dónde va el contador de FPS dentro de un juego.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Corner { #[default] Left, Center, Right }

/// Cuántas secciones caben en la barra además de Inicio, con la abierta desplegada y la hora.
pub const BAR_MAX: usize = 7;
pub const BAR_DEFAULT: [Tab; BAR_MAX] = [Tab::Media, Tab::Convert, Tab::Shelf, Tab::Clipboard, Tab::Web, Tab::Notifications, Tab::Stats];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo { pub text: String, pub done: bool }

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Ink, open_on_hover: true, hide_in_fullscreen: true, clipboard_history: true, clock_24h: true, top_margin: 8.0, todos: Vec::new(),
            bar: BAR_DEFAULT.to_vec(), offline: false, place: None, units: Units::Celsius, weather_in_clock: true, search_engine: String::new(),
            notifications: false, notifications_content: false, fps_corner: Corner::Left, welcomed: false,
            open_delay: 200, size: 100, rest_opacity: 100, shadow: true, clock_seconds: false, rest_time: true, rest_date: true, rest_battery: false, extra_width: 0.0,
            locked: false, tucked: false, places: Vec::new(), screen: String::new(), follow_mouse: false, give_way: true, hide_apps: Vec::new(), hide_in_capture: false,
            shortcuts: Shortcuts::default(), home_buttons: QUICK_DEFAULT.to_vec(), favorites: Vec::new(), tools: Tools::default(), modules: Modules::default(), style: crate::Style::default(),
        }
    }
}
pub fn data_dir() -> PathBuf {
    std::env::var_os("ISLET_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Islet"))
}
impl Config {
    pub fn load() -> Self {
        Self::load_from(&data_dir().join("config.json"))
    }
    /// Sin saber qué quería el usuario: ni historial ni red.
    fn unsure() -> Self {
        Self { clipboard_history: false, offline: true, ..Self::default() }
    }
    /// Un valor malo no se lleva a los demás. Si algo no se entendió, el archivo se aparta como `.bak` y el historial del
    /// portapapeles queda apagado mientras no conste que el usuario lo quería.
    fn load_from(path: &Path) -> Self {
        let (mut c, whole) = match files::read(path) {
            Ok(None) => (Self::default(), true),
            Ok(Some(b)) => Self::parse(&b),
            Err(_) => (Self::unsure(), false),
        };
        // Sin copia no se escribe encima (`save` lo vuelve a intentar).
        UNREAD.store(!whole && files::back_up(path).is_err(), Relaxed);
        c.top_margin = if c.top_margin.is_finite() { c.top_margin.clamp(0.0, 200.0) } else { 8.0 };
        c.place.take_if(|p| !p.is_valid());
        c.set_bar(c.bar.clone());
        c.tidy();
        c
    }
    /// Todo dentro de sus límites, aunque el archivo se haya editado a mano.
    fn tidy(&mut self) {
        fn unique<T: PartialEq + Clone>(v: &mut Vec<T>, max: usize) {
            let old = std::mem::take(v);
            old.into_iter().for_each(|t| if v.len() < max && !v.contains(&t) { v.push(t) });
        }
        self.size = self.size.clamp(*SIZE.start(), *SIZE.end());
        self.rest_opacity = self.rest_opacity.clamp(*REST_OPACITY.start(), *REST_OPACITY.end());
        self.open_delay = self.open_delay.min(*OPEN_DELAY.end());
        self.extra_width = if self.extra_width.is_finite() { self.extra_width.clamp(*EXTRA_WIDTH.start(), *EXTRA_WIDTH.end()) } else { 0.0 };
        self.places.retain(|p| p.x.is_finite() && p.y.is_finite() && !p.screen.is_empty());
        self.places.iter_mut().for_each(|p| (p.x, p.y) = (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)));
        self.hide_apps.retain(|a| !a.trim().is_empty());
        self.favorites.retain(|p| p.is_absolute());
        unique(&mut self.places, LIST_MAX);
        unique(&mut self.hide_apps, LIST_MAX);
        unique(&mut self.home_buttons, Quick::ALL.len());
        unique(&mut self.favorites, FAVORITES_MAX);
        self.tools.tidy();
    }
    /// ¿Se ve la hora en reposo? También cuando no se eligió nada: la isla no puede quedar vacía.
    pub fn shows_time(&self) -> bool {
        self.rest_time || !(self.rest_date || self.rest_battery || (self.weather_in_clock && self.place.is_some()))
    }
    /// Dónde la dejó el usuario en ese monitor.
    pub fn spot(&self, screen: &str) -> Option<(f32, f32)> {
        self.places.iter().find(|p| p.screen == screen).map(|p| (p.x, p.y))
    }
    /// None = de vuelta al centro.
    pub fn set_spot(&mut self, screen: &str, at: Option<(f32, f32)>) {
        self.places.retain(|p| p.screen != screen);
        if let Some((x, y)) = at {
            // El más reciente primero: si se llena, se olvida el monitor que hace más que no se usa.
            self.places.insert(0, Spot { screen: screen.to_owned(), x, y });
            self.places.truncate(LIST_MAX);
        }
    }
    /// Sin repetidos, sin lo que va siempre y sin pasar de lo que cabe.
    pub fn set_bar(&mut self, bar: Vec<Tab>) {
        self.bar.clear();
        for t in bar {
            if !matches!(t, Tab::Home | Tab::Settings) && !self.bar.contains(&t) && self.bar.len() < BAR_MAX {
                self.bar.push(t);
            }
        }
    }
    /// (lo que se pudo leer, si se entendió completo)
    fn parse(bytes: &[u8]) -> (Self, bool) {
        fn take<T: DeserializeOwned>(v: &mut Map<String, Value>, key: &str, to: &mut T, whole: &mut bool) {
            if let Some(v) = v.remove(key) {
                match serde_json::from_value(v) {
                    Ok(v) => *to = v,
                    Err(_) => *whole = false,
                }
            }
        }
        /// Un elemento roto no se lleva a los demás de su lista.
        fn list<T: DeserializeOwned>(v: &mut Map<String, Value>, key: &str, to: &mut Vec<T>, whole: &mut bool) {
            let mut all = None::<Vec<Value>>;
            take(v, key, &mut all, whole);
            let Some(all) = all else { return };
            to.clear();
            for t in all {
                match serde_json::from_value(t) {
                    Ok(t) => to.push(t),
                    Err(_) => *whole = false,
                }
            }
        }
        let (mut c, mut whole) = (Self::default(), true);
        let Ok(Value::Object(mut v)) = serde_json::from_slice(bytes) else { return (Self::unsure(), false) };
        take(&mut v, "theme", &mut c.theme, &mut whole);
        take(&mut v, "open_on_hover", &mut c.open_on_hover, &mut whole);
        take(&mut v, "hide_in_fullscreen", &mut c.hide_in_fullscreen, &mut whole);
        take(&mut v, "clock_24h", &mut c.clock_24h, &mut whole);
        take(&mut v, "top_margin", &mut c.top_margin, &mut whole);
        let mut history = None::<bool>;
        let known = v.contains_key("clipboard_history");
        take(&mut v, "clipboard_history", &mut history, &mut whole);
        c.clipboard_history = history.unwrap_or(!known);
        list(&mut v, "todos", &mut c.todos, &mut whole);
        let mut bar = None::<Vec<Value>>;
        take(&mut v, "bar", &mut bar, &mut whole);
        if let Some(bar) = bar {
            // Una sección que esta versión no conoce no es un daño: se omite.
            c.bar = bar.into_iter().filter_map(|t| serde_json::from_value(t).ok()).collect();
        }
        // Ante la duda, sin red.
        let mut offline = None::<bool>;
        let known = v.contains_key("offline");
        take(&mut v, "offline", &mut offline, &mut whole);
        c.offline = offline.unwrap_or(known);
        take(&mut v, "place", &mut c.place, &mut whole);
        take(&mut v, "units", &mut c.units, &mut whole);
        take(&mut v, "weather_in_clock", &mut c.weather_in_clock, &mut whole);
        take(&mut v, "search_engine", &mut c.search_engine, &mut whole);
        take(&mut v, "notifications", &mut c.notifications, &mut whole);
        take(&mut v, "notifications_content", &mut c.notifications_content, &mut whole);
        take(&mut v, "fps_corner", &mut c.fps_corner, &mut whole);
        take(&mut v, "welcomed", &mut c.welcomed, &mut whole);
        take(&mut v, "open_delay", &mut c.open_delay, &mut whole);
        take(&mut v, "size", &mut c.size, &mut whole);
        take(&mut v, "rest_opacity", &mut c.rest_opacity, &mut whole);
        take(&mut v, "shadow", &mut c.shadow, &mut whole);
        take(&mut v, "clock_seconds", &mut c.clock_seconds, &mut whole);
        take(&mut v, "rest_time", &mut c.rest_time, &mut whole);
        take(&mut v, "rest_date", &mut c.rest_date, &mut whole);
        take(&mut v, "rest_battery", &mut c.rest_battery, &mut whole);
        take(&mut v, "extra_width", &mut c.extra_width, &mut whole);
        take(&mut v, "locked", &mut c.locked, &mut whole);
        take(&mut v, "tucked", &mut c.tucked, &mut whole);
        list(&mut v, "places", &mut c.places, &mut whole);
        take(&mut v, "screen", &mut c.screen, &mut whole);
        take(&mut v, "follow_mouse", &mut c.follow_mouse, &mut whole);
        take(&mut v, "give_way", &mut c.give_way, &mut whole);
        list(&mut v, "hide_apps", &mut c.hide_apps, &mut whole);
        // Ante la duda, que no salga en las capturas.
        let mut hidden = None::<bool>;
        let known = v.contains_key("hide_in_capture");
        take(&mut v, "hide_in_capture", &mut hidden, &mut whole);
        c.hide_in_capture = hidden.unwrap_or(known);
        let mut keys = None::<Map<String, Value>>;
        take(&mut v, "shortcuts", &mut keys, &mut whole);
        if let Some((k, all)) = keys.map(|k| Shortcuts::read(&k)) {
            c.shortcuts = k;
            whole &= all;
        }
        let mut buttons = None::<Vec<Value>>;
        take(&mut v, "home_buttons", &mut buttons, &mut whole);
        if let Some(b) = buttons {
            // Como en la barra: uno que esta versión no conoce no es un daño.
            c.home_buttons = b.into_iter().filter_map(|t| serde_json::from_value(t).ok()).collect();
        }
        list(&mut v, "favorites", &mut c.favorites, &mut whole);
        let mut tools = None::<Map<String, Value>>;
        take(&mut v, "tools", &mut tools, &mut whole);
        if let Some((t, all)) = tools.map(Tools::read) {
            c.tools = t;
            whole &= all;
        }
        let mut modules = None::<Map<String, Value>>;
        take(&mut v, "modules", &mut modules, &mut whole);
        if let Some((m, all)) = modules.map(|m| Modules::read(&m)) {
            c.modules = m;
            whole &= all;
        }
        let mut style = None::<Map<String, Value>>;
        take(&mut v, "style", &mut style, &mut whole);
        if let Some((s, all)) = style.map(crate::Style::read) {
            c.style = s;
            whole &= all;
        }
        (c, whole)
    }
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&data_dir().join("config.json"))
    }
    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if UNREAD.load(Relaxed) {
            if path.exists() {
                files::back_up(path)?;
            }
            UNREAD.store(false, Relaxed);
        }
        files::write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

/// El archivo existe pero no se pudo leer ni copiar: guardar encima perdería lo que tenga.
static UNREAD: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Chord, Shortcut};
    #[test]
    fn una_configuracion_danada_no_se_pierde() {
        let dir = std::env::temp_dir().join(format!("islet-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (f, bak) = (dir.join("config.json"), dir.join("config.json.bak"));
        assert_eq!(Config::load_from(&f), Config::default());
        // Sin `..`: un campo nuevo no compila aquí hasta añadirlo también a `parse`.
        let mine = Config { theme: Theme::Moss, open_on_hover: false, hide_in_fullscreen: false, clipboard_history: false, clock_24h: false, top_margin: 3.0, todos: vec![Todo { text: "pan".into(), done: false }],
            bar: vec![Tab::Agents, Tab::Media], offline: true, place: Some(Place { name: "Tokio".into(), region: String::new(), country: "Japón".into(), lat: 35.7, lon: 139.7 }), units: Units::Fahrenheit,
            weather_in_clock: false, search_engine: "bing".into(), notifications: true, notifications_content: true, fps_corner: Corner::Right, welcomed: true,
            open_delay: 450, size: 120, rest_opacity: 60, shadow: false, clock_seconds: true, rest_time: false, rest_date: false, rest_battery: true, extra_width: 44.0,
            locked: true, tucked: true, places: vec![Spot { screen: "DEL-1".into(), x: 0.25, y: 0.5 }], screen: "DEL-1".into(), follow_mouse: true, give_way: false,
            hide_apps: vec!["juego.exe".into(), r"D:\Juegos".into()], hide_in_capture: true,
            shortcuts: { let mut s = Shortcuts::default(); s.set(Shortcut::Region, Chord::parse("Ctrl+Shift+F9").ok()); s.set(Shortcut::Open, None); s },
            home_buttons: vec![Quick::Mute, Quick::Region], favorites: vec![r"C:\Windows\notepad.exe".into()], tools: Tools { lyrics: true, player_volume: 20, ..Tools::default() },
            modules: Modules { jobs: false, ready: true, ..Modules::default() }, style: crate::Style { wear: crate::Wear::Own(4), buddy: false, pal: crate::Pal::Cone, widgets: false } };
        mine.save_to(&f).unwrap();
        assert_eq!(Config::load_from(&f), mine);
        let good = std::fs::read(&f).unwrap();
        std::fs::write(&f, [b"\xEF\xBB\xBF".as_slice(), &good].concat()).unwrap();
        assert_eq!(Config::load_from(&f), mine, "con BOM");
        assert!(!bak.exists());
        // Un tema que no existe y un pendiente roto: lo demás se conserva y el original queda aparte.
        let odd = br#"{"theme":"neon","clipboard_history":false,"todos":[{"text":"pan","done":false},7],"clock_24h":false,"open_on_hover":false,"hide_in_fullscreen":false,"top_margin":3}"#;
        std::fs::write(&f, odd).unwrap();
        assert_eq!(Config::load_from(&f), Config { open_on_hover: false, hide_in_fullscreen: false, clipboard_history: false, clock_24h: false, top_margin: 3.0, todos: mine.todos.clone(), ..Config::default() });
        assert_eq!(std::fs::read(&bak).unwrap(), odd);
        for bad in [&good[..good.len() / 2], &vec![0u8; 300], b"", b"{\"clipboard_history\":\"no\"}"] {
            std::fs::write(&f, bad).unwrap();
            assert!(!Config::load_from(&f).clipboard_history, "ante la duda, sin historial");
            assert_eq!(std::fs::read(&bak).unwrap(), bad);
        }
        // La versión anterior no traía nada de la fase 2: se lee completa y lo nuevo queda como recién instalado.
        let old = br#"{"theme":"paper","open_on_hover":true,"hide_in_fullscreen":true,"clipboard_history":true,"clock_24h":false,"top_margin":0.0,"todos":[]}"#;
        assert_eq!(Config::parse(old), (Config { theme: Theme::Paper, clock_24h: false, top_margin: 0.0, ..Config::default() }, true));
        // Lo que decide si hay red falla hacia el lado sin red.
        assert!(Config::parse(b"{\"offline\":\"tal vez\"}").0.offline);
        assert_eq!(Config::parse(b"{\"bar\":[\"media\",\"del futuro\"]}"), (Config { bar: vec![Tab::Media], ..Config::default() }, true));
        std::fs::write(&f, br#"{"bar":["home","media","media","sound"],"place":{"name":"X","lat":900,"lon":0}}"#).unwrap();
        let c = Config::load_from(&f);
        assert_eq!((c.bar, c.place), (vec![Tab::Media, Tab::Sound], None));
        // Una versión anterior sin ese campo no es un daño.
        assert!(Config::parse(b"{\"clock_24h\":false}").0.clipboard_history);
        // Lo de la fase 3: un elemento roto no se lleva su lista, ni un campo a los demás.
        let odd = br#"{"theme":"moss","size":"grande","rest_opacity":70,"places":[{"screen":"A","x":0.1,"y":0.2},{"screen":3},{"screen":"B","x":9,"y":-4}],"hide_apps":["a.exe",7,"  ","a.exe"],
            "shortcuts":{"open":"Alt+Q","record":"Ctrl+C"},"home_buttons":["mic","del futuro","mic","tuck"],"favorites":["C:\\\\x.exe","relativo.exe",null],"tools":{"radio":"si","chats":true},"extra_width":9999,"hide_in_capture":"si"}"#;
        let (_, whole) = Config::parse(odd);
        assert!(!whole);
        std::fs::write(&f, odd).unwrap();
        let c = Config::load_from(&f);
        assert_eq!((c.theme, c.size, c.rest_opacity, c.extra_width, c.hide_in_capture), (Theme::Moss, 100, 70, 320.0, true));
        assert_eq!((c.spot("A"), c.spot("B"), c.places.len()), (Some((0.1, 0.2)), Some((1.0, 0.0)), 2));
        assert_eq!((c.hide_apps, c.home_buttons, c.favorites), (vec!["a.exe".to_owned()], vec![Quick::Mic, Quick::Tuck], vec![PathBuf::from(r"C:\x.exe")]));
        assert_eq!(c.tools, Tools { chats: true, ..Tools::default() });
        assert_eq!((c.shortcuts.get(Shortcut::Open), c.shortcuts.get(Shortcut::Record)), (Chord::parse("Alt+Q").ok(), None));
        assert_eq!(std::fs::read(&bak).unwrap(), odd);
        // El tamaño al revés o fuera de rango se acota.
        std::fs::write(&f, br#"{"size":255,"rest_opacity":0,"open_delay":60000}"#).unwrap();
        let c = Config::load_from(&f);
        assert_eq!((c.size, c.rest_opacity, c.open_delay), (130, 30, 800));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "sin temporales");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// `pruebas/config-anterior.json` lo escribió la versión anterior tal cual, con casi todo cambiado por el usuario.
    #[test]
    fn el_archivo_de_la_version_anterior_se_conserva_entero() {
        let (c, whole) = Config::parse(include_bytes!("../pruebas/config-anterior.json"));
        assert!(whole);
        let todo = |t: &str, done| Todo { text: t.into(), done };
        let want = Config { theme: Theme::Aurora, top_margin: 0.0, todos: vec![todo("Comprar pan", false), todo("Llamar", true)], bar: vec![Tab::Media, Tab::Weather, Tab::Timers, Tab::Clipboard],
            place: Some(Place { name: "Mérida".into(), region: "Yucatán".into(), country: "México".into(), lat: 20.97537, lon: -89.61696 }), units: Units::Fahrenheit, search_engine: "google".into(), notifications: true,
            notifications_content: true, fps_corner: Corner::Right, welcomed: true, open_delay: 250, size: 110, rest_battery: true, extra_width: 24.0, places: vec![Spot { screen: "DEL-1".into(), x: 0.5, y: 0.0 }],
            hide_apps: vec!["juego.exe".into()], home_buttons: vec![Quick::Region, Quick::Picker, Quick::Record], favorites: vec![r"C:\Windows\notepad.exe".into()], ..Config::default() };
        assert_eq!(c, want);
        // Lo nuevo que usa internet o el micrófono no se enciende solo por actualizar.
        assert_eq!(c.tools, Tools::default());
        assert_eq!(Config::parse(&serde_json::to_vec(&c).unwrap()), (want, true), "y se vuelve a guardar igual");
    }
    #[test]
    fn un_sitio_por_monitor() {
        let mut c = Config::default();
        c.set_spot("A", Some((0.2, 0.3)));
        c.set_spot("B", Some((0.5, 1.0)));
        c.set_spot("A", Some((0.9, 0.0)));
        assert_eq!((c.spot("A"), c.spot("B"), c.places.len()), (Some((0.9, 0.0)), Some((0.5, 1.0)), 2));
        c.set_spot("A", None);
        assert_eq!((c.spot("A"), c.places.len()), (None, 1));
    }
}
