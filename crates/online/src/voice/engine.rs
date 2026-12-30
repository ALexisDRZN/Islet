//! Reconocedor de voz de Windows (el de OneCore, con SAPI dentro del propio proceso) con una lista cerrada de frases.
//! Recibe audio ya grabado en memoria: aquí no se abre el micrófono.
use std::time::{Duration, Instant};
use windows::{
    core::{w, IUnknown, Interface, Result, GUID, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WAIT_OBJECT_0},
        Media::{
            Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM},
            Speech::*,
        },
        System::{
            Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
            Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ},
            Threading::WaitForSingleObject,
        },
        UI::Shell::SHCreateMemStream,
    },
};

/// Formato que piden los reconocedores de Windows: 16 kHz, 16 bits, un canal.
pub const RATE: u32 = 16_000;
pub fn format() -> WAVEFORMATEX {
    WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 }
}
const FORMAT_WAVE: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

/// Las clases de SAPI que viajan con las voces y reconocedores de Windows 10 y 11. Las de siempre (`sapi.dll`) no
/// abren estos motores, y para ellas en español no hay ninguno instalado.
const RECOGNIZER: GUID = GUID::from_u128(0x8a44ffb7_8140_432f_bec5_1b5ff725bac8);
const TOKEN: GUID = GUID::from_u128(0x9ff65b15_f7b4_4858_bfe6_db2083dedf68);
const STREAM: GUID = GUID::from_u128(0x0dd1b55e_2eb8_42e2_b8d0_f11594a29477);
const RULE: PCWSTR = w!("orden");
/// Lo que se espera la respuesta una vez leído el audio. Sin ninguna frase, el motor no avisa.
const DECISION: Duration = Duration::from_millis(1500);
const ROOT: &str = r"SOFTWARE\Microsoft\Speech_OneCore\Recognizers\Tokens";

/// Un reconocedor instalado en Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recognizer {
    pub(crate) id: String,
    pub(crate) lang: u16,
    /// "es", "en"…
    pub language: String,
    pub name: String,
}

struct Key(HKEY);
impl Key {
    fn open(path: &str) -> Option<Self> {
        let mut k = HKEY::default();
        // SAFETY: la cadena vive durante la llamada; la clave se cierra en Drop.
        (unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, KEY_READ, &mut k) } == ERROR_SUCCESS).then_some(Self(k))
    }
    fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut b = [0u16; 256];
            let mut n = b.len() as u32;
            // SAFETY: `n` lleva la capacidad del búfer.
            let r = unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) };
            if r == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&b[..n as usize]));
            } else if r == ERROR_NO_MORE_ITEMS || i > 64 {
                break;
            }
        }
        out
    }
    fn text(&self, sub: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut b = [0u16; 512];
        let mut n = std::mem::size_of_val(&b) as u32;
        // SAFETY: `n` son los bytes del búfer; RegGetValueW siempre termina en cero.
        let r = unsafe { RegGetValueW(self.0, sub, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
        (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]))
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: es nuestra y se cierra una vez.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// Lista los reconocedores instalados leyendo el registro: ni carga motores ni toca el micrófono.
pub fn installed() -> Vec<Recognizer> {
    let Some(root) = Key::open(ROOT) else { return Vec::new() };
    let mut all: Vec<_> = root
        .names()
        .into_iter()
        .filter_map(|n| {
            let key = Key::open(&format!(r"{ROOT}\{n}"))?;
            let lang = key.text(w!("Attributes"), w!("Language"))?;
            let lang = u16::from_str_radix(lang.split(';').next()?, 16).ok()?;
            Some(Recognizer { id: format!(r"HKEY_LOCAL_MACHINE\{ROOT}\{n}"), lang, language: primary(lang)?.into(), name: key.text(PCWSTR::null(), PCWSTR::null()).unwrap_or(n) })
        })
        .collect();
    all.sort_by_key(|r| r.language != "es");
    all
}
fn primary(lang: u16) -> Option<&'static str> {
    Some(match lang & 0x3FF {
        0x04 => "zh", 0x07 => "de", 0x09 => "en", 0x0A => "es", 0x0C => "fr", 0x10 => "it", 0x11 => "ja", 0x16 => "pt",
        _ => return None,
    })
}

pub struct Match {
    pub index: usize,
    /// De la frase completa, 0..1.
    pub confidence: f32,
}

