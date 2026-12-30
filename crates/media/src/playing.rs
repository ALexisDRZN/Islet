//! Canción actual con GlobalSystemMediaTransportControlsSessionManager.
use crate::clock::{to_ticks, utc_now, Clock, Raw};
use crate::worker::{earliest, take_pwstr, wait, Debounce, Link, Stop, Wakeup};
use crate::{artwork, color};
use islet_core::{Event, MediaKind, MediaState, Pixels, Sink};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::MediaPlaybackType;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as GsmtcSession, GlobalSystemMediaTransportControlsSessionManager as GsmtcManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::UI::Shell::{FOLDERID_AppsFolder, IShellItem, SHCreateItemInKnownFolder, KF_FLAG_DONT_VERIFY, SIGDN_NORMALDISPLAY};

pub enum Msg {
    Wake,
    SessionsChanged, PropertiesChanged, PlaybackChanged,
    PlayPause, Next, Previous, Seek(Duration),
}
impl Wakeup for Msg { const WAKE: Self = Msg::Wake; }

const CALL_LIMIT: Duration = Duration::from_secs(2);
/// Los navegadores cierran y abren la sesión al cambiar de video: no parpadear por eso.
const GONE_GRACE: Duration = Duration::from_millis(700);
/// Y mandan el título vacío un momento antes del bueno.
const EMPTY_GRACE: Duration = Duration::from_millis(1500);
const RETRY: Duration = Duration::from_millis(400);
const MAX_RETRIES: u32 = 4;
/// Diferencia de posición que no vale la pena redibujar.
const DRIFT: Duration = Duration::from_millis(400);

pub fn run(link: Link<Msg>, sink: Sink) {
    let mut player = Player::new(link.tx.clone(), link.stop.clone());
    let mut debounce = Debounce::new(Duration::from_millis(70), Duration::from_millis(250));
    let mut wake = Some(Instant::now());
    while !link.stop.is_set() {
        let batch = link.next_batch(earliest(debounce.due(), wake));
        let mut seek = None;
        for msg in batch {
            if link.stop.is_set() { return; }
            // Al arrastrar la barra llegan muchos saltos seguidos; solo importa el último.
            if let Msg::Seek(to) = msg { seek = Some(to); continue; }
            if matches!(msg, Msg::PlayPause | Msg::Next | Msg::Previous) {
                if let Some(to) = seek.take() { player.seek(to); }
            }
            match msg {
                Msg::PlayPause => player.play_pause(),
                Msg::Next => player.skip(true),
                Msg::Previous => player.skip(false),
                Msg::SessionsChanged => { player.dirty_session = true; debounce.touch(Instant::now()); }
                Msg::PropertiesChanged => { player.mark_properties(); debounce.touch(Instant::now()); }
                Msg::PlaybackChanged => debounce.touch(Instant::now()),
                Msg::Seek(_) | Msg::Wake => {}
            }
        }
        if let Some(to) = seek { player.seek(to); }
        let now = Instant::now();
        let ready = debounce.take(now);
        if ready || wake.is_some_and(|w| now >= w) {
            wake = player.refresh();
            if link.stop.is_set() { return; }
            if let Some(event) = player.changed(Instant::now()) { sink(Event::Media(event)); }
        }
    }
}

/// Administrador con sus avisos; al soltarlo se quitan.
struct Manager { inner: GsmtcManager, tokens: [Option<i64>; 2] }
impl Manager {
    fn connect(tx: &Sender<Msg>, stop: &Stop) -> Result<Self> {
        let inner = wait(GsmtcManager::RequestAsync()?, CALL_LIMIT, stop)?;
        let mut this = Self { inner, tokens: [None; 2] };
        let on_current = tx.clone();
        this.tokens[0] = Some(this.inner.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| { let _ = on_current.send(Msg::SessionsChanged); Ok(()) }))?);
        let on_list = tx.clone();
        this.tokens[1] = Some(this.inner.SessionsChanged(&TypedEventHandler::new(move |_, _| { let _ = on_list.send(Msg::SessionsChanged); Ok(()) }))?);
        Ok(this)
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(t) = self.tokens[0] { let _ = self.inner.RemoveCurrentSessionChanged(t); }
        if let Some(t) = self.tokens[1] { let _ = self.inner.RemoveSessionsChanged(t); }
    }
}

