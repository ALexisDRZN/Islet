//! Letras sincronizadas de LRCLIB (lrclib.net): abierto, sin cuenta ni clave.
//!
//! ```no_run
//! use islet_online::lyrics::{Finder, Track};
//! let finder = Finder::start(std::sync::Arc::new(|found| { let _ = found; }))?;
//! finder.set_track(Some(Track { title: "Título".into(), artist: "Artista".into(), duration: std::time::Duration::from_secs(200), app: "Spotify".into(), kind: Default::default() }));
//! # Ok::<(), std::io::Error>(())
//! ```
mod cache;
mod clean;
mod lrc;

use crate::{
    problem::{clean as tidy, fold, guarded, https, Problem, Transport},
    worker::{Turn, Worker},
};
use cache::Cache;
use islet_core::MediaKind;
use islet_net::{encode, Fail, NetError};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

pub const PRIVACY: &str = "Cuando suena una canción que no está guardada, Islet envía su título, artista y duración a lrclib.net para buscar la letra. \
Como en toda conexión, ese sitio ve tu dirección IP. La letra se guarda en esta PC para no volver a pedirla.";
/// Para el ajuste aparte de los navegadores.
pub const PRIVACY_BROWSERS: &str = "Si también lo permites para los navegadores, incluido el de Islet y sus chats, el título y el canal de los videos que veas se enviarán a lrclib.net aunque no sean música.";

const HOST: &str = "lrclib.net";
/// Fuera de esto casi nunca es una canción: no se pregunta.
const SONG: std::ops::RangeInclusive<Duration> = Duration::from_secs(40)..=Duration::from_secs(900);
/// Margen de duración: la misma grabación en otro servicio varía un par de segundos.
const TOLERANCE: f64 = 2.5;

/// La canción que suena, tal como la informa Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub duration: Duration,
    /// Programa que la toca. No se envía: solo sirve para dejar fuera lo que no es un reproductor de música.
    pub app: String,
    /// Tampoco se envía.
    pub kind: MediaKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: Duration,
    /// Vacío en las pausas.
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    /// `false`: texto corrido, sin tiempos.
    pub synced: bool,
    /// El catálogo dice que no tiene letra.
    pub instrumental: bool,
}
impl Lyrics {
    /// Renglón que se canta en `position`; `None` antes del primero o si no hay tiempos.
    pub fn line_at(&self, position: Duration) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines.partition_point(|l| l.at <= position).checked_sub(1)
    }
    /// Cuándo cambia de renglón: así la interfaz despierta una vez por renglón, sin sondear.
    pub fn next_change(&self, position: Duration) -> Option<Duration> {
        self.lines.get(self.lines.partition_point(|l| l.at <= position)).filter(|_| self.synced).map(|l| l.at)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Found(Arc<Lyrics>),
    NotFound,
    /// Nada dice que sea una canción, o viene de un navegador sin permiso: no se preguntó a nadie.
    Skipped,
    Failed(Problem),
}
/// Respuesta para una canción; compararla con la que suena ahora.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub track: Track,
    pub outcome: Outcome,
}

type Callback = Arc<dyn Fn(Found) + Send + Sync>;
#[derive(Clone)]
struct Job {
    track: Track,
    browsers: bool,
}
/// Mientras exista, busca la letra de la canción que se le diga. El callback llega desde otro hilo: encolar y volver.
pub struct Finder {
    worker: Worker<Job>,
    browsers: std::sync::atomic::AtomicBool,
    cache: Cache,
}
impl Finder {
    pub fn start(callback: Arc<dyn Fn(Found) + Send + Sync>) -> std::io::Result<Self> {
        // Una búsqueda trae hasta 20 letras completas.
        Self::start_with(callback, https(3 << 20), islet_core::config::data_dir().join("letras"), Duration::from_millis(700))
    }
    fn start_with(callback: Callback, net: Transport, folder: PathBuf, settle: Duration) -> std::io::Result<Self> {
        let cache = Cache::new(folder);
        let mut search = Search { net, cache: cache.clone(), settle, quiet: None, failures: 0, last: None };
        let worker = Worker::spawn("islet-letras", move |job: &Job, turn| search.run(job, turn, &callback))?;
        Ok(Self { worker, browsers: false.into(), cache })
    }
    /// Permite preguntar por lo que suena en un navegador. Apagado al empezar.
    pub fn set_browsers(&self, allowed: bool) {
        self.browsers.store(allowed, std::sync::atomic::Ordering::SeqCst);
    }
    /// `None`: ya no suena nada.
    pub fn set_track(&self, track: Option<Track>) {
        let browsers = self.browsers.load(std::sync::atomic::Ordering::SeqCst);
        self.worker.set(track.map(|track| Job { track, browsers }));
    }
    /// Borra las letras guardadas en la PC.
    pub fn clear_cache(&self) {
        self.cache.clear();
    }
}

