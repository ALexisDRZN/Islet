//! Emisoras de radio-browser.info: directorio abierto, sin cuenta ni clave.
//!
//! ```no_run
//! let d = islet_online::radio::Directory::start(std::sync::Arc::new(|found| { let _ = found; }))?;
//! let id = d.search("jazz"); // vacío: las más escuchadas
//! # Ok::<(), std::io::Error>(())
//! ```
use crate::{
    problem::{clean, guarded, https, https_host, Problem, Transport},
    worker::{Turn, Worker},
};
use islet_net::{encode, Fail, NetError};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering::SeqCst},
    Arc,
};

pub const PRIVACY: &str = "Al buscar una emisora, lo que escribes va a radio-browser.info. Al escucharla, tu PC se conecta directamente a esa emisora, que ve tu dirección IP mientras suena, igual que en su página. \
Islet no le dice a nadie más qué escuchas. Tus archivos de música se tocan sin salir de la PC.";

/// Los servidores del directorio; si uno falla se prueba el siguiente.
const HOSTS: [&str; 3] = ["de1.api.radio-browser.info", "fi1.api.radio-browser.info", "at1.api.radio-browser.info"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub name: String,
    /// Siempre https.
    pub url: String,
    #[serde(default)]
    pub country: String,
    /// "MP3", "AAC"…
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub kbps: u32,
}
impl Station {
    /// "MX · AAC · 128 kbps"
    pub fn detail(&self) -> String {
        let rate = if self.kbps > 0 { format!("{} kbps", self.kbps) } else { String::new() };
        [self.country.as_str(), &self.codec, &rate].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
    }
    /// Solo servidores públicos y cifrados: una lista ajena no puede apuntar a la red de la casa. Tampoco vale una lista de
    /// reproducción: dentro puede llevar cualquier dirección.
    pub fn is_safe(&self) -> bool {
        let path = self.url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').to_ascii_lowercase();
        let list = [".m3u", ".m3u8", ".pls", ".asx", ".wax", ".wvx", ".xspf", ".mpd", ".ism/manifest"].iter().any(|e| path.ends_with(e));
        !list && https_host(&self.url).is_some_and(|h| h.parse::<std::net::Ipv4Addr>().is_err()) && islet_net::public_host(&self.url).is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stations {
    /// El que devolvió `search`.
    pub id: u64,
    pub result: Result<Vec<Station>, Problem>,
}
/// Busca solo cuando se le pide. Una búsqueda nueva deja sin respuesta a la anterior.
pub struct Directory {
    worker: Worker<(u64, String)>,
    next: AtomicU64,
}
impl Directory {
    pub fn start(callback: Arc<dyn Fn(Stations) + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with(callback, https(1 << 20))
    }
    fn start_with(callback: Arc<dyn Fn(Stations) + Send + Sync>, net: Transport) -> std::io::Result<Self> {
        // El directorio pide repartir la carga: se empieza por uno al azar.
        let mut first = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_micros() as usize);
        let worker = Worker::spawn("islet-radio", move |(id, query): &(u64, String), turn| {
            match guarded(|| find(&net, query, &mut first, turn)).unwrap_or(Err(NetError::BadResponse.into())) {
                Ok(list) => callback(Stations { id: *id, result: Ok(list) }),
                Err(Fail::Error(e)) => callback(Stations { id: *id, result: Err(e.into()) }),
                Err(Fail::Cancelled) => {}
            }
            None
        })?;
        Ok(Self { worker, next: AtomicU64::new(1) })
    }
    pub fn search(&self, query: &str) -> u64 {
        let id = self.next.fetch_add(1, SeqCst);
        self.worker.set(Some((id, clean(query, 80))));
        id
    }
}
fn find(net: &Transport, query: &str, first: &mut usize, turn: &Turn) -> Result<Vec<Station>, Fail> {
    let mut path = "/json/stations/search?limit=80&hidebroken=true&is_https=true&order=clickcount&reverse=true".to_owned();
    if !query.is_empty() {
        path += &format!("&name={}", encode(query));
    }
    let mut last = NetError::NoConnection;
    for _ in HOSTS {
        match net(HOSTS[*first % HOSTS.len()], &path, &|| turn.cancelled()) {
            Ok(b) => return parse(&b).ok_or(NetError::BadResponse.into()),
            Err(Fail::Error(e)) if e != NetError::Offline => last = e,
            Err(e) => return Err(e),
        }
        *first = first.wrapping_add(1);
    }
    Err(last.into())
}

#[derive(Deserialize)]
struct Raw {
    name: Option<String>,
    url_resolved: Option<String>,
    countrycode: Option<String>,
    codec: Option<String>,
    bitrate: Option<f64>,
    hls: Option<f64>,
}
fn parse(body: &[u8]) -> Option<Vec<Station>> {
    let raw: Vec<Raw> = serde_json::from_slice(body).ok()?;
    let mut out: Vec<Station> = Vec::new();
    for r in raw {
        // HLS reparte el audio en listas que pueden apuntar a otros servidores, también sin cifrar.
        if r.hls.unwrap_or(0.0) != 0.0 {
            continue;
        }
        let codec = clean(&r.codec.unwrap_or_default(), 12);
        if !["MP3", "AAC", "AAC+", "OGG", "FLAC"].contains(&codec.as_str()) {
            continue;
        }
        let s = Station {
            name: clean(&r.name.unwrap_or_default(), 100),
            url: r.url_resolved.unwrap_or_default().trim().to_owned(),
            country: clean(&r.countrycode.unwrap_or_default(), 2),
            codec,
            kbps: r.bitrate.filter(|b| (1.0..10_000.0).contains(b)).map_or(0, |b| b as u32),
        };
        if !s.name.is_empty() && s.url.len() < 1000 && s.is_safe() && !out.iter().any(|o| o.url == s.url) {
            out.push(s);
        }
    }
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};
    #[test]
    fn filtra_lo_que_no_conviene() {
        let row = |name: &str, url: &str, codec: &str, hls: i32| serde_json::json!({ "name": name, "url_resolved": url, "countrycode": "MX", "codec": codec, "bitrate": 128, "hls": hls });
        let all = serde_json::json!([
            row(" Radio\tInventada ", "https://radio.example.com/a", "MP3", 0),
            row("Repetida", "https://radio.example.com/a", "MP3", 0),
            row("Sin cifrar", "http://radio.example.com/b", "MP3", 0),
            row("En casa", "https://192.168.1.1/x", "MP3", 0),
            row("Local", "https://nas.local/x", "MP3", 0),
            row("Lista", "https://radio.example.com/c.m3u8", "AAC", 1),
            row("Lista sin decirlo", "https://radio.example.com/c.PLS?x=1", "MP3", 0),
            row("Esta PC", "https://0x7f.0.0.1/x", "MP3", 0),
            row("Con usuario", "https://radio.example.com@otra.example/x", "MP3", 0),
            row("Video", "https://radio.example.com/d", "MP4", 0),
            row("", "https://radio.example.com/e", "MP3", 0),
            { "name": null },
        ]);
        let got = parse(all.to_string().as_bytes()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].detail().as_str()), ("Radio Inventada", "MX · MP3 · 128 kbps"));
        assert_eq!(parse(b"{}"), None);
    }
    #[test]
    fn prueba_otro_servidor_y_no_insiste_sin_internet() {
        let ((tx, rx), (htx, hrx)) = (channel(), channel());
        let net: Transport = Arc::new(move |h, p, _| {
            let _ = htx.send(h.to_owned());
            if p.contains("&name=sin%20red") {
                return Err(NetError::Offline.into());
            }
            Err(NetError::Timeout.into())
        });
        let d = Directory::start_with(Arc::new(move |s| drop(tx.send(s))), net).unwrap();
        d.search("algo");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().result, Err(Problem::Timeout));
        let mut hosts: Vec<_> = hrx.try_iter().collect();
        hosts.sort();
        assert_eq!(hosts.len(), 3);
        hosts.dedup();
        assert_eq!(hosts.len(), 3);
        let id = d.search(" sin  red ");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Stations { id, result: Err(Problem::Offline) });
        assert_eq!(hrx.try_iter().count(), 1);
    }
}
