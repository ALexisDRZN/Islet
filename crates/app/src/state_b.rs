//! Estado de captura, música propia, letra, clima ampliado, traducción, chats de IA y voz: `State::extra`.
use islet_capture::{Code, ColorFormat, OcrLanguage, Progress, Rgb};
use islet_core::{tools::{ColorText, Tools}, MediaKind, MediaState, Pixels};
use islet_gfx::Icon;
use islet_online::{
    chats, favorites::Liked, library::Song, lyrics::{self, Lyrics, Outcome, Track}, player::PlayerState, radio::{self, Station}, sky::{self, Sky}, translate::{self, TranslateError, Translation}, voice, Problem,
};
use std::{path::PathBuf, sync::Arc};

/// Lo que nace apagado porque abre conexiones o el micrófono. Encenderlo pasa siempre por su aviso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Lyrics,
    /// La letra también con lo que suena en un navegador.
    Browsers,
    Radio,
    Sky,
    Translate,
    Chats,
    Voice,
}
impl Module {
    pub const ALL: [Module; 7] = [Module::Lyrics, Module::Browsers, Module::Radio, Module::Sky, Module::Translate, Module::Chats, Module::Voice];
    pub fn field(self, t: &mut Tools) -> &mut bool {
        match self {
            Module::Lyrics => &mut t.lyrics,
            Module::Browsers => &mut t.lyrics_browsers,
            Module::Radio => &mut t.radio,
            Module::Sky => &mut t.sky,
            Module::Translate => &mut t.translate,
            Module::Chats => &mut t.chats,
            Module::Voice => &mut t.voice,
        }
    }
    pub fn on(self, t: &Tools) -> bool {
        *self.field(&mut t.clone())
    }
    pub fn title(self) -> &'static str {
        match self {
            Module::Lyrics => "Letra de las canciones",
            Module::Browsers => "Letra también en el navegador",
            Module::Radio => "Radio por internet",
            Module::Sky => "Clima ampliado",
            Module::Translate => "Traducción",
            Module::Chats => "Chats de IA",
            Module::Voice => "Órdenes de voz",
        }
    }
    /// Con quién habla.
    pub fn who(self) -> &'static str {
        match self {
            Module::Lyrics | Module::Browsers => "Busca en lrclib.net",
            Module::Radio => "Directorio radio-browser.info",
            Module::Sky => "UV, aire, sol y luna, de Open-Meteo",
            Module::Translate => "Con MyMemory, que guarda los textos",
            Module::Chats => "Las páginas de cada empresa",
            Module::Voice => "Dentro de esta PC, al mantener pulsado",
        }
    }
    /// Qué implica. Se enseña entero antes de encenderlo.
    pub fn privacy(self) -> &'static str {
        match self {
            Module::Lyrics => lyrics::PRIVACY,
            Module::Browsers => lyrics::PRIVACY_BROWSERS,
            Module::Radio => radio::PRIVACY,
            Module::Sky => sky::PRIVACY,
            Module::Translate => translate::PRIVACY,
            Module::Chats => chats::PRIVACY,
            Module::Voice => voice::PRIVACY,
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Module::Lyrics | Module::Browsers => Icon::Text,
            Module::Radio => Icon::Radio,
            Module::Sky => Icon::Sun,
            Module::Translate => Icon::Translate,
            Module::Chats => Icon::Chat,
            Module::Voice => Icon::Voice,
        }
    }
}

