//! Lo que la app aporta (`Data`), lo que el crate pide (`Action`) y qué widgets hay.
use islet_core::{Battery, MediaState, Pixels, SystemStats, Units};
use islet_gfx::Icon;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Clock, Weather, Music, System, Note, Todo, Countdown, Month, Moon, Photos, Calculator, Stopwatch, Water, Breathe, Battery, Mixer, Apps }
impl Kind {
    pub const ALL: [Kind; 17] = [
        Kind::Clock, Kind::Weather, Kind::Music, Kind::System, Kind::Note, Kind::Todo, Kind::Countdown, Kind::Month, Kind::Moon, Kind::Photos, Kind::Calculator, Kind::Stopwatch,
        Kind::Water, Kind::Breathe, Kind::Battery, Kind::Mixer, Kind::Apps,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Clock => "Reloj",
            Kind::Weather => "Clima",
            Kind::Music => "Música",
            Kind::System => "Sistema",
            Kind::Note => "Nota",
            Kind::Todo => "Pendientes",
            Kind::Countdown => "Cuenta atrás",
            Kind::Month => "Mes",
            Kind::Moon => "Luna",
            Kind::Photos => "Fotos",
            Kind::Calculator => "Calculadora",
            Kind::Stopwatch => "Cronómetro",
            Kind::Water => "Agua",
            Kind::Breathe => "Respiración",
            Kind::Battery => "Batería",
            Kind::Mixer => "Volumen",
            Kind::Apps => "Programas",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Kind::Clock | Kind::Stopwatch => Icon::Timer,
            Kind::Weather => Icon::Cloud,
            Kind::Music => Icon::Music,
            Kind::System => Icon::Chart,
            Kind::Note => Icon::Text,
            Kind::Todo => Icon::Check,
            Kind::Countdown | Kind::Month => Icon::Calendar,
            Kind::Moon => Icon::Moon,
            Kind::Photos => Icon::Image,
            Kind::Calculator => Icon::Plus,
            Kind::Water => Icon::Drop,
            Kind::Breathe => Icon::Wind,
            Kind::Battery => Icon::Battery,
            Kind::Mixer => Icon::Speaker,
            Kind::Apps => Icon::Pointer,
        }
    }
    /// ¿Lo que muestra este widget es distinto entre `a` y `b`?
    pub(crate) fn changed(self, a: &Data, b: &Data) -> bool {
        match self {
            Kind::Clock => a.h24 != b.h24,
            Kind::Weather => a.weather != b.weather || a.units != b.units || a.h24 != b.h24,
            Kind::Music => a.media != b.media,
            Kind::System => a.stats != b.stats,
            Kind::Note => a.notes != b.notes,
            Kind::Todo => a.todos != b.todos,
            Kind::Month => a.events != b.events || a.h24 != b.h24,
            Kind::Stopwatch => a.stopwatch != b.stopwatch,
            Kind::Battery => a.battery != b.battery || a.devices != b.devices,
            Kind::Mixer => a.channels != b.channels,
            Kind::Apps => a.apps != b.apps,
            Kind::Countdown | Kind::Moon | Kind::Photos | Kind::Calculator | Kind::Water | Kind::Breathe => false,
        }
    }
}

/// S: 2x2 celdas, M: 4x2, L: 4x4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Size { #[default] S, M, L }
impl Size {
    pub const ALL: [Size; 3] = [Size::S, Size::M, Size::L];
    pub fn cells(self) -> (i32, i32) {
        match self {
            Size::S => (2, 2),
            Size::M => (4, 2),
            Size::L => (4, 4),
        }
    }
    /// Ancho y alto en píxeles lógicos.
    pub fn px(self) -> (f32, f32) {
        let (w, h) = self.cells();
        (crate::grid::span(w), crate::grid::span(h))
    }
}

