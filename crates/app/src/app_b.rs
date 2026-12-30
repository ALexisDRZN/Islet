//! Comportamiento de captura, música propia, letra, clima ampliado, traducción, chats y voz. Hijo de `app`: `App` solo lo
//! llama desde sus puntos de paso (`news`, `run`, `update`, `configure`…).
use super::{App, Out, LINGER_CHOICE};
use crate::{
    activity::Notice, activity_b::Told, hub::HubOut, os::Choose, services_b::{NewsB, Order}, state_b::{self, Ear, Module, MusicTab, Recording, Saved, Voice}, ui::{Cmd, FieldId, Kind}, views::{media, settings::Section, View}, voice_b::{self, Launch, Say},
};
use islet_capture::{CaptureEvent, End, Then};
use islet_core::{config::Quick, Action, Config};
use islet_online::{chats::Chat, favorites::Liked, library, lyrics::Track, radio::Station, sky::SkyEvent, translate, voice::VoiceEvent};
use islet_web::WebEvent;
use std::{path::PathBuf, sync::Arc, time::Instant};

/// Lo que piden los botones de estas funciones.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Region,
    Screen,
    ReadText,
    ReadCode,
    PickColor,
    RecordRegion,
    RecordScreen,
    PauseRecording(bool),
    StopRecording,
    Copy(String),
    /// Solo tras un clic en su botón, con la dirección completa a la vista.
    OpenLink(String),
    ForgetCodes,
    /// El recorte de Windows.
    WindowsSnip,
    /// Ajustes, en ese apartado.
    Settings(Section),

    Tab(MusicTab),
    /// Música, en la pestaña de radio.
    Radio,
    ShowLyrics(bool),
    Like(Liked),
    KeepStation(Station),
    TopStations,
    /// Dejar los resultados y volver a las guardadas.
    ForgetStations,
    Rescan,
    PlayRadio(Station),
    /// Lugar en `Extra::matching`.
    PlaySong(usize),
    TogglePlay,
    NextSong,
    PreviousSong,
    Shuffle(bool),
    StopPlayer,

    /// Texto de otra parte, para traducirlo.
    Translate(String),
    TranslateNow,
    /// Quedarse con lo que cabe en un envío.
    Fit,
    ClearText,

    Chat(&'static Chat),
    /// En el navegador de siempre.
    ChatOutside(&'static Chat),
    EraseChat(&'static str),
    /// Todas las sesiones guardadas.
    EraseChats,
    /// Una frase corta: por qué algo no se puede ahora.
    Tell(&'static str),

    /// Hablar. Empieza al apretar y termina al soltar (`App::press`); el clic solo sirve si está apagado.
    Listen,

    /// Enseñar qué implica encender algo.
    Consent(Module),
    NotNow,
    Allow(Module),
    TurnOff(Module),
}

/// Con el clima ampliado a la vista, lo que se pide otra vez.
const OLD_SKY: i64 = 20 * 60;
const SAID: f64 = 2.6;

impl App {
    fn order(&mut self, o: Order) {
        self.out.push(Out::Extra(o));
    }
    fn settings_for(&mut self, m: Module) {
        self.open(View::Settings, true);
        self.ui.section = Section::Modules;
        self.s.extra.asking = Some(m);
        self.out.push(Out::Focus(true));
    }

    pub(super) fn act_b(&mut self, d: Do) {
        match d {
            Do::Region => {
                let then = if self.s.config.tools.direct { Then::Keep } else { Then::Edit };
                self.aim(Order::Region(then));
                self.s.extra.snip = true;
            }
            Do::ReadText => self.aim(Order::Region(Then::Text)),
            Do::ReadCode => self.aim(Order::Region(Then::Code)),
            Do::PickColor => self.aim(Order::PickColor),
            Do::RecordRegion | Do::RecordScreen if self.s.extra.recording.is_some() => self.order(Order::StopRecording),
            Do::RecordRegion => self.aim(Order::Region(Then::Record)),
            Do::Screen | Do::RecordScreen => {
                let then = match d {
                    Do::RecordScreen => Then::Record,
                    _ if self.s.config.tools.direct => Then::Keep,
                    _ => Then::Edit,
                };
                self.close();
                (self.s.extra.trouble, self.s.extra.snip) = (None, false);
                self.order(Order::Screen(then));
            }
            Do::PauseRecording(on) => self.order(Order::PauseRecording(on)),
            Do::StopRecording => self.order(Order::StopRecording),
            Do::Copy(s) => {
                self.out.push(Out::Copy(s.clone()));
                self.s.extra.copied = Some((s, self.t + 1.4));
            }
            Do::OpenLink(url) => {
                self.close();
                self.out.push(Out::OpenLink(url));
            }
            Do::ForgetCodes => self.s.extra.codes = None,
            Do::WindowsSnip => {
                self.close();
                self.out.push(Out::Snip);
            }
            Do::Settings(s) => {
                self.run(Cmd::Go(View::Settings));
                self.ui.section = s;
            }

            Do::Tab(t) => {
                self.unfocus();
                self.s.extra.tab = t;
                self.scan(false);
            }
            Do::Radio => {
                self.run(Cmd::Go(View::Media));
                self.act_b(Do::Tab(MusicTab::Radio));
            }
            Do::ShowLyrics(on) => self.s.extra.show_lyrics = on,
            Do::Like(l) => self.order(Order::Like(l)),
            Do::KeepStation(s) => self.order(Order::KeepStation(s)),
            Do::TopStations => self.order(Order::Stations(String::new())),
            Do::ForgetStations => {
                (self.s.extra.searching, self.s.extra.found) = (None, None);
                self.ui.field(FieldId::Station).clear();
            }
            Do::Rescan => self.scan(true),
            Do::PlayRadio(s) => self.order(Order::PlayRadio(s)),
            Do::PlaySong(i) => self.play_from(i),
            Do::TogglePlay => self.order(Order::TogglePlay),
            Do::NextSong => self.order(Order::NextSong),
            Do::PreviousSong => self.order(Order::PreviousSong),
            Do::Shuffle(on) => self.order(Order::Shuffle(on)),
            Do::StopPlayer => self.order(Order::StopPlayer),

            Do::Translate(text) => {
                let q = &mut self.s.extra.translation;
                (q.source, q.waiting, q.result) = (text.trim().to_owned(), None, None);
                self.open(View::Translate, true);
                self.out.push(Out::Focus(true));
                // Quien pulsó Traducir ya lo pidió; si falta encenderlo o no cabe, primero lo ve.
                self.act_b(Do::TranslateNow);
            }
            Do::TranslateNow => {
                let text = self.to_translate();
                let c = &self.s.config;
                if c.tools.translate && !c.offline && self.s.extra.translation.waiting.is_none() && !text.is_empty() && translate::size(&text) <= translate::LIMIT {
                    self.s.extra.translation.result = None;
                    self.order(Order::Translate(text));
                }
            }
            Do::Fit => {
                let text = self.to_translate();
                let q = &mut self.s.extra.translation;
                (q.source, q.result) = (translate::fitting(&text).to_owned(), None);
                self.ui.field(FieldId::Translate).clear();
            }
            Do::ClearText => {
                if self.s.extra.translation.waiting.is_some() {
                    self.order(Order::StopTranslating);
                }
                self.s.extra.translation = Default::default();
                self.ui.field(FieldId::Translate).clear();
                self.focus(FieldId::Translate);
            }

            // Su carpeta se está borrando: abrirlo ahora la volvería a llenar.
            Do::Chat(c) if self.s.extra.erasing.contains(&c.id) => {}
            Do::Chat(c) => {
                self.greeted();
                self.close();
                self.out.retain(|o| *o != Out::Focus(false));
                self.order(Order::Chat(c));
            }
            Do::ChatOutside(c) => {
                self.close();
                self.out.push(Out::OpenLink(c.url.into()));
            }
            Do::EraseChat(id) => {
                if !self.s.extra.erasing.contains(&id) {
                    self.s.extra.erasing.push(id);
                    self.order(Order::EraseChat(id));
                }
            }
            Do::EraseChats => self.s.extra.sessions.clone().into_iter().for_each(|id| self.act_b(Do::EraseChat(id))),
            Do::Tell(why) => self.show_said(why.into()),

            Do::Listen if !self.s.config.tools.voice => self.settings_for(Module::Voice),
            // Con el teclado no se puede mantener: se explica cómo.
            Do::Listen if !self.s.extra.voice.held => self.show_said("Mantenlo pulsado para hablar".into()),
            Do::Listen => {}

            Do::Consent(m) => self.s.extra.asking = Some(m),
            Do::NotNow => self.s.extra.asking = None,
            Do::Allow(m) => {
                let mut c = self.s.config.clone();
                *m.field(&mut c.tools) = true;
                match m {
                    Module::Browsers => c.tools.lyrics = true,
                    Module::Voice if !c.home_buttons.contains(&Quick::Voice) => c.home_buttons.push(Quick::Voice),
                    _ => {}
                }
                self.s.extra.asking = None;
                self.s.extra.show_lyrics |= m == Module::Lyrics;
                self.configure(c);
            }
            Do::TurnOff(m) => {
                let mut c = self.s.config.clone();
                *m.field(&mut c.tools) = false;
                match m {
                    Module::Lyrics => c.tools.lyrics_browsers = false,
                    Module::Voice => c.home_buttons.retain(|q| *q != Quick::Voice),
                    _ => {}
                }
                self.configure(c);
                if m == Module::Chats {
                    self.s.extra.tell_sessions = true;
                    self.order(Order::AboutChats);
                }
            }
        }
    }

    // --- Captura ---

    /// Con la sesión bloqueada nadie ve el punto rojo: el micrófono se cierra y la grabación sigue sin él.
    pub fn locked(&mut self) {
        if self.s.extra.recording.is_some() {
            self.order(Order::CloseMicrophone);
        }
    }

    /// Lo que abre el selector: la isla se recoge y le deja el teclado.
    fn aim(&mut self, o: Order) {
        self.close();
        self.out.retain(|o| *o != Out::Focus(false));
        (self.s.extra.trouble, self.s.extra.snip) = (None, false);
        self.order(o);
    }
    fn captured(&mut self, e: CaptureEvent) {
        let told = match e {
            CaptureEvent::Cancelled => return self.out.push(Out::Focus(false)),
            CaptureEvent::CopiedImage(thumb) => Told::Copied(thumb),
            CaptureEvent::CopiedText => return self.say(Notice::Copied("Texto".into())),
            CaptureEvent::Saved { path, thumb, copied } => {
                let saved = Saved { path, thumb: Some(thumb), detail: if copied { "También quedó copiada" } else { "En tu carpeta de capturas" }.into() };
                self.s.extra.last = Some(saved.clone());
                Told::Saved(saved)
            }
            CaptureEvent::NoPicker(why) => {
                if std::mem::take(&mut self.s.extra.snip) {
                    return self.out.push(Out::Snip);
                }
                self.s.extra.trouble = Some(why.clone());
                Told::Trouble("No se pudo capturar", why, View::Capture)
            }
            CaptureEvent::Translate(text) => return self.act_b(Do::Translate(text)),
            CaptureEvent::Color { color, text, copied, recent } => {
                self.s.extra.colors = recent;
                Told::Color(color, text, copied)
            }
            CaptureEvent::Codes(v) if v.is_empty() => Told::Trouble("No encontré ningún código", "Prueba acercándolo en la pantalla".into(), View::Capture),
            CaptureEvent::Codes(v) => {
                self.s.extra.codes = Some(v);
                self.open(View::Capture, false);
                // Da tiempo de llegar con el puntero.
                self.outside_since = Some(self.t + LINGER_CHOICE);
                return;
            }
            CaptureEvent::Starting => return self.s.extra.recording = Some(Recording::Starting),
            CaptureEvent::Recording(p) => return self.s.extra.recording = Some(Recording::On(p)),
            CaptureEvent::Recorded(r) => {
                self.s.extra.recording = None;
                let why = match r.end {
                    End::Asked => "",
                    End::DiskFull => " · se llenaba el disco",
                    End::SourceGone => " · se cerró lo que se grababa",
                    End::Broken => " · se interrumpió",
                    End::Suspended => " · se suspendió la PC",
                };
                let saved = Saved { path: r.path, thumb: None, detail: format!("{} · {}{why}", state_b::clock(r.duration), state_b::size(r.bytes)) };
                self.s.extra.last = Some(saved.clone());
                Told::Saved(saved)
            }
            CaptureEvent::RecordCancelled => return self.s.extra.recording = None,
            CaptureEvent::RecordFailed(why) => {
                self.s.extra.recording = None;
                self.s.extra.trouble = Some(why.clone());
                Told::Trouble("No se pudo grabar", why, View::Capture)
            }
            CaptureEvent::Failed(why) => {
                self.s.extra.trouble = Some(why.clone());
                Told::Trouble("No se pudo capturar", why, View::Capture)
            }
        };
        self.say(Notice::Extra(told));
    }
    /// Un aviso de captura ya dice que se copió: el del portapapeles no debe taparlo.
    pub(super) fn told_copy(&self) -> bool {
        matches!(&self.notice, Some((Notice::Extra(Told::Copied(_) | Told::Saved(_) | Told::Color(..)), _)))
    }

    // --- Avisos de los servicios ---

    pub(super) fn news_b(&mut self, n: NewsB) {
        let x = &mut self.s.extra;
        match n {
            NewsB::Capture(e) => self.captured(e),
            NewsB::Languages(l) => x.languages = l,
            NewsB::Pc(p) => x.pc = Some(p),
            NewsB::Colors(c) => {
                if x.colors.is_empty() {
                    x.colors = c;
                }
            }
            NewsB::Lyrics(f) => {
                if x.song.track.as_ref() == Some(&f.track) {
                    x.song.outcome = Some(f.outcome);
                }
            }
            NewsB::Likes(l) => x.likes = l,
            NewsB::Stations(l) => x.stations = l,
            NewsB::Searching(id) => (x.searching, x.found) = (Some(id), None),
            NewsB::Found(f) => {
                if x.searching == Some(f.id) {
                    (x.searching, x.found) = (None, Some(f.result));
                }
            }
            NewsB::Songs(s) => {
                if self.s.base.config.tools.music_folder.as_ref() == Some(&s.folder) {
                    (x.scanning, x.songs) = (false, Some(s.songs));
                }
            }
            NewsB::Player(p) => {
                let failed = p.error.filter(|_| x.player.error.is_none());
                x.player = p;
                if let Some(e) = failed.filter(|_| !(self.shell.open && self.shell.view == View::Media)) {
                    self.say(Notice::Extra(Told::Trouble("Se detuvo la música", e.message().into(), View::Media)));
                }
                // Windows puede avisar de la canción antes que el reproductor.
                self.follow_song(false);
            }
            NewsB::Sky(SkyEvent::Updated(k)) => {
                let c = &self.s.base.config;
                if c.tools.sky && c.place.as_ref() == Some(&k.place) {
                    (x.sky, x.sky_error) = (Some(k), None);
                }
            }
            NewsB::Sky(SkyEvent::Failed(e)) => x.sky_error = Some(e),
            NewsB::Translating(id) => (x.translation.waiting, x.translation.result) = (Some(id), None),
            NewsB::Translated(d) => {
                if x.translation.waiting == Some(d.id) {
                    (x.translation.waiting, x.translation.result) = (None, Some(d.result));
                }
            }
            NewsB::Chat(id, e) => match e {
                WebEvent::Shown | WebEvent::Hidden | WebEvent::Unloaded => x.chat = Some(id),
                WebEvent::Closed | WebEvent::Offline | WebEvent::Failed(_) => {
                    // El aviso puede ser del que se acaba de cambiar por otro.
                    x.chat.take_if(|c| *c == id);
                    self.order(Order::AboutChats);
                    if matches!(e, WebEvent::Failed(_)) {
                        self.say(Notice::NoBrowser);
                    }
                }
            },
            NewsB::Sessions(v) => {
                x.sessions = v;
                if std::mem::take(&mut x.tell_sessions) && !x.sessions.is_empty() {
                    self.say(Notice::Extra(Told::Trouble("Tus sesiones siguen aquí", "Puedes borrarlas en Chats".into(), View::Chats)));
                }
            }
            NewsB::Erased(id, done) => {
                x.erasing.retain(|e| *e != id);
                if !done {
                    self.say(Notice::Extra(Told::Trouble("No se borró la sesión", "Su navegador no termina de cerrarse. Prueba en un momento".into(), View::Chats)));
                }
            }
            NewsB::Voice(e) => self.heard(e),
            NewsB::Broken(why) => {
                self.s.extra.voice.ear = Ear::Idle;
                self.say(Notice::Extra(Told::Trouble("No se pudo", why.into(), View::Settings)));
            }
        }
    }

    // --- Voz ---

    /// Apretaron o soltaron. `key`: con el atajo, que `window` vigila mientras siga pulsado.
    pub fn listen(&mut self, on: bool, key: bool) {
        let v = &mut self.s.extra.voice;
        if v.held == on {
            return;
        }
        if on {
            if !self.s.base.config.tools.voice {
                return self.settings_for(Module::Voice);
            }
            *v = Voice { held: true, key, ear: Ear::Opening, said: None };
            // Un aviso taparía el punto del micrófono.
            self.notice = None;
        } else {
            (v.held, v.key) = (false, false);
        }
        self.dirty = true;
        self.order(Order::Listen(on));
    }
    pub(super) fn is_mic(k: &Kind) -> bool {
        matches!(k, Kind::Button(c) | Kind::Sort { cmd: c, .. } if *c == Cmd::Extra(Do::Listen))
    }
    fn heard(&mut self, e: VoiceEvent) {
        if !self.s.config.tools.voice {
            return self.s.extra.voice = Voice::default();
        }
        self.s.extra.voice.ear = match &e {
            VoiceEvent::Listening => Ear::Listening,
            VoiceEvent::Thinking => Ear::Thinking,
            _ => Ear::Idle,
        };
        match e {
            VoiceEvent::Listening | VoiceEvent::Thinking => {}
            VoiceEvent::Heard { id, number, .. } => match voice_b::meaning(&id, number, &self.s.config, &self.s.extra.programs) {
                Some(s) => {
                    let text = s.text();
                    // La captura da su propio aviso.
                    let quiet = s == Say::Shot;
                    self.obey_voice(s);
                    if !quiet {
                        self.show_said(text);
                    }
                }
                None => self.show_said("No te entendí".into()),
            },
            VoiceEvent::NotUnderstood => self.show_said("No te entendí".into()),
            VoiceEvent::Failed(e) => self.show_said(e.message().into()),
        }
    }
    fn show_said(&mut self, text: String) {
        if self.shell.open {
            self.s.extra.voice.said = Some((text, self.t + SAID));
        } else {
            self.say(Notice::Extra(Told::Heard(text)));
        }
    }
    fn obey_voice(&mut self, s: Say) {
        let playing = self.s.media.as_ref().map(|m| m.playing);
        match s {
            Say::Pause if playing == Some(true) => self.act(Action::PlayPause),
            Say::Play if playing == Some(false) => self.act(Action::PlayPause),
            Say::Pause | Say::Play => {}
            Say::Next => self.act(Action::Next),
            Say::Previous => self.act(Action::Previous),
            Say::Volume(by) => self.step_volume(by),
            Say::Mute if !self.s.audio.muted => self.act(Action::ToggleMute),
            Say::Mute => {}
            Say::Shot => self.act_b(Do::Screen),
            Say::Timer(n) => self.out.push(Out::Act(Action::AddTimer { secs: n as u64 * 60, text: String::new() })),
            Say::See(v) => {
                self.run(Cmd::Go(v));
                if self.pointer.is_none() {
                    self.outside_since = Some(self.t + LINGER_CHOICE);
                }
            }
            Say::Open => self.show(),
            Say::Close => self.close(),
            Say::Run(_, what) => {
                self.close();
                self.out.push(match what {
                    Launch::File(path) => Out::OpenFile(path),
                    Launch::App(id) => HubOut::OpenApp(id).into(),
                });
            }
        }
    }

    // --- Música ---

    /// Le dice al buscador de letras qué suena, si cambió. `again`: aunque sea lo mismo.
    pub(super) fn follow_song(&mut self, again: bool) {
        let track = self.s.media.as_ref().filter(|m| self.s.config.tools.lyrics && !m.title.is_empty()).map(|m| Track { title: m.title.clone(), artist: m.artist.clone(), duration: m.duration, app: self.s.extra.playing_app(m).into(), kind: m.kind });
        let song = &mut self.s.extra.song;
        if again || song.track != track {
            let had = song.track.is_some();
            (song.track, song.outcome) = (track.clone(), None);
            if had || track.is_some() {
                self.order(Order::Track(track));
            }
        }
    }
    fn scan(&mut self, again: bool) {
        let Some(folder) = self.s.config.tools.music_folder.clone() else { return };
        let x = &mut self.s.extra;
        if x.tab == MusicTab::Files && !x.scanning && (again || x.songs.is_none()) {
            x.scanning = true;
            self.order(Order::Scan(folder));
        }
    }
    fn play_from(&mut self, i: usize) {
        use islet_online::player::MAX_LIST;
        let list = &self.s.extra.matching;
        if i < list.len() {
            // Con más de las que caben en la lista del reproductor, las que siguen a la elegida.
            let from = if list.len() > MAX_LIST { i.min(list.len() - MAX_LIST) } else { 0 };
            let songs = list[from..(from + MAX_LIST).min(list.len())].to_vec();
            self.order(Order::PlayFiles(songs, i - from));
        }
    }
    fn match_songs(&mut self) {
        let Some(songs) = self.s.extra.songs.clone() else { return };
        let key = (self.ui.text(FieldId::Song), Arc::as_ptr(&songs) as usize);
        if self.s.extra.matched != key {
            let folder = self.s.config.tools.music_folder.clone().unwrap_or_default();
            self.s.extra.matching = if key.0.trim().is_empty() { songs } else { Arc::new(library::search(&songs, &folder, &key.0).into_iter().cloned().collect()) };
            self.s.extra.matched = key;
            self.dirty = true;
        }
    }

    // --- Traducción ---

    pub fn to_translate(&self) -> String {
        let q = &self.s.extra.translation;
        if q.source.is_empty() { self.ui.text(FieldId::Translate).trim().to_owned() } else { q.source.clone() }
    }

    // --- Puntos de paso de `App` ---

    pub(super) fn opened(&mut self, v: View) {
        match v {
            View::Capture if self.s.extra.languages.is_empty() => self.order(Order::AboutCapture),
            View::Media => {
                self.order(Order::AboutMusic);
                self.scan(false);
            }
            View::Chats => self.order(Order::AboutChats),
            View::Weather => self.freshen_sky(),
            // Sus emisoras guardadas también son órdenes.
            View::Command if self.s.config.tools.radio => self.order(Order::AboutMusic),
            View::Settings => self.about_pc(self.ui.section),
            _ => {}
        }
        // Un aviso de privacidad a medias no espera en otra vista.
        self.s.extra.asking = None;
    }
    /// En la Revisión se vuelve a mirar qué trae Windows: quizá se acaba de instalar.
    pub(super) fn about_pc(&mut self, s: Section) {
        if s == Section::Review {
            self.order(Order::AboutPc);
        }
    }
    /// Pide otra vez el clima ampliado si ya es viejo o falló.
    pub fn freshen_sky(&mut self) {
        let x = &self.s.extra;
        let old = x.sky.as_ref().is_none_or(|k| self.unix_now() as i64 - k.observed_at > OLD_SKY);
        if self.s.config.tools.sky && !self.s.config.offline && old && (x.sky.is_some() || x.sky_error.is_some()) {
            self.order(Order::RefreshSky);
        }
    }
    pub(super) fn configured(&mut self, old: &Config) {
        let (c, x) = (&self.s.base.config, &mut self.s.extra);
        let (t, was) = (&c.tools, &old.tools);
        if !t.sky || c.place != old.place {
            (x.sky, x.sky_error) = (None, None);
        }
        if !t.radio || c.offline {
            (x.searching, x.found) = (None, None);
        }
        if (!t.translate || c.offline || t.translate_to != was.translate_to) && (x.translation.waiting.is_some() || x.translation.result.is_some()) {
            (x.translation.waiting, x.translation.result) = (None, None);
            self.out.push(Out::Extra(Order::StopTranslating));
        }
        if !t.chats || c.offline {
            x.chat = None;
        }
        if !t.voice {
            (x.voice, x.programs) = Default::default();
        }
        if t.music_folder != was.music_folder {
            (x.songs, x.scanning, x.matching, x.matched) = (None, false, Default::default(), Default::default());
        }
        let lyrics = (t.lyrics, t.lyrics_browsers, c.offline) != (was.lyrics, was.lyrics_browsers, old.offline);
        self.scan(false);
        if lyrics && !self.s.config.offline {
            self.follow_song(true);
        }
    }
    pub(super) fn chosen_b(&mut self, what: Choose, folder: PathBuf) {
        let mut c = self.s.config.clone();
        *match what {
            Choose::Images => &mut c.tools.images,
            Choose::Videos => &mut c.tools.videos,
            _ => &mut c.tools.music_folder,
        } = Some(folder);
        self.configure(c);
        self.scan(true);
    }
    pub(super) fn update_b(&mut self) {
        let t = self.t;
        let x = &mut self.s.extra;
        if x.voice.said.take_if(|s| t >= s.1).is_some() | x.copied.take_if(|s| t >= s.1).is_some() {
            self.dirty = true;
        }
        if self.shell.open && self.shell.view == View::Media {
            self.match_songs();
        }
    }
    /// Escribir sin haber elegido campo, según lo que se esté viendo.
    pub(super) fn typing_into(&self) -> Option<FieldId> {
        let (c, x) = (&self.s.config, &self.s.extra);
        match (self.shell.view, x.tab) {
            _ if !self.shell.open => None,
            (View::Translate, _) if c.tools.translate && !c.offline && x.translation.source.is_empty() => Some(FieldId::Translate),
            (View::Media, MusicTab::Radio) if c.tools.radio && !c.offline => Some(FieldId::Station),
            (View::Media, MusicTab::Files) if x.songs.is_some() => Some(FieldId::Song),
            _ => None,
        }
    }
    pub(super) fn waits_b(&self, view: View) -> bool {
        use islet_online::player::Status;
        let x = &self.s.extra;
        match view {
            View::Media => match x.tab {
                MusicTab::Playing | MusicTab::Likes => false,
                MusicTab::Radio => x.searching.is_some() || x.player.status == Status::Opening,
                MusicTab::Files => x.scanning && x.songs.is_none(),
            },
            View::Translate => x.translation.waiting.is_some(),
            _ => false,
        }
    }
    /// Segundos hasta que cambia el renglón que se canta, si se está viendo.
    pub(super) fn next_line(&self) -> Option<f32> {
        let (c, x) = (&self.s.config, &self.s.extra);
        let seen = if self.shell.open { self.shell.view == View::Media && x.tab == MusicTab::Playing && x.show_lyrics } else { c.tools.lyrics_compact && !c.tucked && self.live.0 == crate::activity::Live::Music };
        let m = self.s.media.as_ref().filter(|m| seen && m.playing)?;
        let at = media::position(m, Instant::now());
        x.lyrics().filter(|l| l.synced)?.next_change(at).map(|t| t.saturating_sub(at).as_secs_f32() + 0.01)
    }
    pub(super) fn next_logic_b(&self) -> f32 {
        let x = &self.s.extra;
        let until = |t: Option<f64>| t.map_or(f32::INFINITY, |t| (t - self.t).max(0.001) as f32);
        // Soltar un atajo no avisa: solo mientras se mantiene, se mira.
        let key = if x.voice.key { 0.03 } else { f32::INFINITY };
        until(x.voice.said.as_ref().map(|s| s.1)).min(until(x.copied.as_ref().map(|c| c.1))).min(key)
    }
}

#[cfg(test)]
#[path = "app_b_tests.rs"]
mod tests;