pub fn is_browser(app: &str) -> bool {
    let a = app.to_lowercase();
    ["chrome", "chromium", "edge", "firefox", "mozilla", "opera", "brave", "vivaldi", "safari", "navegador", "browser", "arc", "zen", "waterfox", "librewolf"]
        .iter()
        .any(|b| a.split(|c: char| !c.is_alphanumeric()).any(|w| w == *b || w == format!("ms{b}")))
        // El navegador de Islet y sus chats suenan a nombre de Islet; su reproductor de música se anuncia como `OWN_PLAYER`.
        || matches!(&*a, "islet" | "msedgewebview2" | "webview2" | "microsoft edge webview2")
        // Firefox se identifica con un número y `islet-media` lo llama así.
        || a == "reproductor"
}

/// El reproductor de música de Islet, para `Track::app`.
pub const OWN_PLAYER: &str = "Música de Islet";
/// Reproductores que solo tocan música, para cuando no dicen a Windows qué es lo que suena.
fn is_music_player(app: &str) -> bool {
    let a = app.to_lowercase();
    let words = ["spotify", "itunes", "tidal", "deezer", "qobuz", "foobar2000", "aimp", "musicbee", "winamp", "mediamonkey", "cider", "dopamine", "strawberry", "clementine", "zunemusic", "applemusic"];
    a == OWN_PLAYER.to_lowercase() || ["apple music", "amazon music", "youtube music"].contains(&&*a) || a.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w))
}
/// ¿Se puede preguntar por esto? El título viaja a otro servidor: ante la duda, no.
fn may_ask(t: &Track, browsers: bool) -> bool {
    let music = match t.kind {
        _ if is_browser(&t.app) => browsers,
        MediaKind::Music => true,
        MediaKind::Unknown => is_music_player(&t.app),
        MediaKind::Video | MediaKind::Image => false,
    };
    music && SONG.contains(&t.duration) && !clean::is_private(&t.title) && !clean::is_private(&t.artist)
}

struct Search {
    net: Transport,
    cache: Cache,
    settle: Duration,
    /// El servicio pidió esperar.
    quiet: Option<Instant>,
    failures: u32,
    last: Option<Track>,
}
impl Search {
    fn run(&mut self, job: &Job, turn: &Turn, callback: &Callback) -> Option<Duration> {
        let send = |outcome| callback(Found { track: job.track.clone(), outcome });
        if self.last.as_ref() != Some(&job.track) {
            (self.last, self.failures) = (Some(job.track.clone()), 0);
        }
        let browser = is_browser(&job.track.app);
        let song = clean::song(&job.track.title, &job.track.artist, browser);
        let seconds = job.track.duration.as_secs_f64().round() as u32;
        if song.title.is_empty() || song.artist.is_empty() || !may_ask(&job.track, job.browsers) {
            send(Outcome::Skipped);
            return None;
        }
        let key = format!("{}\n{}\n{}", fold(&song.artist), fold(&song.title), seconds / 3);
        if let Some(saved) = self.cache.get(&key) {
            send(saved.map_or(Outcome::NotFound, |l| Outcome::Found(Arc::new(l))));
            return None;
        }
        if let Some(left) = self.quiet.and_then(|q| q.checked_duration_since(Instant::now())) {
            send(Outcome::Failed(Problem::Busy));
            return Some(left);
        }
        // Al saltar canciones rápido, solo se pregunta por la que se queda.
        if !turn.sleep(self.settle) {
            return None;
        }
        match guarded(|| self.ask(&song, seconds, turn)).unwrap_or(Err(NetError::BadResponse.into())) {
            Ok(found) => {
                self.cache.put(&key, found.as_ref());
                send(found.map_or(Outcome::NotFound, |l| Outcome::Found(Arc::new(l))));
                None
            }
            Err(Fail::Cancelled) => None,
            Err(Fail::Error(e)) => {
                send(Outcome::Failed(e.into()));
                self.failures += 1;
                match e {
                    NetError::Offline => None,
                    NetError::RateLimited => {
                        self.quiet = Some(Instant::now() + Duration::from_secs(300));
                        Some(Duration::from_secs(300))
                    }
                    _ => (self.failures < 4).then(|| Duration::from_secs(20 << self.failures)),
                }
            }
        }
    }