/// Pestañas de Música.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicTab {
    #[default]
    Playing,
    Radio,
    Files,
    Likes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Recording {
    /// Se eligió qué grabar y Windows está preparando el video.
    Starting,
    On(Progress),
}
/// Lo último que se guardó: una captura o un video.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    pub thumb: Option<Arc<Pixels>>,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Lyric {
    pub track: Option<Track>,
    /// None: buscando.
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Debug, Default)]
pub struct Translating {
    /// Texto que llegó de otra parte (una captura, el portapapeles). Vacío: se usa el campo.
    pub source: String,
    pub waiting: Option<u64>,
    pub result: Option<Result<Translation, TranslateError>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Ear {
    #[default]
    Idle,
    /// Pulsado; el micrófono se está abriendo.
    Opening,
    Listening,
    Thinking,
}
#[derive(Clone, Debug, Default)]
pub struct Voice {
    /// Sigue pulsado, y si fue con el atajo.
    pub held: bool,
    pub key: bool,
    pub ear: Ear,
    /// Lo que se entendió, y hasta cuándo se enseña.
    pub said: Option<(String, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Extra {
    /// Aviso de privacidad abierto, esperando «Encender» o «Ahora no».
    pub asking: Option<Module>,

    pub recording: Option<Recording>,
    pub last: Option<Saved>,
    pub colors: Vec<Rgb>,
    pub codes: Option<Vec<Code>>,
    pub trouble: Option<String>,
    /// Si el selector no abre, usar el recorte de Windows.
    pub snip: bool,
    /// Texto recién copiado con un botón, para confirmarlo.
    pub copied: Option<(String, f64)>,
    pub languages: Vec<OcrLanguage>,

    pub tab: MusicTab,
    pub song: Lyric,
    pub show_lyrics: bool,
    pub likes: Vec<Liked>,
    pub stations: Vec<Station>,
    pub searching: Option<u64>,
    pub found: Option<Result<Vec<Station>, Problem>>,
    pub scanning: bool,
    pub songs: Option<Arc<Vec<Song>>>,
    /// Las que coinciden con lo escrito en el buscador, y con qué se calculó: son miles y no se repasan en cada cuadro.
    pub matching: Arc<Vec<Song>>,
    pub matched: (String, usize),
    pub player: PlayerState,

    pub sky: Option<Arc<Sky>>,
    pub sky_error: Option<Problem>,

    pub translation: Translating,

    /// Chat abierto, a la vista u oculto.
    pub chat: Option<&'static str>,
    /// Los que guardan una sesión en esta PC.
    pub sessions: Vec<&'static str>,
    pub erasing: Vec<&'static str>,
    /// Se apagaron los chats: si quedan sesiones en el disco, hay que decirlo.
    pub tell_sessions: bool,

    pub voice: Voice,
    /// Programas de esta PC que se pueden abrir por voz. Solo con ella encendida.
    pub programs: Arc<Vec<islet_watch::App>>,

    /// Lo que Windows trae, para la Revisión. None: todavía no se preguntó.
    pub pc: Option<Pc>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pc {
    /// Reconocedor de voz en español.
    pub voice: bool,
    /// Codificador de video.
    pub encoder: bool,
    /// WebView2, para el navegador y los chats.
    pub web: bool,
}
impl Extra {
    /// La letra de lo que suena, si se encontró.
    pub fn lyrics(&self) -> Option<&Arc<Lyrics>> {
        match &self.song.outcome {
            Some(Outcome::Found(l)) => Some(l),
            _ => None,
        }
    }
    /// El programa que suena, para la letra. Windows llama «Islet» tanto a su reproductor como a su navegador y sus chats:
    /// solo es el reproductor si toca un archivo con ese mismo título.
    pub fn playing_app<'a>(&self, m: &'a MediaState) -> &'a str {
        let own = m.app.eq_ignore_ascii_case("islet") && m.kind == MediaKind::Music && self.player.source.is_some() && self.player.title.trim() == m.title;
        if own { lyrics::OWN_PLAYER } else { &m.app }
    }
    pub fn likes_it(&self, title: &str, artist: &str) -> bool {
        self.likes.iter().any(|l| l.title == title && l.artist == artist)
    }
}

pub fn color_format(t: ColorText) -> ColorFormat {
    match t {
        ColorText::Hex => ColorFormat::Hex,
        ColorText::Rgb => ColorFormat::Rgb,
        ColorText::Hsl => ColorFormat::Hsl,
    }
}
/// "0:32" o "1:04:09".
pub fn clock(d: std::time::Duration) -> String {
    crate::fmt::track(d.as_secs())
}
/// "840 KB", "12.4 MB", "1.3 GB".
pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1e6 => format!("{:.0} KB", (b / 1e3).max(1.0)),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.1} GB", b / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn todo_nace_apagado_y_con_su_aviso() {
        let mut t = Tools::default();
        for m in Module::ALL {
            assert!(!m.on(&t), "{m:?}");
            assert!(m.privacy().len() > 80 && !m.title().is_empty() && !m.who().is_empty());
            *m.field(&mut t) = true;
            assert!(m.on(&t));
        }
        assert!(Module::Translate.privacy().contains("guarda") && Module::Translate.privacy().contains("un solo envío"));
    }
    #[test]
    fn tamanos() {
        assert_eq!([0, 840_000, 12_400_000, 1_300_000_000].map(size), ["1 KB", "840 KB", "12.4 MB", "1.3 GB"]);
        assert_eq!(clock(std::time::Duration::from_secs(3849)), "1:04:09");
    }
}
