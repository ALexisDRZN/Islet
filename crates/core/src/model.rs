//! Lo que los servicios informan (Event), lo que la interfaz pide (Action) y la foto del momento (State).
use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant, SystemTime}};

/// Imagen BGRA de 8 bits con alfa premultiplicado, filas de `width * 4` bytes sin relleno.
#[derive(Clone, PartialEq)]
pub struct Pixels { pub width: u32, pub height: u32, pub data: Vec<u8> }
impl std::fmt::Debug for Pixels { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Pixels({}x{})", self.width, self.height) } }

/// Lo que el reproductor dice a Windows que está tocando. Muchos no lo dicen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaKind { #[default] Unknown, Music, Video, Image }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaState {
    pub kind: MediaKind,
    pub title: String, pub artist: String, pub app: String,
    pub art: Option<Arc<Pixels>>,
    /// Color dominante de la portada (r, g, b) 0..1, ya aclarado para leerse sobre negro.
    pub accent: Option<[f32; 3]>,
    pub playing: bool,
    pub position: Duration, pub duration: Duration,
    /// Momento en que `position` era cierta; la interfaz la adelanta mientras `playing`.
    pub sampled_at: Option<Instant>,
    pub can_seek: bool, pub can_next: bool, pub can_previous: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDevice { pub id: String, pub name: String, pub is_default: bool }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub volume: f32, pub muted: bool,
    pub mic_present: bool, pub mic_muted: bool, pub mic_volume: f32,
    /// Alguna aplicación tiene el micrófono abierto.
    pub mic_in_use: bool,
    pub outputs: Vec<AudioDevice>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemStats {
    /// 0..1. GPU es None si Windows no la informa, o mientras `gpu_waits`: todavía no se le ha preguntado.
    pub cpu: f32, pub gpu: Option<f32>, pub memory: f32, pub gpu_waits: bool,
    pub memory_used_gb: f32, pub memory_total_gb: f32,
    /// Bytes por segundo.
    pub net_down: f64, pub net_up: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Battery { pub percent: u8, pub charging: bool, pub minutes_left: Option<u32> }

#[derive(Clone, Debug, PartialEq)]
pub enum ClipContent { Text(String), Link(String), Files(Vec<PathBuf>), Image(Arc<Pixels>) }
#[derive(Clone, Debug, PartialEq)]
pub struct ClipItem { pub id: u64, pub content: ClipContent, pub at: SystemTime, pub pinned: bool }
#[derive(Clone, Debug, PartialEq)]
pub struct ShelfItem { pub id: u64, pub path: PathBuf, pub name: String, pub is_dir: bool, pub icon: Option<Arc<Pixels>> }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder { pub id: u64, pub text: String, /// Segundos desde 1970 (UTC).
    pub due: u64, /// Cuenta regresiva en vez de recordatorio.
    pub is_timer: bool, pub total_secs: u64, pub fired: bool }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus { Working, Needs, Done }
/// Aviso que un agente de programación deja en %LOCALAPPDATA%\Islet\agents\<id>.json
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent { pub id: String, pub title: String, #[serde(default)] pub detail: String, #[serde(default)] pub project: String, pub status: AgentStatus, /// Segundos desde 1970 (UTC).
    #[serde(default)] pub updated: u64 }

#[derive(Clone, Debug)]
pub enum Event {
    Media(Option<MediaState>), Audio(AudioState), Stats(SystemStats), Battery(Option<Battery>),
    Clipboard(Vec<ClipItem>), Shelf(Vec<ShelfItem>), Reminders(Vec<Reminder>), ReminderFired(Reminder), Agents(Vec<Agent>),
}
/// Los servicios corren en sus hilos y llaman esto; la app lo encola y despierta la ventana. No debe bloquear.
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    // islet-media
    PlayPause, Next, Previous, Seek(Duration),
    SetVolume(f32), ToggleMute, ToggleMic, SetOutput(String),
    // islet-system
    CopyClip(u64), PinClip(u64), RemoveClip(u64), ClearClips, SetClipboardHistory(bool),
    AddFiles(Vec<PathBuf>), OpenShelf(u64), RevealShelf(u64), RemoveShelf(u64), ClearShelf,
    AddTimer { secs: u64, text: String }, AddReminder { due: u64, text: String }, Snooze { id: u64, secs: u64 }, RemoveReminder(u64),
    DismissAgent(String), ClearAgents,
    // app
    Go(Tab), Close, Snip, SetConfig(Box<Config>), OpenConfigFolder, Quit,
    /// Esconder la isla en su tira, o sacarla.
    Tuck(bool),
    // Enganches: `app` los recibe de atajos y botones y todavía no tienen quien los cumpla.
    CommandBar, Record, PickColor, ReadText,
}
/// Secciones de la isla. Se guardan por nombre en la configuración (`Config::bar`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab { #[default] Home, Media, Convert, Shelf, Clipboard, Web, Notifications, Stats, Timers, Weather, Sound, Agents, Settings, Capture, Translate, Chats, Control, Notes, Calendar, Widgets }
impl Tab {
    pub const ALL: [Tab; 20] = [Tab::Home, Tab::Media, Tab::Convert, Tab::Shelf, Tab::Clipboard, Tab::Web, Tab::Notifications, Tab::Stats, Tab::Timers, Tab::Weather, Tab::Sound, Tab::Agents, Tab::Settings, Tab::Capture, Tab::Translate, Tab::Chats, Tab::Control, Tab::Notes, Tab::Calendar, Tab::Widgets];
}

/// Ciudad elegida por el usuario para el clima. Datos puros: el servicio vive en `islet-weather`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    #[serde(default)] pub region: String,
    #[serde(default)] pub country: String,
    /// Grados, ya redondeados a 0.1° (unos 11 km).
    pub lat: f64, pub lon: f64,
}
impl Place {
    /// "Madrid, Comunidad de Madrid, España"; omite lo vacío y lo repetido.
    pub fn label(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for p in [&self.name, &self.region, &self.country] { if !p.is_empty() && !parts.contains(&p.as_str()) { parts.push(p); } }
        parts.join(", ")
    }
    pub fn is_valid(&self) -> bool { self.lat.is_finite() && self.lon.is_finite() && self.lat.abs() <= 90.0 && self.lon.abs() <= 180.0 }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Units { #[default] Celsius, Fahrenheit }
impl Units {
    pub fn temp(self, celsius: f32) -> f32 { match self { Units::Celsius => celsius, Units::Fahrenheit => celsius * 1.8 + 32.0 } }
    /// "21°" (sin letra, para la isla compacta). Nunca "-0°".
    pub fn short(self, celsius: f32) -> String { format!("{}°", self.temp(celsius).round() as i32) }
    /// "21 °C" / "70 °F".
    pub fn long(self, celsius: f32) -> String { format!("{} {}", self.temp(celsius).round() as i32, if self == Units::Celsius { "°C" } else { "°F" }) }
    /// "12 km/h", o "7 mph" con Fahrenheit.
    pub fn wind(self, kmh: f32) -> String {
        match self { Units::Celsius => format!("{} km/h", kmh.round() as i32), Units::Fahrenheit => format!("{} mph", (kmh * 0.621_371).round() as i32) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub config: Config,
    pub media: Option<MediaState>, pub audio: AudioState, pub stats: SystemStats,
    /// Últimas 60 muestras, la más nueva al final.
    pub stats_history: Vec<SystemStats>,
    pub battery: Option<Battery>, pub clips: Vec<ClipItem>, pub shelf: Vec<ShelfItem>, pub reminders: Vec<Reminder>, pub agents: Vec<Agent>,
}
