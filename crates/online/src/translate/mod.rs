//! Traducción de un texto que el usuario manda a propósito, con MyMemory (api.mymemory.translated.net). Un texto es una
//! sola petición: lo que no quepa no se envía. El idioma se detecta en la PC. Correos, enlaces y números largos no se envían: se quedan aquí y se vuelven a poner en su sitio.
//!
//! ```no_run
//! let t = islet_online::translate::Translator::start(std::sync::Arc::new(|done| { let _ = done; }))?;
//! let id = t.translate("The library opens at nine", None); // a español
//! # Ok::<(), std::io::Error>(())
//! ```
mod detect;
mod split;

use crate::{
    problem::{guarded, https, Problem, Transport},
    worker::{Turn, Worker},
};
pub use detect::detect;
use islet_net::{encode, Fail, NetError};
use serde::Deserialize;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        Arc,
    },
};

pub const PRIVACY: &str = "Al pulsar Traducir, ese texto (y nada más) viaja a MyMemory, un servicio de la empresa italiana Translated, que lo guarda a largo plazo y puede usarlo para mejorar el servicio. \
Como en toda conexión, también ve tu dirección IP. Correos, enlaces y números largos no se envían, pero nombres y direcciones sí: no traduzcas nada privado. Cada texto es un solo envío, de unas 450 letras como mucho.";