/// Motor cargado con sus frases. Vive en un solo hilo con COM iniciado.
pub struct Engine {
    context: ISpRecoContext,
    // Orden de cierre: primero la gramática, luego el contexto y al final el reconocedor.
    grammar: ISpRecoGrammar,
    recognizer: ISpRecognizer,
}
impl Engine {
    pub fn load(which: &Recognizer, phrases: &[String]) -> Result<Self> {
        // SAFETY: llamadas COM normales; las cadenas viven durante cada una.
        unsafe {
            let token: ISpObjectToken = CoCreateInstance(&TOKEN, None, CLSCTX_INPROC_SERVER)?;
            token.SetId(PCWSTR::null(), &HSTRING::from(&which.id), false)?;
            let recognizer: ISpRecognizer = CoCreateInstance(&RECOGNIZER, None, CLSCTX_INPROC_SERVER)?;
            recognizer.SetRecognizer(&token)?;
            let context = recognizer.CreateRecoContext()?;
            context.SetNotifyWin32Event()?;
            let events = interest(&[SPEI_RECOGNITION, SPEI_FALSE_RECOGNITION]);
            context.SetInterest(events, events)?;
            let grammar = context.CreateGrammar(1)?;
            // Sin decirle antes el idioma, OneCore rechaza la gramática.
            grammar.ResetGrammar(which.lang)?;
            let mut start = SPSTATEHANDLE::default();
            grammar.GetRule(RULE, 1, (SPRAF_TopLevel.0 | SPRAF_Active.0) as u32, true, &mut start)?;
            for (i, p) in phrases.iter().enumerate() {
                let info = SPPROPERTYINFO { pszName: w!("n"), ulId: i as u32, ..Default::default() };
                grammar.AddWordTransition(start, SPSTATEHANDLE::default(), &HSTRING::from(p), w!(" "), SPWT_LEXICAL, 1.0, &info)?;
            }
            grammar.Commit(0)?;
            Ok(Self { context, grammar, recognizer })
        }
    }

    /// Busca una de las frases en el audio. `None`: no se dijo ninguna.
    pub fn recognize(&self, audio: &[i16]) -> Result<Option<Match>> {
        // El silencio alrededor le dice al motor dónde empieza y acaba la frase.
        let bytes: Vec<u8> = vec![0; RATE as usize / 2].into_iter().chain(audio.iter().flat_map(|s| s.to_le_bytes())).chain(vec![0; RATE as usize * 3 / 2]).collect();
        // SAFETY: SHCreateMemStream copia el audio; todo lo demás son llamadas COM con punteros locales.
        unsafe {
            let memory = SHCreateMemStream(Some(&bytes)).ok_or_else(windows::core::Error::from_thread)?;
            let stream: ISpStream = CoCreateInstance(&STREAM, None, CLSCTX_INPROC_SERVER)?;
            stream.SetBaseStream(&memory, &FORMAT_WAVE, &format())?;
            self.recognizer.SetInput(&stream, true)?;
            self.grammar.SetRuleState(RULE, std::ptr::null_mut(), SPRS_ACTIVE)?;
            // Vuelve cuando el motor ya consumió casi todo el audio.
            self.recognizer.SetRecoState(SPRST_ACTIVE)?;
            let found = self.wait(Instant::now() + DECISION);
            let _ = self.recognizer.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
            let _ = self.recognizer.SetInput(None, true);
            found
        }
    }

    unsafe fn wait(&self, until: Instant) -> Result<Option<Match>> {
        loop {
            let (mut e, mut n) = (SPEVENT::default(), 0);
            self.context.GetEvents(1, &mut e, &mut n)?;
            if n == 0 {
                let left = until.saturating_duration_since(Instant::now());
                if WaitForSingleObject(self.context.GetNotifyEventHandle(), left.as_millis() as u32) != WAIT_OBJECT_0 {
                    return Ok(None);
                }
                continue;
            }
            let (id, kind) = (e._bitfield & 0xFFFF, e._bitfield >> 16);
            // El aviso trae una referencia prestada como puntero: se recoge para que se suelte sola.
            let object = (kind == SPET_LPARAM_IS_OBJECT.0 && e.lParam.0 != 0).then(|| IUnknown::from_raw(e.lParam.0 as *mut _));
            if id == SPEI_RECOGNITION.0 {
                return Ok(object.and_then(|o| o.cast::<ISpRecoResult>().ok()).and_then(|r| read(&r)));
            }
            if id == SPEI_FALSE_RECOGNITION.0 {
                return Ok(None);
            }
        }
    }
}
unsafe fn read(r: &ISpRecoResult) -> Option<Match> {
    let phrase = r.GetPhrase().ok()?;
    let p = (*phrase).Base.pProperties;
    let m = (!p.is_null()).then(|| Match { index: (*p).Anonymous.ulId as usize, confidence: (*phrase).Base.Rule.SREngineConfidence });
    CoTaskMemFree(Some(phrase.cast()));
    m
}
fn interest(ids: &[SPEVENTENUM]) -> u64 {
    // Los bits 30 y 33 van siempre encendidos: así lo exige SAPI (SPFEI_FLAGCHECK).
    ids.iter().fold(1 << 30 | 1 << 33, |m, e| m | 1u64 << e.0)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::{
        Media::SpeechSynthesis::SpeechSynthesizer,
        Storage::Streams::DataReader,
        Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
    };

    /// Una frase dicha por la voz de Windows, en memoria y sin sonar.
    pub fn say(text: &str, language: &str) -> Option<Vec<i16>> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let voice = SpeechSynthesizer::AllVoices().ok()?.into_iter().find(|v| v.Language().is_ok_and(|l| l.to_string_lossy().starts_with(language)))?;
        let s = SpeechSynthesizer::new().ok()?;
        s.SetVoice(&voice).ok()?;
        let stream = s.SynthesizeTextToStreamAsync(&HSTRING::from(text)).ok()?.join().ok()?;
        let size = stream.Size().ok()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        reader.LoadAsync(size).ok()?.join().ok()?;
        let mut b = vec![0u8; size as usize];
        reader.ReadBytes(&mut b).ok()?;
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), RATE);
        let data = b.windows(4).position(|w| w == b"data")? + 8;
        Some(b[data..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect())
    }
}
