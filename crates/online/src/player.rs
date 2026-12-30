//! Reproductor propio para la radio y los archivos, con el de Windows. Se anuncia solo en los controles multimedia: el
//! título, la portada, la posición y los botones llegan a la isla por `islet-media`, como los de cualquier otro programa.
//!
//! ```no_run
//! use islet_online::player::Player;
//! # let station: islet_online::radio::Station = todo!();
//! let p = Player::start(0.6, std::sync::Arc::new(|state| { let _ = state; }))?;
//! p.play_radio(station);
//! # Ok::<(), std::io::Error>(())
//! ```
use crate::{library::Song, radio::Station};
use std::{
    path::{Component, Path, Prefix},
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{Result, HSTRING},
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        Core::MediaSource,
        MediaPlaybackType,
        Playback::{MediaPlaybackItem, MediaPlaybackList, MediaPlaybackState, MediaPlayer, MediaPlayerAudioCategory},
    },
    Storage::{
        FileProperties::{ThumbnailMode, ThumbnailType},
        StorageFile,
        Streams::RandomAccessStreamReference,
    },
    Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};

/// Canciones por lista; de una carpeta mayor se toman las que siguen a la elegida.
pub const MAX_LIST: usize = 1000;
/// Una emisora en pausa se desconecta pasado este tiempo; al seguir, se conecta de nuevo.
const RADIO_IDLE: Duration = Duration::from_secs(30);
/// Con la radio puesta se vigila "Sin internet".
const WATCH: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Opening,
    Playing,
    Paused,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Radio(Station),
    File(Song),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// "Sin internet" cortó la radio o no la dejó empezar.
    Offline,
    /// La emisora no contesta, terminó o usa un formato que Windows no entiende.
    Station,
    File,
    /// Windows no pudo crear el reproductor.
    Player,
}
impl PlayError {
    pub fn message(self) -> &'static str {
        match self {
            PlayError::Offline => "La radio necesita internet y activaste \"Sin internet\"",
            PlayError::Station => "La emisora no responde",
            PlayError::File => "No se pudo abrir la música de la lista",
            PlayError::Player => "Windows no pudo iniciar el reproductor",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub source: Option<Source>,
    /// El título que se le da a Windows: con él se reconoce que lo que suena es de este reproductor.
    pub title: String,
    pub status: Status,
    /// Lugar en la lista, desde 0, y cuántas hay. Con radio, 0 de 0.
    pub index: usize,
    pub total: usize,
    pub shuffle: bool,
    /// Por qué se detuvo; se borra al tocar otra cosa.
    pub error: Option<PlayError>,
}

enum Msg {
    Radio(Station),
    Files(Vec<Song>, usize),
    Toggle,
    Next,
    Previous,
    Seek(Duration),
    Volume(f32),
    Shuffle(bool),
    Stop,
    Quit,
    /// Avisos de Windows; el número descarta los de un reproductor ya cerrado.
    Changed(u64),
    ItemFailed(u64),
    Ended(u64),
}
type Callback = Arc<dyn Fn(PlayerState) + Send + Sync>;

/// Los métodos solo encolan. Al soltarlo se calla y desaparece de los controles multimedia.
pub struct Player {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}
impl Player {
    /// `volume`: 0..1, solo el de este reproductor. No crea nada en Windows hasta tocar algo.
    pub fn start(volume: f32, callback: Arc<dyn Fn(PlayerState) + Send + Sync>) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let own = tx.clone();
        let thread = std::thread::Builder::new().name("islet-reproductor".into()).spawn(move || {
            // SAFETY: se cierra al final del mismo hilo, ya sin objetos de WinRT vivos.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            Deck { tx: own, callback, volume: level(volume), open: None, state: PlayerState::default(), sent: PlayerState::default(), turn: 0, paused: None }.run(rx);
            if com {
                unsafe { CoUninitialize() };
            }
        })?;
        Ok(Self { tx, thread: Some(thread) })
    }
    fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
    pub fn play_radio(&self, station: Station) {
        self.send(Msg::Radio(station));
    }
    /// Toca `songs[from]` y sigue con la lista, que vuelve a empezar al terminar.
    pub fn play_files(&self, songs: Vec<Song>, from: usize) {
        self.send(Msg::Files(songs, from));
    }
    pub fn toggle(&self) {
        self.send(Msg::Toggle);
    }
    pub fn next(&self) {
        self.send(Msg::Next);
    }
    /// Vuelve al comienzo de la canción o, si acaba de empezar, a la anterior.
    pub fn previous(&self) {
        self.send(Msg::Previous);
    }
    pub fn seek(&self, to: Duration) {
        self.send(Msg::Seek(to));
    }
    pub fn set_volume(&self, volume: f32) {
        self.send(Msg::Volume(volume));
    }
    pub fn set_shuffle(&self, on: bool) {
        self.send(Msg::Shuffle(on));
    }
    pub fn stop(&self) {
        self.send(Msg::Stop);
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}
fn level(v: f32) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0).into() } else { 0.0 }
}