/// Lo que cabe en un texto, contado como `size`.
pub const LIMIT: usize = split::MAX_BYTES;
/// Cuánto ocupa de `LIMIT` lo que se enviaría: los acentos cuentan doble y las letras chinas o japonesas, triple.
pub fn size(text: &str) -> usize {
    split::pack(text).send.len()
}
/// El comienzo del texto que cabe, cortado al final de una frase si se puede.
pub fn fitting(text: &str) -> &str {
    split::first_part(text)
}
const HOST: &str = "api.mymemory.translated.net";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateError {
    Empty,
    TooLong,
    /// Demasiado corto o mezclado para saber en qué idioma está.
    UnknownLanguage,
    /// Ya estaba en el idioma pedido: no se envió nada.
    SameLanguage,
    /// Se acabó lo que el servicio regala por día.
    DailyLimit,
    Service(Problem),
}
impl TranslateError {
    pub fn message(self) -> &'static str {
        match self {
            TranslateError::Empty => "No hay texto que traducir",
            TranslateError::TooLong => "El texto es muy largo para un solo envío",
            TranslateError::UnknownLanguage => "No se reconoce el idioma: prueba con una frase más larga",
            TranslateError::SameLanguage => "El texto ya está en ese idioma",
            TranslateError::DailyLimit => "Se acabó la traducción gratuita de hoy; vuelve mañana",
            TranslateError::Service(p) => p.message(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Translation {
    pub text: String,
    /// Códigos: "en", "es", "zh-CN"… Para mostrarlos, `language_name`.
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// El que devolvió `translate`.
    pub id: u64,
    pub result: Result<Translation, TranslateError>,
}

/// Idiomas que se ofrecen como destino.
pub const LANGUAGES: [(&str, &str); 14] = [
    ("es", "español"), ("en", "inglés"), ("fr", "francés"), ("pt", "portugués"), ("it", "italiano"), ("de", "alemán"), ("ca", "catalán"),
    ("ja", "japonés"), ("ko", "coreano"), ("zh-CN", "chino"), ("ru", "ruso"), ("ar", "árabe"), ("pl", "polaco"), ("nl", "neerlandés"),
];
pub fn language_name(code: &str) -> &str {
    LANGUAGES.iter().find(|l| l.0 == code).map_or(code, |l| l.1)
}

#[derive(Clone)]
struct Job {
    id: u64,
    text: String,
    to: String,
}
/// Traduce solo cuando se le pide. Un texto nuevo cancela al anterior, que se queda sin respuesta.
pub struct Translator {
    worker: Worker<Job>,
    next: AtomicU64,
}
impl Translator {
    pub fn start(callback: Arc<dyn Fn(Done) + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with(callback, https(512 << 10))
    }
    fn start_with(callback: Arc<dyn Fn(Done) + Send + Sync>, net: Transport) -> std::io::Result<Self> {
        let worker = Worker::spawn("islet-traducir", move |job: &Job, turn| {
            let result = guarded(|| run(&net, job, turn)).unwrap_or(Err(Some(TranslateError::Service(Problem::BadResponse))));
            match result {
                Ok(t) => callback(Done { id: job.id, result: Ok(t) }),
                Err(Some(e)) => callback(Done { id: job.id, result: Err(e) }),
                Err(None) => {}
            }
            None
        })?;
        Ok(Self { worker, next: AtomicU64::new(1) })
    }
    /// `to`: código de `LANGUAGES`; `None` = español.
    pub fn translate(&self, text: &str, to: Option<&str>) -> u64 {
        let id = self.next.fetch_add(1, SeqCst);
        self.worker.set(Some(Job { id, text: text.into(), to: to.unwrap_or("es").into() }));
        id
    }
    /// Corta la traducción en curso.
    pub fn cancel(&self) {
        self.worker.set(None);
    }
}

/// `Err(None)`: cancelada.
fn run(net: &Transport, job: &Job, turn: &Turn) -> Result<Translation, Option<TranslateError>> {
    let packed = split::pack(&job.text);
    if !packed.has_words() {
        return Err(Some(TranslateError::Empty));
    }
    if packed.send.len() > LIMIT {
        return Err(Some(TranslateError::TooLong));
    }
    let from = detect(&job.text).ok_or(TranslateError::UnknownLanguage)?;
    if from == job.to {
        return Err(Some(TranslateError::SameLanguage));
    }
    let path = format!("/get?q={}&langpair={}%7C{}", encode(&packed.send), encode(&from), encode(&job.to));
    let body = net(HOST, &path, &|| turn.cancelled()).map_err(|e| match e {
        Fail::Cancelled => None,
        Fail::Error(NetError::RateLimited) => Some(TranslateError::DailyLimit),
        Fail::Error(e) => Some(TranslateError::Service(e.into())),
    })?;
    if turn.cancelled() {
        return Err(None);
    }
    Ok(Translation { text: packed.restore(&answer(&body)?), from, to: job.to.clone() })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    response_data: RawText,
    #[serde(default)]
    quota_finished: Option<bool>,
    /// A veces es número y a veces texto.
    #[serde(default)]
    response_status: serde_json::Value,
    #[serde(default)]
    matches: Option<Vec<RawMatch>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawText {
    #[serde(default)]
    translated_text: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawMatch {
    #[serde(default)]
    translation: Option<String>,
    #[serde(default)]
    created_by: Option<String>,
}
fn answer(body: &[u8]) -> Result<String, TranslateError> {
    const BAD: TranslateError = TranslateError::Service(Problem::BadResponse);
    let raw: Raw = serde_json::from_slice(body).map_err(|_| BAD)?;
    let status = raw.response_status.as_i64().or_else(|| raw.response_status.as_str()?.parse().ok()).unwrap_or(200);
    let text = raw.response_data.translated_text.unwrap_or_default();
    if raw.quota_finished == Some(true) || status == 429 || text.starts_with("MYMEMORY WARNING") {
        return Err(TranslateError::DailyLimit);
    }
    if status != 200 {
        return Err(TranslateError::Service(Problem::Unavailable));
    }
    // Las aportaciones de desconocidos son poco fiables: se prefiere la traducción automática.
    let machine = raw.matches.unwrap_or_default().into_iter().find(|m| m.created_by.as_deref() == Some("MT!")).and_then(|m| m.translation);
    let text = machine.filter(|t| !t.trim().is_empty()).unwrap_or(text);
    if text.trim().is_empty() {
        return Err(BAD);
    }
    let mut text = text;
    for (code, c) in [("&#39;", "'"), ("&quot;", "\""), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")] {
        text = text.replace(code, c);
    }
    Ok(text.trim().chars().filter(|c| !c.is_control()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::{channel, Receiver}, time::Duration};
    const LONG: Duration = Duration::from_secs(5);

    fn reply(t: &str) -> Vec<u8> {
        serde_json::json!({ "responseData": { "translatedText": t }, "responseStatus": 200, "quotaFinished": false }).to_string().into_bytes()
    }
    fn run(f: impl Fn(&str) -> Result<Vec<u8>, Fail> + Send + Sync + 'static) -> (Translator, Receiver<Done>, Receiver<String>) {
        let ((tx, rx), (ptx, prx)) = (channel(), channel());
        let net: Transport = Arc::new(move |h, p, _| {
            assert_eq!(h, HOST);
            let _ = ptx.send(p.to_owned());
            f(p)
        });
        (Translator::start_with(Arc::new(move |d| drop(tx.send(d))), net).unwrap(), rx, prx)
    }

    #[test]
    fn una_sola_peticion_y_nada_reconocible() {
        let (t, rx, paths) = run(|_| Ok(reply("Escribe a [# 1] antes &amp; llama al [#2]")));
        let id = t.translate("Please write to someone@example.com before the meeting tomorrow.\n\nMy number is +52 55 1234 5678", None);
        let done = rx.recv_timeout(LONG).unwrap();
        assert_eq!(done.id, id);
        let r = done.result.unwrap();
        assert_eq!((r.from.as_str(), r.to.as_str()), ("en", "es"));
        assert_eq!(r.text, "Escribe a someone@example.com antes & llama al +52 55 1234 5678");
        let sent: Vec<_> = paths.try_iter().collect();
        assert_eq!(sent, ["/get?q=Please%20write%20to%20%5B%231%5D%20before%20the%20meeting%20tomorrow.%20My%20number%20is%20%5B%232%5D&langpair=en%7Ces"]);
        // El texto más largo que se acepta también es una sola petición, y cabe.
        t.translate(fitting(&"The library opens at nine in the morning. ".repeat(40)), None);
        assert!(rx.recv_timeout(LONG).unwrap().result.is_ok());
        assert_eq!(paths.try_iter().count(), 1);
    }
    #[test]
    fn sin_necesidad_no_sale_nada() {
        let (t, rx, paths) = run(|_| Ok(reply("x")));
        for (text, to, e) in [
            ("  12 34 ", None, TranslateError::Empty),
            (&"palabra larga ".repeat(33), None, TranslateError::TooLong),
            ("La biblioteca abre a las nueve de la mañana todos los días", None, TranslateError::SameLanguage),
            ("The library opens at nine in the morning every day", Some("en"), TranslateError::SameLanguage),
        ] {
            t.translate(text, to);
            assert_eq!(rx.recv_timeout(LONG).unwrap().result, Err(e));
        }
        assert!(paths.try_recv().is_err());
    }
    #[test]
    fn respuestas_raras() {
        assert_eq!(answer(&reply("MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS")), Err(TranslateError::DailyLimit));
        assert_eq!(answer(br#"{"responseData":{"translatedText":null},"responseStatus":"403"}"#), Err(TranslateError::Service(Problem::Unavailable)));
        assert_eq!(answer(b"<html>"), Err(TranslateError::Service(Problem::BadResponse)));
        assert_eq!(answer(&reply(" ")), Err(TranslateError::Service(Problem::BadResponse)));
        let two = br#"{"responseData":{"translatedText":"raro"},"responseStatus":200,"matches":[{"translation":"raro","created-by":"alguien"},{"translation":"bueno","created-by":"MT!"}]}"#;
        assert_eq!(answer(two), Ok("bueno".into()));
        let (t, rx, _) = run(|_| Err(NetError::RateLimited.into()));
        t.translate("The library opens at nine in the morning", None);
        assert_eq!(rx.recv_timeout(LONG).unwrap().result, Err(TranslateError::DailyLimit));
    }
    #[test]
    fn el_ultimo_texto_gana() {
        let (t, rx, _) = run(|_| {
            std::thread::sleep(Duration::from_millis(100));
            Ok(reply("ok"))
        });
        t.translate("The library opens at ten in the morning", None);
        let id = t.translate("The library opens at nine in the morning", None);
        assert_eq!(rx.recv_timeout(LONG).unwrap().id, id);
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
    }
    /// Red real, con un texto cualquiera.
    #[test]
    #[ignore]
    fn traduccion_real() {
        islet_net::set_offline(false);
        let (tx, rx) = channel();
        let t = Translator::start(Arc::new(move |d| drop(tx.send(d)))).unwrap();
        for (text, to) in [("The library opens at nine in the morning.\nPlease bring a pencil and write to someone@example.com if it rains.", None), ("El tren sale a las ocho desde el andén número tres.", Some("fr"))] {
            t.translate(text, to);
            println!("{:?}", rx.recv_timeout(Duration::from_secs(60)).unwrap().result);
        }
    }
}
