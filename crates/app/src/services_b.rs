//! Servicios de captura, música propia, letra, clima ampliado, traducción, chats y voz. Cada uno existe solo mientras su
//! función está encendida; los que no abren conexiones arrancan la primera vez que se usan.
use crate::{services::{News, Post}, state_b::{color_format, Pc}, voice_b};
use islet_capture::{Capture, CaptureEvent, Fps, OcrLanguage, Options, Rgb, Then, VideoOptions};
use islet_core::{tools::Tools, Config, Place, Theme};
use islet_online::{
    chats::{Chat, CHATS}, favorites::{Favorites, Liked}, library::{Library, Scanned, Song}, lyrics::{Finder, Found, Track}, player::{Player, PlayerState}, radio::{Directory, Station, Stations}, sky::{SkyEvent, Watcher},
    translate::{Done, Translator}, voice::{Voice, VoiceEvent},
};
use islet_watch::App;
use islet_web::{Browser, ScreenRect, Site, Style, WebEvent};
use std::{path::PathBuf, sync::Arc, thread::JoinHandle, time::Duration};

/// Lo que llega de estos servicios.
#[derive(Clone, Debug)]
pub enum NewsB {
    Capture(CaptureEvent),
    Languages(Vec<OcrLanguage>),
    Pc(Pc),
    Colors(Vec<Rgb>),
    Lyrics(Found),
    Likes(Vec<Liked>),
    Stations(Vec<Station>),
    Searching(u64),
    Found(Stations),
    Songs(Scanned),
    Player(PlayerState),
    Sky(SkyEvent),
    Translating(u64),
    Translated(Done),
    Chat(&'static str, WebEvent),
    /// Sitios con una sesión guardada en esta PC.
    Sessions(Vec<&'static str>),
    Erased(&'static str, bool),
    Voice(VoiceEvent),
    /// Un servicio no pudo arrancar.
    Broken(&'static str),
}

/// Lo que la app les pide.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Region(Then),
    Screen(Then),
    PickColor,
    PauseRecording(bool),
    StopRecording,
    /// Cierra el micrófono por lo que queda de la grabación.
    CloseMicrophone,
    /// Colores recientes e idiomas para leer: lo que enseña la vista Captura.
    AboutCapture,
    /// Qué trae Windows, para la Revisión.
    AboutPc,

    Track(Option<Track>),
    /// Favoritos en disco.
    AboutMusic,
    Like(Liked),
    KeepStation(Station),
    Stations(String),
    PlayRadio(Station),
    PlayFiles(Vec<Song>, usize),
    TogglePlay,
    NextSong,
    PreviousSong,
    Shuffle(bool),
    StopPlayer,
    Scan(PathBuf),

    RefreshSky,

    Translate(String),
    StopTranslating,

    Chat(&'static Chat),
    AboutChats,
    EraseChat(&'static str),

    Listen(bool),
}

pub struct Extra {
    post: Post,
    /// Ventanas de Islet: no salen en capturas ni videos.
    windows: Vec<isize>,
    capture: Option<Capture>,
    lyrics: Option<Finder>,
    likes: Option<Favorites<Liked>>,
    stations: Option<Favorites<Station>>,
    directory: Option<Directory>,
    player: Option<Player>,
    /// Lo último que se le pidió al reproductor fue una emisora.
    on_air: bool,
    library: Option<Library>,
    sky: Option<Watcher>,
    translator: Option<Translator>,
    chat: Option<(&'static str, Browser)>,
    voice: Option<Voice>,
    /// Lo último aplicado.
    tools: Tools,
    theme: Theme,
    /// Colores de un tema propio, para la ventana de los chats.
    skin: Option<Style>,
    place: Option<Place>,
    favorites: Vec<PathBuf>,
    apps: Arc<Vec<App>>,
    offline: bool,
    leaving: Vec<JoinHandle<()>>,
}

impl Extra {
    pub fn new(post: Post) -> Self {
        Self {
            post, windows: Vec::new(), capture: None, lyrics: None, likes: None, stations: None, directory: None, player: None, on_air: false, library: None, sky: None, translator: None, chat: None, voice: None,
            tools: Tools::default(), theme: Theme::default(), skin: None, place: None, favorites: Vec::new(), apps: Arc::default(), offline: false, leaving: Vec::new(),
        }
    }
    fn send(&self) -> impl Fn(NewsB) + Send + Sync + 'static {
        let post = self.post.clone();
        move |n| post(News::Extra(n))
    }
    /// En otro hilo: cerrar un video o un navegador tarda. Se espera al salir.
    fn aside(&mut self, f: impl FnOnce() + Send + 'static) {
        self.leaving.retain(|h| !h.is_finished());
        self.leaving.extend(std::thread::Builder::new().name("islet-cierre".into()).spawn(f).ok());
    }
    fn discard<T: Send + 'static>(&mut self, t: Option<T>) {
        if let Some(t) = t {
            self.aside(move || drop(t));
        }
    }

    pub fn sync(&mut self, c: &Config) {
        let t = &c.tools;
        let (new_tools, new_theme) = (self.tools != *t, self.theme != c.theme);
        let volume = self.tools.player_volume != t.player_volume;
        (self.tools, self.theme, self.offline) = (t.clone(), c.theme, c.offline);
        if new_tools || new_theme {
            if let Some(q) = &self.capture {
                q.set_options(self.options());
            }
        }

        if !t.lyrics {
            let old = self.lyrics.take();
            self.discard(old);
        }
        if let Some(f) = &self.lyrics {
            f.set_browsers(t.lyrics_browsers);
        }

        if !t.radio {
            let old = self.directory.take();
            self.discard(old);
            if self.on_air {
                self.stop_player();
            }
        }
        if let (true, Some(p)) = (volume, &self.player) {
            p.set_volume(t.player_volume as f32 / 100.0);
        }

        // El reproductor también lo mira por su cuenta; aquí se corta sin esperar.
        if c.offline && self.on_air {
            self.stop_player();
        }

        // Sin internet no se deja encendido: así, al volver, pregunta enseguida.
        let sky = t.sky && !c.offline && c.place.is_some();
        if !sky {
            let old = self.sky.take();
            self.discard(old);
        } else if self.sky.is_none() {
            let send = self.send();
            self.sky = Watcher::start(Arc::new(move |e| send(NewsB::Sky(e)))).ok();
            self.place = None;
        }
        if let Some(w) = self.sky.as_ref().filter(|_| self.place != c.place) {
            w.set_place(c.place.clone());
        }
        self.place = c.place.clone();

        if !t.translate {
            let old = self.translator.take();
            self.discard(old);
        }
        if !t.chats {
            let old = self.chat.take();
            self.discard(old);
        }
        if let Some((_, w)) = &self.chat {
            w.set_offline(c.offline);
            if new_theme {
                w.set_theme(c.theme);
            }
        }

        if !t.voice {
            let old = self.voice.take();
            self.discard(old);
        } else if self.voice.is_none() {
            let send = self.send();
            self.voice = Voice::start(voice_b::commands(c, &self.apps), Arc::new(move |e| send(NewsB::Voice(e)))).ok();
        } else if self.favorites != c.favorites {
            self.tell_programs(c);
        }
        self.favorites = c.favorites.clone();
    }
    fn tell_programs(&self, c: &Config) {
        self.voice.iter().for_each(|v| v.set_commands(voice_b::commands(c, &self.apps)));
    }
    /// La lista del buscador llegó o cambió.
    pub fn know(&mut self, c: &Config, apps: Arc<Vec<App>>) {
        self.apps = apps;
        self.tell_programs(c);
    }
    pub fn dress(&mut self, s: Option<Style>) {
        self.skin = s;
        if let Some((_, w)) = &self.chat {
            w.set_style(s);
        }
    }

    fn options(&self) -> Options {
        let t = &self.tools;
        let base = Options::default();
        Options {
            theme: self.theme,
            images: t.images.clone().unwrap_or(base.images),
            videos: t.videos.clone().unwrap_or(base.videos),
            own_windows: self.windows.clone(),
            ocr_language: Some(t.ocr_language.clone()).filter(|l| !l.is_empty()),
            color_format: color_format(t.color_text),
            video: VideoOptions { fps: if t.fast_video { Fps::Sixty } else { Fps::Thirty }, system_sound: t.record_sound, microphone: t.record_mic, cursor: t.record_cursor, hide_islet: true },
            data_dir: base.data_dir,
        }
    }
    fn capture(&mut self) -> Option<&Capture> {
        if self.capture.is_none() {
            let send = self.send();
            self.capture = Capture::start(self.options(), Arc::new(move |e| send(NewsB::Capture(e)))).ok();
        }
        self.capture.as_ref()
    }
    fn player(&mut self) -> Option<&Player> {
        if self.player.is_none() {
            let send = self.send();
            self.player = Player::start(self.tools.player_volume as f32 / 100.0, Arc::new(move |s| send(NewsB::Player(s)))).ok();
        }
        self.player.as_ref()
    }
    fn stop_player(&mut self) {
        self.on_air = false;
        // Suelto desaparece también de los controles multimedia de Windows.
        let old = self.player.take();
        self.discard(old);
        self.send()(NewsB::Player(PlayerState::default()));
    }

    /// `island` y `windows`: dónde está la isla y cuáles son sus ventanas. Lo que devuelve se atiende antes que
    /// cualquier respuesta del servicio.
    pub fn obey(&mut self, o: Order, island: ScreenRect, windows: [isize; 2]) -> Option<NewsB> {
        if self.windows != windows {
            self.windows = windows.into();
        }
        const NO_CAPTURE: &str = "No se pudo preparar la captura.";
        match o {
            Order::Region(then) => match self.capture() {
                Some(c) => c.region(then),
                None => return Some(NewsB::Capture(CaptureEvent::NoPicker(NO_CAPTURE.into()))),
            },
            Order::Screen(then) => match self.capture() {
                Some(c) => c.screen(then),
                None => return Some(NewsB::Capture(CaptureEvent::Failed(NO_CAPTURE.into()))),
            },
            Order::PickColor => match self.capture() {
                Some(c) => c.pick_color(),
                None => return Some(NewsB::Capture(CaptureEvent::Failed(NO_CAPTURE.into()))),
            },
            Order::PauseRecording(on) => self.capture.as_ref()?.pause_recording(on),
            Order::StopRecording => self.capture.as_ref()?.stop_recording(),
            Order::CloseMicrophone => self.capture.as_ref()?.close_microphone(),
            Order::AboutCapture => {
                let (send, dir) = (self.send(), islet_core::config::data_dir());
                self.aside(move || {
                    send(NewsB::Colors(Capture::recent_colors(&dir)));
                    send(NewsB::Languages(Capture::ocr_languages()));
                });
            }

            Order::AboutPc => {
                let send = self.send();
                self.aside(move || {
                    let voice = islet_online::voice::installed().iter().any(|r| r.language == "es");
                    send(NewsB::Pc(Pc { voice, encoder: Capture::can_record(), web: islet_web::installed() }));
                    send(NewsB::Languages(Capture::ocr_languages()));
                });
            }

            Order::Track(t) => {
                if self.lyrics.is_none() && self.tools.lyrics && t.is_some() {
                    let send = self.send();
                    self.lyrics = Finder::start(Arc::new(move |f| send(NewsB::Lyrics(f)))).ok();
                    self.lyrics.iter().for_each(|f| f.set_browsers(self.tools.lyrics_browsers));
                }
                self.lyrics.as_ref()?.set_track(t);
            }
            Order::AboutMusic => {
                let stations = self.stations.get_or_insert_with(Favorites::open).list();
                self.send()(NewsB::Stations(stations));
                return Some(NewsB::Likes(self.likes.get_or_insert_with(Favorites::open).list()));
            }
            Order::Like(l) => {
                let f = self.likes.get_or_insert_with(Favorites::open);
                f.toggle(l);
                return Some(NewsB::Likes(f.list()));
            }
            Order::KeepStation(s) => {
                let f = self.stations.get_or_insert_with(Favorites::open);
                f.toggle(s);
                return Some(NewsB::Stations(f.list()));
            }
            Order::Stations(q) if self.tools.radio => {
                if self.directory.is_none() {
                    let send = self.send();
                    self.directory = Directory::start(Arc::new(move |s| send(NewsB::Found(s)))).ok();
                }
                return Some(NewsB::Searching(self.directory.as_ref()?.search(&q)));
            }
            Order::PlayRadio(s) if self.tools.radio => {
                self.on_air = true;
                self.player()?.play_radio(s);
            }
            Order::Stations(_) | Order::PlayRadio(_) => {}
            Order::PlayFiles(songs, from) => {
                self.on_air = false;
                self.player()?.play_files(songs, from);
            }
            Order::TogglePlay => self.player.as_ref()?.toggle(),
            Order::NextSong => self.player.as_ref()?.next(),
            Order::PreviousSong => self.player.as_ref()?.previous(),
            Order::Shuffle(on) => self.player.as_ref()?.set_shuffle(on),
            Order::StopPlayer => self.stop_player(),
            Order::Scan(folder) => {
                if self.library.is_none() {
                    let send = self.send();
                    self.library = Library::start(Arc::new(move |s| send(NewsB::Songs(s)))).ok();
                }
                self.library.as_ref()?.scan(folder);
            }

            Order::RefreshSky => self.sky.as_ref()?.refresh(),

            Order::Translate(text) => {
                if !self.tools.translate {
                    return None;
                }
                if self.translator.is_none() {
                    let send = self.send();
                    self.translator = Translator::start(Arc::new(move |d| send(NewsB::Translated(d)))).ok();
                }
                return match &self.translator {
                    Some(t) => Some(NewsB::Translating(t.translate(&text, Some(&self.tools.translate_to)))),
                    None => Some(NewsB::Broken("La traducción no pudo arrancar.")),
                };
            }
            Order::StopTranslating => self.translator.as_ref()?.cancel(),

            Order::Chat(chat) => return self.chat(chat, island),
            Order::AboutChats => return Some(NewsB::Sessions(sessions())),
            Order::EraseChat(id) => {
                let open = self.chat.take_if(|c| c.0 == id);
                let send = self.send();
                self.aside(move || {
                    drop(open);
                    let done = islet_web::erase_site(&islet_core::config::data_dir(), id);
                    send(NewsB::Erased(id, done));
                    send(NewsB::Sessions(sessions()));
                });
            }

            Order::Listen(true) => match &self.voice {
                Some(v) => v.press(),
                None => return Some(NewsB::Broken("El reconocimiento de voz no pudo arrancar.")),
            },
            Order::Listen(false) => self.voice.as_ref()?.release(),
        }
        None
    }

    fn chat(&mut self, chat: &'static Chat, island: ScreenRect) -> Option<NewsB> {
        if !self.tools.chats {
            return None;
        }
        if self.chat.as_ref().is_none_or(|c| c.0 != chat.id) {
            // Uno a la vez: cada uno es un navegador entero. La sesión del anterior queda guardada.
            let old = self.chat.take();
            self.discard(old);
            let send = self.send();
            let site = Site { id: chat.id.into(), name: chat.name.into(), url: chat.url.into(), allows: Arc::new(|u| chat.allows(u)) };
            let o = islet_web::Options { site: Some(site), theme: self.theme, offline: self.offline, destroy_after: Duration::from_secs(600), ..Default::default() };
            self.chat = Browser::start(o, Arc::new(move |e| send(NewsB::Chat(chat.id, e)))).ok().map(|b| (chat.id, b));
            if let (Some((_, w)), Some(s)) = (&self.chat, self.skin) {
                w.set_style(Some(s));
            }
        }
        match &self.chat {
            Some((_, b)) => b.toggle(island),
            None => return Some(NewsB::Chat(chat.id, WebEvent::Failed(islet_web::WebError::Start(0)))),
        }
        None
    }

    /// Windows se está apagando: termina el video y guarda lo dibujado mientras lo demás se guarda. Hay que esperarlo.
    pub fn finish_capture(&mut self) -> Option<JoinHandle<()>> {
        let c = self.capture.take()?;
        std::thread::Builder::new().name("islet-cierre".into()).spawn(move || drop(c)).ok()
    }
    /// La PC se va a dormir y Windows da unos dos segundos: cierra el video ahora, que después ya no se puede.
    pub fn sleep(&mut self) {
        if let Some(c) = &self.capture {
            c.finish_before_sleep(Duration::from_millis(1800));
        }
    }
    /// Suelta todo y devuelve lo que hay que esperar.
    pub fn close(&mut self) -> Vec<JoinHandle<()>> {
        macro_rules! drop_all { ($($f:ident),+) => { $(let old = self.$f.take(); self.discard(old);)+ } }
        drop_all!(capture, lyrics, likes, stations, directory, player, library, sky, translator, chat, voice);
        std::mem::take(&mut self.leaving)
    }
}

fn sessions() -> Vec<&'static str> {
    let dir = islet_core::config::data_dir();
    CHATS.iter().map(|c| c.id).filter(|id| islet_web::has_site_data(&dir, id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Nada se enciende sin que la configuración lo diga, y apagar una función la suelta.
    #[test]
    fn cada_servicio_vive_con_su_funcion() {
        let news = Arc::new(Mutex::new(0));
        let n = news.clone();
        let mut x = Extra::new(Arc::new(move |_| *n.lock().unwrap() += 1));
        let alive = |x: &Extra| [x.capture.is_some(), x.lyrics.is_some(), x.directory.is_some(), x.player.is_some(), x.library.is_some(), x.sky.is_some(), x.translator.is_some(), x.chat.is_some(), x.voice.is_some()];
        let mut c = Config::default();
        x.sync(&c);
        let (at, w) = (ScreenRect::default(), [1, 2]);
        let station = Station { name: "R".into(), url: "https://radio.example/".into(), country: String::new(), codec: String::new(), kbps: 0 };
        // Aunque algo lo pidiera por error, apagado no arranca.
        for o in [Order::Track(Some(Track { title: "T".into(), artist: "A".into(), duration: Duration::from_secs(200), app: "x".into(), kind: Default::default() })), Order::Stations("jazz".into()), Order::PlayRadio(station), Order::Translate("hello".into()), Order::Chat(&CHATS[0])] {
            assert!(x.obey(o, at, w).is_none());
        }
        assert_eq!(alive(&x), [false; 9]);
        assert!(matches!(x.obey(Order::Listen(true), at, w), Some(NewsB::Broken(_))));

        // Voz: el hilo duerme hasta que se pulsa. Clima: sin ciudad no hay nada que preguntar.
        (c.tools.voice, c.tools.sky) = (true, true);
        x.sync(&c);
        assert_eq!((x.voice.is_some(), x.sky.is_some()), (true, false));
        c.tools.voice = false;
        x.sync(&c);
        assert_eq!(alive(&x), [false; 9]);
        x.close().into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(*news.lock().unwrap(), 0);
    }
    #[test]
    fn opciones_de_captura() {
        let mut x = Extra::new(Arc::new(|_| {}));
        let mut c = Config::default();
        let o = x.options();
        assert_eq!((o.video.fps, o.video.system_sound, o.video.microphone, o.video.cursor, o.video.hide_islet), (Fps::Thirty, false, false, true, true));
        c.tools = Tools { fast_video: true, record_mic: true, record_cursor: false, images: Some(r"D:\capturas".into()), ocr_language: "en-US".into(), color_text: islet_core::tools::ColorText::Hsl, ..Default::default() };
        x.sync(&c);
        x.windows = vec![7, 8];
        let o = x.options();
        assert_eq!((o.video.fps, o.video.system_sound, o.video.microphone, o.video.cursor), (Fps::Sixty, false, true, false));
        assert_eq!((o.images, o.own_windows, o.ocr_language.as_deref(), o.color_format), (PathBuf::from(r"D:\capturas"), vec![7, 8], Some("en-US"), islet_capture::ColorFormat::Hsl));
    }
}