struct Open {
    player: MediaPlayer,
    list: Option<MediaPlaybackList>,
    items: Vec<MediaPlaybackItem>,
    songs: Vec<Song>,
    /// Canción cuyas etiquetas ya se leyeron.
    tagged: Option<usize>,
    failures: usize,
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        let _ = self.player.SetSource(None);
        let _ = self.player.Close();
        for i in &self.items {
            let _ = i.Source().and_then(|s| s.Close());
        }
    }
}
struct Deck {
    tx: Sender<Msg>,
    callback: Callback,
    volume: f64,
    open: Option<Open>,
    state: PlayerState,
    sent: PlayerState,
    turn: u64,
    /// Desde cuándo está en pausa la radio.
    paused: Option<Instant>,
}
impl Deck {
    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let radio = self.open.is_some() && matches!(self.state.source, Some(Source::Radio(_)));
            let msg = if radio {
                match rx.recv_timeout(WATCH) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                }
            };
            if radio && islet_net::offline() {
                self.fail(PlayError::Offline);
            } else if radio && self.paused.is_some_and(|p| p.elapsed() > RADIO_IDLE) {
                self.open = None;
            }
            if let Some(m) = msg {
                if matches!(m, Msg::Quit) {
                    return;
                }
                self.handle(m);
            }
            if self.sent != self.state {
                self.sent = self.state.clone();
                (self.callback)(self.state.clone());
            }
        }
    }
    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Radio(s) => self.radio(s),
            Msg::Files(songs, from) => self.files(songs, from),
            Msg::Toggle => match (&self.open, self.state.source.clone()) {
                (Some(o), _) => {
                    let _ = if self.state.status == Status::Paused { o.player.Play() } else { o.player.Pause() };
                }
                (None, Some(Source::Radio(s))) => self.radio(s),
                _ => {}
            },
            Msg::Next => self.with_list(|_, l| l.MoveNext().map(drop)),
            Msg::Previous => self.with_list(|p, l| {
                let s = p.PlaybackSession()?;
                if s.Position()?.duration > 30_000_000 { s.SetPosition(TimeSpan::default()) } else { l.MovePrevious().map(drop) }
            }),
            Msg::Seek(to) => self.with_list(|p, _| {
                let s = p.PlaybackSession()?;
                let (to, end) = (i64::try_from(to.as_nanos() / 100).unwrap_or(i64::MAX), s.NaturalDuration()?.duration);
                // Recién empezada todavía no se sabe cuánto dura.
                s.SetPosition(TimeSpan { duration: if end > 0 { to.min(end) } else { to } })
            }),
            Msg::Volume(v) => {
                self.volume = level(v);
                if let Some(o) = &self.open {
                    let _ = o.player.SetVolume(self.volume);
                }
            }
            Msg::Shuffle(on) => {
                self.state.shuffle = on;
                self.with_list(|_, l| l.SetShuffleEnabled(on));
            }
            Msg::Stop => self.close(None),
            Msg::Changed(t) if t == self.turn => self.read(),
            Msg::Ended(t) if t == self.turn && matches!(self.state.source, Some(Source::Radio(_))) => self.fail(PlayError::Station),
            Msg::ItemFailed(t) if t == self.turn => {
                let Some(o) = &mut self.open else { return };
                o.failures += 1;
                // Windows salta sola a la siguiente; solo se avisa si ninguna abre.
                if o.failures >= o.items.len().max(1) {
                    self.fail(if matches!(self.state.source, Some(Source::Radio(_))) { PlayError::Station } else { PlayError::File });
                }
            }
            Msg::Changed(_) | Msg::Ended(_) | Msg::ItemFailed(_) | Msg::Quit => {}
        }
    }
    fn with_list(&self, f: impl FnOnce(&MediaPlayer, &MediaPlaybackList) -> Result<()>) {
        if let Some(Open { player, list: Some(l), .. }) = &self.open {
            let _ = f(player, l);
        }
    }
    fn close(&mut self, error: Option<PlayError>) {
        self.turn += 1;
        self.paused = None;
        self.open = None;
        self.state = PlayerState { shuffle: self.state.shuffle, error, ..Default::default() };
    }
    fn fail(&mut self, e: PlayError) {
        self.close(Some(e));
    }
    fn radio(&mut self, s: Station) {
        self.close(None);
        if islet_net::offline() {
            return self.fail(PlayError::Offline);
        }
        if !s.is_safe() {
            return self.fail(PlayError::Station);
        }
        let item = match item(&s.url, &s.name) {
            Ok(i) => i,
            Err(_) => return self.fail(PlayError::Station),
        };
        self.state.title = s.name.clone();
        (self.state.source, self.state.status) = (Some(Source::Radio(s)), Status::Opening);
        self.begin(vec![item], Vec::new(), None);
    }
    fn files(&mut self, mut songs: Vec<Song>, from: usize) {
        self.close(None);
        let mut from = from.min(songs.len().saturating_sub(1));
        if songs.len() > MAX_LIST {
            songs.drain(..from.min(songs.len() - MAX_LIST));
            songs.truncate(MAX_LIST);
            from = 0;
        }
        let from_path = songs.get(from).map(|s| s.path.clone());
        let (songs, items): (Vec<_>, Vec<_>) = songs.into_iter().filter_map(|s| { let i = item(&file_uri(&s.path)?, &s.name).ok()?; Some((s, i)) }).unzip();
        if items.is_empty() {
            return self.fail(PlayError::File);
        }
        let from = songs.iter().position(|s| Some(&s.path) == from_path.as_ref()).unwrap_or(0);
        self.state.title = songs[from].name.clone();
        (self.state.source, self.state.status) = (Some(Source::File(songs[from].clone())), Status::Opening);
        (self.state.index, self.state.total) = (from, songs.len());
        self.begin(items, songs, Some(from));
    }
    fn begin(&mut self, items: Vec<MediaPlaybackItem>, songs: Vec<Song>, list_from: Option<usize>) {
        match self.create(items, songs, list_from) {
            Ok(o) => self.open = Some(o),
            Err(_) => self.fail(PlayError::Player),
        }
    }
    fn create(&self, items: Vec<MediaPlaybackItem>, songs: Vec<Song>, list_from: Option<usize>) -> Result<Open> {
        let turn = self.turn;
        let player = MediaPlayer::new()?;
        player.SetVolume(self.volume)?;
        player.SetAudioCategory(MediaPlayerAudioCategory::Media)?;
        player.SetAutoPlay(true)?;
        // Al cerrar el reproductor se van con él los avisos registrados.
        let tx = self.tx.clone();
        player.PlaybackSession()?.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| { let _ = tx.send(Msg::Changed(turn)); Ok(()) }))?;
        let tx = self.tx.clone();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| { let _ = tx.send(Msg::Ended(turn)); Ok(()) }))?;
        let mut open = Open { player, list: None, items, songs, tagged: None, failures: 0 };
        let Some(from) = list_from else {
            let tx = self.tx.clone();
            open.player.MediaFailed(&TypedEventHandler::new(move |_, _| { let _ = tx.send(Msg::ItemFailed(turn)); Ok(()) }))?;
            open.player.SetSource(&open.items[0])?;
            return Ok(open);
        };
        let list = MediaPlaybackList::new()?;
        let all = list.Items()?;
        for i in &open.items {
            all.Append(i)?;
        }
        list.SetAutoRepeatEnabled(true)?;
        list.SetShuffleEnabled(self.state.shuffle)?;
        list.SetStartingItem(&open.items[from])?;
        let tx = self.tx.clone();
        list.CurrentItemChanged(&TypedEventHandler::new(move |_, _| { let _ = tx.send(Msg::Changed(turn)); Ok(()) }))?;
        let tx = self.tx.clone();
        list.ItemFailed(&TypedEventHandler::new(move |_, _| { let _ = tx.send(Msg::ItemFailed(turn)); Ok(()) }))?;
        open.player.SetSource(&list)?;
        open.list = Some(list);
        Ok(open)
    }
    /// Pregunta a Windows cómo va y lo pasa al estado.
    fn read(&mut self) {
        let Some(o) = &mut self.open else { return };
        self.state.status = match o.player.PlaybackSession().and_then(|s| s.PlaybackState()) {
            Ok(MediaPlaybackState::Playing) => Status::Playing,
            Ok(MediaPlaybackState::Paused) => Status::Paused,
            Ok(MediaPlaybackState::Opening | MediaPlaybackState::Buffering) => Status::Opening,
            _ => self.state.status,
        };
        self.paused = (self.state.status == Status::Paused).then(|| self.paused.unwrap_or_else(Instant::now));
        if self.state.status == Status::Playing {
            o.failures = 0;
        }
        let Some(i) = o.list.as_ref().and_then(|l| l.CurrentItemIndex().ok()).map(|i| i as usize) else { return };
        let Some(song) = o.songs.get(i) else { return };
        (self.state.index, self.state.source) = (i, Some(Source::File(song.clone())));
        if o.tagged != Some(i) {
            o.tagged = Some(i);
            self.state.title = tag(&o.items[i], &song.path).ok().flatten().unwrap_or_else(|| song.name.clone());
        }
    }
}
fn item(uri: &str, title: &str) -> Result<MediaPlaybackItem> {
    let item = MediaPlaybackItem::Create(&MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(uri))?)?)?;
    let d = item.GetDisplayProperties()?;
    d.SetType(MediaPlaybackType::Music)?;
    d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
    item.ApplyDisplayProperties(&d)?;
    Ok(item)
}
/// Título, artista, álbum y portada que trae el propio archivo. Devuelve el título, si lo trae.
fn tag(item: &MediaPlaybackItem, path: &Path) -> Result<Option<String>> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let tags = file.Properties()?.GetMusicPropertiesAsync()?.join()?;
    let d = item.GetDisplayProperties()?;
    let m = d.MusicProperties()?;
    let title = tags.Title()?;
    if !title.is_empty() {
        m.SetTitle(&title)?;
    }
    m.SetArtist(&tags.Artist()?)?;
    m.SetAlbumTitle(&tags.Album()?)?;
    if let Ok(cover) = file.GetThumbnailAsyncOverloadDefaultOptions(ThumbnailMode::MusicView, 400).and_then(|t| t.join()) {
        // Sin portada, Windows da el icono del programa asociado: no sirve.
        if cover.Type()? == ThumbnailType::Image {
            d.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&cover)?)?;
        }
    }
    item.ApplyDisplayProperties(&d)?;
    Ok((!title.is_empty()).then(|| title.to_string_lossy()))
}
/// `C:\Música\a#b.mp3` -> `file:///C:/Música/a%23b.mp3`. Los acentos van tal cual: codificados, el reproductor no
/// encuentra el archivo.
fn file_uri(path: &Path) -> Option<String> {
    let encode = |s: &str| s.replace('%', "%25").replace('#', "%23").replace('?', "%3F");
    let mut out = String::from("file://");
    for c in path.components() {
        match c {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => out += &format!("/{}:", d as char),
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => out += &format!("{}/{}", server.to_str()?, encode(share.to_str()?)),
                _ => return None,
            },
            Component::RootDir => {}
            Component::Normal(n) => out += &format!("/{}", encode(n.to_str()?)),
            _ => return None,
        }
    }
    path.is_absolute().then_some(out)
}

#[cfg(test)]
mod tests;