struct Session { inner: GsmtcSession, app_id: String, tokens: [Option<i64>; 3] }
impl Session {
    fn attach(inner: GsmtcSession, tx: &Sender<Msg>) -> Result<Self> {
        let app_id = inner.SourceAppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
        let mut this = Self { inner, app_id, tokens: [None; 3] };
        let t = tx.clone();
        this.tokens[0] = Some(this.inner.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = t.send(Msg::PropertiesChanged); Ok(()) }))?);
        let t = tx.clone();
        this.tokens[1] = Some(this.inner.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| { let _ = t.send(Msg::PlaybackChanged); Ok(()) }))?);
        let t = tx.clone();
        this.tokens[2] = Some(this.inner.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = t.send(Msg::PlaybackChanged); Ok(()) }))?);
        Ok(this)
    }
    fn timeline(&self) -> Result<Raw> {
        let t = self.inner.GetTimelineProperties()?;
        Ok(Raw { start: t.StartTime()?.duration, end: t.EndTime()?.duration, position: t.Position()?.duration, updated: t.LastUpdatedTime()?.universal_time })
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(t) = self.tokens[0] { let _ = self.inner.RemoveMediaPropertiesChanged(t); }
        if let Some(t) = self.tokens[1] { let _ = self.inner.RemovePlaybackInfoChanged(t); }
        if let Some(t) = self.tokens[2] { let _ = self.inner.RemoveTimelinePropertiesChanged(t); }
    }
}

#[derive(Clone, Default, PartialEq)]
struct Tags { title: String, artist: String }
impl Tags { fn is_empty(&self) -> bool { self.title.is_empty() && self.artist.is_empty() } }

struct Read { new_track: bool, art_ok: bool }

struct Player {
    tx: Sender<Msg>,
    stop: Stop,
    // `session` antes que `manager`: se suelta primero.
    session: Option<Session>,
    manager: Option<Manager>,
    connect_failures: u32,
    dirty_session: bool,
    dirty_properties: bool,
    retries: u32,
    /// Datos ya confirmados de la sesión actual. None hasta leerlos la primera vez.
    tags: Option<Tags>,
    app: String,
    art: Option<Arc<Pixels>>,
    accent: Option<[f32; 3]>,
    empty_since: Option<Instant>,
    gone_since: Option<Instant>,
    clock: Clock,
    playing: bool,
    kind: MediaKind,
    can: [bool; 3],
    duration: Duration,
    names: HashMap<String, String>,
    sent: Option<MediaState>,
}

impl Player {
    fn new(tx: Sender<Msg>, stop: Stop) -> Self {
        Self {
            tx, stop, session: None, manager: None, connect_failures: 0, dirty_session: true, dirty_properties: false, retries: 0,
            tags: None, app: String::new(), art: None, accent: None, empty_since: None, gone_since: None,
            clock: Clock::new(Instant::now()), playing: false, kind: MediaKind::Unknown, can: [false; 3], duration: Duration::ZERO, names: HashMap::new(), sent: None,
        }
    }

    fn mark_properties(&mut self) { self.dirty_properties = true; self.retries = 0; }