/// Todo lo que los widgets enseñan y no saben averiguar solos. Lo vacío se dibuja con una frase útil.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub h24: bool,
    pub units: Units,
    pub media: Option<MediaState>,
    pub weather: Option<Weather>,
    /// Hasta 60 muestras, la más nueva al final.
    pub stats: Vec<SystemStats>,
    pub battery: Option<Battery>,
    /// Audífonos, ratón y demás aparatos con batería propia.
    pub devices: Vec<Device>,
    pub notes: Vec<Note>,
    /// Las últimas creadas con `SaveNote`: su `draft` y el id que les tocó.
    pub made: Vec<(u64, u64)>,
    pub todos: Vec<Todo>,
    /// Lo próximo del calendario, en orden.
    pub events: Vec<Event>,
    pub stopwatch: Stopwatch,
    /// Programas que tienen sonido ahora.
    pub channels: Vec<Channel>,
    /// Favoritos, en orden.
    pub apps: Vec<App>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sky { #[default] Unknown, Clear, MostlyClear, PartlyCloudy, Cloudy, Fog, Drizzle, Rain, HeavyRain, Snow, Storm }
/// Temperaturas en °C; se muestran en `Data::units`. Las horas son las de la ciudad.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub place: String,
    pub temp: f32,
    pub feels: Option<f32>,
    pub sky: Sky,
    pub is_day: bool,
    /// "Parcialmente nublado"
    pub text: String,
    pub high: Option<f32>,
    pub low: Option<f32>,
    pub humidity: Option<u8>,
    /// km/h
    pub wind: Option<f32>,
    pub hours: Vec<Hour>,
    /// Desde mañana.
    pub days: Vec<Day>,
    /// Datos viejos: se dibujan apagados.
    pub stale: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hour { pub hour: u8, pub temp: f32, pub sky: Sky, pub is_day: bool, pub rain: Option<u8> }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day { /// "Mié"
    pub name: String, pub high: f32, pub low: f32, pub sky: Sky, pub rain: Option<u8> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device { pub name: String, pub percent: u8, pub charging: bool }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note { pub id: u64, pub text: String }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Todo { pub id: u64, pub text: String, pub done: bool }
/// Segundos desde 1970 (UTC).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event { pub title: String, pub start: u64, pub all_day: bool }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel { pub id: String, pub name: String, pub icon: Option<Arc<Pixels>>, pub volume: f32, pub muted: bool }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App { pub id: String, pub name: String, pub icon: Option<Arc<Pixels>> }
/// `since`: desde cuándo corre la tanda actual; `elapsed`: lo acumulado antes de ella.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stopwatch {
    pub since: Option<Instant>,
    pub elapsed: Duration,
    /// Duración de cada vuelta, la más nueva al final.
    pub laps: Vec<Duration>,
}
impl Stopwatch {
    pub fn total(&self, now: Instant) -> Duration {
        self.elapsed + self.since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }
}

/// Lo que el usuario pidió desde un widget. Llega desde el hilo de los widgets; no debe bloquear.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    PlayPause,
    Next,
    Previous,
    /// Clic en la portada, el cielo, la gráfica...: abrir esa sección en la isla.
    Open(Kind),
    /// `None`: nota nueva; la app le pone id y lo dice en `Data::made`. Si `draft` se repite, es la misma nota.
    SaveNote { id: Option<u64>, draft: u64, text: String },
    /// Demasiado larga para escribirla en el widget.
    OpenNote(u64),
    AddTodo(String),
    ToggleTodo(u64),
    RemoveTodo(u64),
    StartStop,
    Lap,
    ResetStopwatch,
    SetVolume { channel: String, volume: f32 },
    ToggleMute(String),
    Launch(String),
    /// Empezó o terminó el modo edición.
    Editing(bool),
    /// Tipos que ahora mismo se ven. Con la lista vacía (tapados, bloqueada, pantalla apagada) nadie mira: se puede dejar de medir.
    Visible(Vec<Kind>),
    /// Cuáles hay puestos, al arrancar y en cada cambio.
    Placed(Vec<Kind>),
    /// Algo no se pudo hacer; texto para enseñar.
    Failed(String),
}