    /// De lo exacto a lo amplio; se para en cuanto algo sirve.
    fn ask(&self, song: &clean::Song, seconds: u32, turn: &Turn) -> Result<Option<Lyrics>, Fail> {
        let (title, artist, main) = (encode(&song.title), encode(&song.artist), song.main_artist());
        let get = |path: &str| (self.net)(HOST, path, &|| turn.cancelled());
        match get(&format!("/api/get?track_name={title}&artist_name={artist}&duration={seconds}")) {
            Ok(b) => {
                let r: Record = serde_json::from_slice(&b).map_err(|_| NetError::BadResponse)?;
                if let Some(l) = r.lyrics() {
                    return Ok(Some(l));
                }
            }
            Err(Fail::Error(NetError::Server(404 | 400))) => {}
            Err(e) => return Err(e),
        }
        for path in [format!("/api/search?track_name={title}&artist_name={}", encode(main)), format!("/api/search?track_name={title}")] {
            // El servicio pide no encadenar peticiones sin pausa.
            if !turn.sleep(self.settle / 2) {
                return Err(Fail::Cancelled);
            }
            let all: Vec<Record> = serde_json::from_slice(&get(&path)?).map_err(|_| NetError::BadResponse)?;
            if let Some(l) = pick(&all, seconds as f64, main).and_then(Record::lyrics) {
                return Ok(Some(l));
            }
        }
        Ok(None)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}
impl Record {
    /// 3 con tiempos, 2 solo texto, 1 instrumental, 0 nada útil.
    fn rank(&self) -> u8 {
        let has = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
        if has(&self.synced_lyrics) {
            3
        } else if has(&self.plain_lyrics) {
            2
        } else {
            self.instrumental.unwrap_or(false).into()
        }
    }
    fn lyrics(&self) -> Option<Lyrics> {
        let lines = lrc::parse(self.synced_lyrics.as_deref().unwrap_or_default());
        if lines.iter().any(|l| !l.text.is_empty()) {
            return Some(Lyrics { lines, synced: true, instrumental: false });
        }
        let plain = self.plain_lyrics.as_deref().unwrap_or_default();
        let lines: Vec<_> = plain.lines().map(|l| Line { at: Duration::ZERO, text: tidy(l, lrc::MAX_TEXT) }).filter(|l| !l.text.is_empty()).take(lrc::MAX_LINES).collect();
        if !lines.is_empty() {
            return Some(Lyrics { lines, ..Default::default() });
        }
        self.instrumental.unwrap_or(false).then(|| Lyrics { instrumental: true, ..Default::default() })
    }
}
/// La de la misma duración y artista; con tiempos antes que sin ellos, y a igualdad la más parecida en duración.
fn pick<'a>(all: &'a [Record], seconds: f64, artist: &str) -> Option<&'a Record> {
    let artist = fold(artist);
    let gap = |r: &Record| (r.duration.unwrap_or(f64::MAX) - seconds).abs();
    all.iter()
        .filter(|r| {
            let a = fold(r.artist_name.as_deref().unwrap_or_default());
            r.rank() > 0 && gap(r) <= TOLERANCE && !a.is_empty() && (a.contains(&artist) || artist.contains(&a))
        })
        .min_by(|a, b| b.rank().cmp(&a.rank()).then(gap(a).total_cmp(&gap(b))))
}

#[cfg(test)]
mod tests;