    /// Vuelve a leer lo que haya cambiado. Devuelve cuándo hay que volver aunque no llegue ningún aviso.
    fn refresh(&mut self) -> Option<Instant> {
        if self.manager.is_none() {
            match Manager::connect(&self.tx, &self.stop) {
                Ok(m) => { self.manager = Some(m); self.connect_failures = 0; self.dirty_session = true; }
                Err(_) => {
                    self.connect_failures = (self.connect_failures + 1).min(6);
                    self.lose_session();
                    let retry = Instant::now() + Duration::from_secs(1 << self.connect_failures);
                    return earliest(Some(retry), self.grace_end());
                }
            }
        }
        if self.dirty_session && !self.find_session() {
            self.manager = None;
            self.lose_session();
            return earliest(Some(Instant::now() + Duration::from_secs(2)), self.grace_end());
        }
        let mut wake = None;
        let mut new_track = false;
        if self.dirty_properties {
            let complete = match self.read_properties() {
                Ok(read) => { new_track = read.new_track; read.art_ok }
                Err(_) => false,
            };
            if complete { self.dirty_properties = false; }
            else if self.retries < MAX_RETRIES { self.retries += 1; wake = Some(Instant::now() + RETRY * self.retries); }
            else {
                self.dirty_properties = false;
                // La app no contesta: tratarla como si no diera datos, para no dejar la canción anterior.
                if self.tags.is_none() { self.empty_since.get_or_insert_with(Instant::now); }
            }
        }
        self.read_playback(new_track);
        let now = Instant::now();
        if self.clock.odd_rate() { wake = earliest(wake, Some(now + Duration::from_secs(1))); }
        wake = earliest(wake, self.grace_end());
        // Una espera ya vencida no debe hacer girar el hilo.
        wake.map(|w| w.max(now + Duration::from_millis(20)))
    }

    fn grace_end(&self) -> Option<Instant> {
        let now = Instant::now();
        earliest(self.gone_since.map(|t| t + GONE_GRACE), self.empty_since.map(|t| t + EMPTY_GRACE)).filter(|t| *t > now)
    }

    /// False si el servicio de Windows dejó de responder y hay que conectarse de nuevo.
    fn find_session(&mut self) -> bool {
        let Some(manager) = &self.manager else { return false };
        match manager.inner.GetCurrentSession() {
            Ok(found) => {
                self.dirty_session = false;
                if self.session.as_ref().is_some_and(|s| s.inner == found) { return true; }
                let Ok(session) = Session::attach(found, &self.tx) else {
                    // Se cerró mientras nos suscribíamos; vendrá otro aviso.
                    self.lose_session();
                    return true;
                };
                self.app = self.app_name(&session.app_id);
                // Sin `tags` no se informa nada: la interfaz sigue con lo anterior hasta tener los datos nuevos.
                self.forget();
                self.clock = Clock::new(Instant::now());
                self.session = Some(session);
                self.gone_since = None;
                self.mark_properties();
                true
            }
            // Sin sesión, Windows devuelve éxito con puntero nulo.
            Err(e) if e.code().is_ok() => { self.dirty_session = false; self.lose_session(); true }
            Err(_) => false,
        }
    }

    fn forget(&mut self) {
        (self.tags, self.art, self.accent, self.empty_since) = (None, None, None, None);
    }

    fn lose_session(&mut self) {
        self.session = None;
        self.dirty_properties = false;
        self.empty_since = None;
        if self.sent.is_some() { self.gone_since.get_or_insert_with(Instant::now); }
    }

    fn read_properties(&mut self) -> Result<Read> {
        let Some(session) = &self.session else { return Ok(Read { new_track: false, art_ok: true }) };
        let p = wait(session.inner.TryGetMediaPropertiesAsync()?, CALL_LIMIT, &self.stop)?;
        let text = |r: Result<HSTRING>| r.map(|s| s.to_string_lossy().trim().to_owned()).unwrap_or_default();
        let mut tags = Tags { title: text(p.Title()), artist: text(p.Artist()) };
        if tags.artist.is_empty() { tags.artist = text(p.AlbumArtist()); }
        if tags.is_empty() {
            // Se conserva lo anterior; `changed` decide qué hacer cuando se acaba la espera.
            self.empty_since.get_or_insert_with(Instant::now);
            return Ok(Read { new_track: false, art_ok: true });
        }
        self.empty_since = None;
        // Junto con el título: así un video no hereda el «música» de lo que sonaba antes.
        self.kind = match p.PlaybackType().and_then(|t| t.Value()) {
            Ok(MediaPlaybackType::Music) => MediaKind::Music,
            Ok(MediaPlaybackType::Video) => MediaKind::Video,
            Ok(MediaPlaybackType::Image) => MediaKind::Image,
            _ => MediaKind::Unknown,
        };
        let new_track = self.tags.as_ref().map(|t| &t.title) != Some(&tags.title);
        let changed = self.tags.as_ref() != Some(&tags);
        self.tags = Some(tags);
        let art_ok = match p.Thumbnail().map(|source| artwork::load(&source, &self.stop)) {
            Ok(Ok(pixels)) => { self.set_art(Some(pixels)); true }
            // La app la anunció pero aún no la entrega: se muestra el título ya y se reintenta.
            Ok(Err(_)) => { if changed { self.set_art(None); } false }
            Err(_) => { self.set_art(None); true }
        };
        Ok(Read { new_track, art_ok })
    }

