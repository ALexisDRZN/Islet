//! Ajustes de captura, música, traducción, clima ampliado, chats y voz: `Config::tools`. Todo lo que abre conexiones o
//! el micrófono nace apagado, y un valor dañado lo deja apagado.
use crate::config::LIST_MAX;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// Cómo se copia un color del cuentagotas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorText { #[default] Hex, Rgb, Hsl }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    /// Guardar y copiar la captura sin pasar por el editor.
    pub direct: bool,
    /// Carpetas elegidas; sin ellas, Imágenes y Videos.
    pub images: Option<PathBuf>,
    pub videos: Option<PathBuf>,
    pub color_text: ColorText,
    /// Idioma para leer texto, como "es-MX". Vacío: los del usuario.
    pub ocr_language: String,
    /// 60 cuadros por segundo en vez de 30.
    pub fast_video: bool,
    pub record_cursor: bool,
    pub record_sound: bool,
    pub record_mic: bool,

    pub lyrics: bool,
    /// También con lo que suena en un navegador.
    pub lyrics_browsers: bool,
    /// El renglón que se canta, en la isla compacta.
    pub lyrics_compact: bool,
    pub radio: bool,
    pub music_folder: Option<PathBuf>,
    /// Volumen del reproductor propio, en tanto por ciento.
    pub player_volume: u8,

    pub sky: bool,

    pub translate: bool,
    /// Código del idioma al que se traduce.
    pub translate_to: String,

    pub chats: bool,
    pub voice: bool,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            direct: false, images: None, videos: None, color_text: ColorText::Hex, ocr_language: String::new(), fast_video: false, record_cursor: true, record_sound: false, record_mic: false,
            lyrics: false, lyrics_browsers: false, lyrics_compact: false, radio: false, music_folder: None, player_volume: 60,
            sky: false, translate: false, translate_to: "es".into(), chats: false, voice: false,
        }
    }
}
impl Tools {
    /// (lo que se pudo leer, si se entendió completo). Un campo malo no se lleva a los demás.
    pub(crate) fn read(mut v: Map<String, Value>) -> (Self, bool) {
        fn take<T: DeserializeOwned>(v: &mut Map<String, Value>, key: &str, to: &mut T, whole: &mut bool) {
            match v.remove(key).map(serde_json::from_value) {
                Some(Ok(t)) => *to = t,
                Some(Err(_)) => *whole = false,
                None => {}
            }
        }
        let (mut t, mut whole) = (Self::default(), true);
        macro_rules! fields { ($($f:ident),+ $(,)?) => { $(take(&mut v, stringify!($f), &mut t.$f, &mut whole);)+ } }
        fields!(direct, images, videos, color_text, ocr_language, fast_video, record_cursor, record_sound, record_mic, lyrics, lyrics_browsers, lyrics_compact, radio, music_folder, player_volume, sky, translate, translate_to, chats, voice);
        (t, whole)
    }
    pub(crate) fn tidy(&mut self) {
        self.player_volume = self.player_volume.min(100);
        for p in [&mut self.images, &mut self.videos, &mut self.music_folder] {
            p.take_if(|p| !p.is_absolute());
        }
        for s in [&mut self.ocr_language, &mut self.translate_to] {
            if s.len() > LIST_MAX || s.chars().any(|c| !c.is_ascii_alphanumeric() && c != '-') {
                s.clear();
            }
        }
        if self.translate_to.is_empty() {
            self.translate_to = "es".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(s: &str) -> (Tools, bool) {
        let (mut t, whole) = Tools::read(serde_json::from_str(s).unwrap());
        t.tidy();
        (t, whole)
    }
    #[test]
    fn ida_y_vuelta_y_nada_encendido_de_fabrica() {
        let d = Tools::default();
        assert!(!(d.lyrics || d.lyrics_browsers || d.radio || d.sky || d.translate || d.chats || d.voice || d.record_sound || d.record_mic));
        // Sin `..`: un campo nuevo no compila aquí hasta añadirlo también a `read`.
        let mine = Tools {
            direct: true, images: Some(r"D:\Fotos".into()), videos: Some(r"D:\Videos".into()), color_text: ColorText::Hsl, ocr_language: "es-MX".into(), fast_video: true, record_cursor: false, record_sound: true, record_mic: true,
            lyrics: true, lyrics_browsers: true, lyrics_compact: true, radio: true, music_folder: Some(r"D:\Música".into()), player_volume: 35,
            sky: true, translate: true, translate_to: "zh-CN".into(), chats: true, voice: true,
        };
        assert_eq!(read(&serde_json::to_string(&mine).unwrap()), (mine, true));
        assert_eq!(read("{}"), (d, true));
    }
    #[test]
    fn un_valor_roto_apaga_solo_lo_suyo() {
        let (t, whole) = read(r#"{"lyrics":"sí","radio":1,"record_mic":null,"chats":true,"player_volume":250,"images":"relativa","translate_to":"en&x=1","ocr_language":7,"direct":true}"#);
        assert!(!whole);
        assert_eq!(t, Tools { chats: true, direct: true, player_volume: 100, ..Tools::default() });
    }
}