    fn set_art(&mut self, pixels: Option<Pixels>) {
        // Misma imagen: conservar el Arc, porque el dibujo guarda su textura por puntero.
        if self.art.as_deref() == pixels.as_ref() { return; }
        self.accent = pixels.as_ref().and_then(color::accent);
        self.art = pixels.map(Arc::new);
    }

    fn read_playback(&mut self, new_track: bool) {
        let Some(session) = &self.session else { return };
        let mut rate = 1.0;
        if let Ok(info) = session.inner.GetPlaybackInfo() {
            match info.PlaybackStatus().unwrap_or(Status::Changing) {
                // Entre canciones pasa por aquí un instante: conservar lo que había.
                Status::Changing => {}
                status => self.playing = status == Status::Playing,
            }
            rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
            self.can = match info.Controls() {
                Ok(c) => [c.IsPlaybackPositionEnabled(), c.IsNextEnabled(), c.IsPreviousEnabled()].map(|r| r.unwrap_or(false)),
                Err(_) => [false; 3],
            };
        }
        // Un fallo suelto no debe mandar la canción al segundo 0.
        let raw = session.timeline().ok().or(self.clock.raw()).unwrap_or_default();
        self.duration = raw.duration();
        self.clock.update(raw, self.playing, rate, new_track, Instant::now(), utc_now());
    }

    /// Lo que hay que informar, o None si para la interfaz todo sigue igual.
    fn changed(&mut self, now: Instant) -> Option<Option<MediaState>> {
        let next = self.state(now)?;
        if same(self.sent.as_ref(), next.as_ref()) { return None; }
        if next.is_none() { self.forget(); self.gone_since = None; }
        self.sent = next.clone();
        Some(next)
    }

    /// None: todavía no se sabe, esperar.
    fn state(&self, now: Instant) -> Option<Option<MediaState>> {
        if self.session.is_none() {
            return match self.gone_since { Some(t) if now < t + GONE_GRACE => None, _ => Some(None) };
        }
        let tags = match self.empty_since {
            Some(t) if now < t + EMPTY_GRACE => self.tags.clone()?,
            // Suena algo sin datos: el nombre de la app dice más que nada, y los controles sirven.
            Some(_) if self.playing => Tags { title: self.app.clone(), artist: String::new() },
            Some(_) => return Some(None),
            None => self.tags.clone()?,
        };
        let unnamed = self.empty_since.is_some_and(|t| now >= t + EMPTY_GRACE);
        let (position, at) = self.clock.sample(now);
        Some(Some(MediaState {
            kind: if unnamed { MediaKind::Unknown } else { self.kind },
            title: if tags.title.is_empty() { self.app.clone() } else { tags.title },
            artist: tags.artist, app: self.app.clone(),
            art: if unnamed { None } else { self.art.clone() }, accent: if unnamed { None } else { self.accent },
            playing: self.playing, position, duration: self.duration, sampled_at: Some(at),
            can_seek: self.can[0] && !self.duration.is_zero(), can_next: self.can[1], can_previous: self.can[2],
        }))
    }

    // Las acciones no esperan respuesta: soltar la operación no la cancela, y el cambio llega como aviso.
    fn play_pause(&self) {
        let Some(s) = &self.session else { return };
        let info = s.inner.GetPlaybackInfo().ok();
        let toggles = info.as_ref().and_then(|i| i.Controls().ok()).and_then(|c| c.IsPlayPauseToggleEnabled().ok()).unwrap_or(false);
        let playing = info.and_then(|i| i.PlaybackStatus().ok()).map_or(self.playing, |st| st == Status::Playing);
        let _ = if toggles { s.inner.TryTogglePlayPauseAsync() } else if playing { s.inner.TryPauseAsync() } else { s.inner.TryPlayAsync() };
    }
    fn skip(&self, forward: bool) {
        let Some(s) = &self.session else { return };
        let _ = if forward { s.inner.TrySkipNextAsync() } else { s.inner.TrySkipPreviousAsync() };
    }
    fn seek(&self, to: Duration) {
        let Some(s) = &self.session else { return };
        let Ok(t) = s.inner.GetTimelineProperties() else { return };
        let get = |r: Result<TimeSpan>| r.map(|v| v.duration).unwrap_or(0);
        let (start, end) = (get(t.StartTime()), get(t.EndTime()));
        let _ = s.inner.TryChangePlaybackPositionAsync(seek_ticks(to, start, end, get(t.MinSeekTime()), get(t.MaxSeekTime())));
    }

    fn app_name(&mut self, id: &str) -> String {
        if let Some(name) = self.names.get(id) { return name.clone(); }
        let name = shell_name(id).unwrap_or_else(|| guess_name(id));
        self.names.insert(id.to_owned(), name.clone());
        name
    }
}

/// Iguales para la interfaz: mismos datos y una posición que ella ya está mostrando.
fn same(a: Option<&MediaState>, b: Option<&MediaState>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return a.is_none() && b.is_none() };
    let art = match (&a.art, &b.art) { (Some(x), Some(y)) => Arc::ptr_eq(x, y) || x == y, (None, None) => true, _ => false };
    let at = a.sampled_at.max(b.sampled_at);
    let shown = |s: &MediaState| match (at, s.sampled_at) {
        (Some(at), Some(from)) if s.playing => s.position + at.saturating_duration_since(from),
        _ => s.position,
    };
    art && a.kind == b.kind && a.title == b.title && a.artist == b.artist && a.app == b.app && a.accent == b.accent && a.playing == b.playing
        && a.duration == b.duration && (a.can_seek, a.can_next, a.can_previous) == (b.can_seek, b.can_next, b.can_previous)
        && shown(a).abs_diff(shown(b)) < DRIFT
}

/// Posición que espera la app: cuenta desde su `start` y se queda dentro de lo que permite.
fn seek_ticks(to: Duration, start: i64, end: i64, min: i64, max: i64) -> i64 {
    let target = start.saturating_add(to_ticks(to));
    let (low, high) = if max > min { (min, max) } else { (start, end) };
    if high > low { target.clamp(low, high) } else { target }
}

/// Nombre que Windows muestra en el menú Inicio para ese identificador de app.
fn shell_name(id: &str) -> Option<String> {
    if id.is_empty() { return None; }
    let name = unsafe {
        let item: IShellItem = SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, &HSTRING::from(id)).ok()?;
        take_pwstr(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Respaldo si la app no está en el menú Inicio: sacar un nombre del propio identificador.
fn guess_name(id: &str) -> String {
    const UNKNOWN: &str = "Reproductor";
    // "Editor.Paquete_hash!App" o "C:\\ruta\\programa.exe" o "programa.exe"
    let (package, entry) = id.split_once('!').unwrap_or((id, ""));
    let base = if entry.is_empty() || entry.eq_ignore_ascii_case("app") { package } else { entry };
    let base = base.rsplit(['\\', '/']).next().unwrap_or(base);
    let base = match base.len().checked_sub(4) {
        Some(n) if base.is_char_boundary(n) && base[n..].eq_ignore_ascii_case(".exe") => &base[..n],
        _ => base.split('_').next().unwrap_or(base).rsplit('.').next().unwrap_or(base),
    };
    // Firefox y otros usan un hash hexadecimal como identificador.
    if base.is_empty() || (base.len() >= 12 && base.bytes().all(|b| b.is_ascii_hexdigit())) { return UNKNOWN.into(); }
    let mut letters = base.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_else(|| UNKNOWN.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: Duration = Duration::from_secs(1);

    #[test]
    fn nombres_de_respaldo() {
        for (id, name) in [
            ("Spotify.exe", "Spotify"), ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!App", "ZuneMusic"), ("C:\\Program Files\\VLC\\vlc.EXE", "Vlc"),
            ("308046B0AF4A39CB", "Reproductor"), ("", "Reproductor"), ("!", "Reproductor"), ("ñandú", "Ñandú"), ("Chrome", "Chrome"),
        ] { assert_eq!(guess_name(id), name, "{id}"); }
    }

    /// Solo lectura, depende de Windows: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn nombre_del_menu_inicio() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let name = shell_name("Microsoft.Windows.Explorer");
        println!("{name:?}");
        assert!(name.is_some_and(|n| !n.contains("Microsoft.Windows")));
        assert_eq!(shell_name("no.existe.islet"), None);
    }

    #[test]
    fn salto_dentro_de_los_limites() {
        assert_eq!(seek_ticks(5 * S, 0, 100, 0, 0), 100);
        assert_eq!(seek_ticks(S, 50, 90_000_000, 0, 90_000_000), 10_000_050);
        assert_eq!(seek_ticks(S, 0, 0, 0, 0), 10_000_000);
        assert_eq!(seek_ticks(Duration::MAX, i64::MAX, 0, 0, 0), i64::MAX);
    }

    fn song(position: Duration, at: Instant) -> MediaState {
        MediaState { title: "A".into(), playing: true, position, duration: 200 * S, sampled_at: Some(at), ..Default::default() }
    }
    #[test]
    fn no_repite_lo_que_la_interfaz_ya_muestra() {
        let t = Instant::now();
        let a = song(10 * S, t);
        assert!(same(None, None) && !same(None, Some(&a)) && !same(Some(&a), None));
        assert!(same(Some(&a), Some(&song(15 * S, t + 5 * S))), "avance normal");
        assert!(!same(Some(&a), Some(&song(40 * S, t + 5 * S))), "salto");
        assert!(!same(Some(&a), Some(&MediaState { playing: false, ..a.clone() })));
        let pause = |p| MediaState { playing: false, ..song(p, t) };
        assert!(same(Some(&pause(S)), Some(&MediaState { sampled_at: Some(t + 9 * S), ..pause(S) })), "en pausa no avanza");
        assert!(!same(Some(&a), Some(&MediaState { kind: MediaKind::Video, ..a.clone() })));
        let art = |v| MediaState { art: Some(Arc::new(Pixels { width: 1, height: 1, data: vec![v; 4] })), ..a.clone() };
        assert!(same(Some(&art(1)), Some(&art(1))) && !same(Some(&art(1)), Some(&art(2))));
    }

    fn player() -> Player {
        let (tx, _rx) = std::sync::mpsc::channel();
        Player::new(tx, Stop::default())
    }
    #[test]
    fn la_sesion_perdida_se_informa_una_vez_y_con_gracia() {
        let mut p = player();
        assert!(p.changed(Instant::now()).is_none(), "sin nada al inicio no hay aviso");
        p.sent = Some(song(S, Instant::now()));
        p.lose_session();
        let t = p.gone_since.unwrap();
        assert!(p.changed(t + Duration::from_millis(100)).is_none());
        assert_eq!(p.changed(t + GONE_GRACE), Some(None));
        assert!(p.changed(t + 2 * GONE_GRACE).is_none());
    }
}
