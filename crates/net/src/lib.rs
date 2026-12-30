//! La única puerta de Islet a internet (aparte de WebView2 y de la reproducción de radio, que consultan `offline`).
//! Solo HTTPS, sin cookies, credenciales ni identificadores. Las redirecciones no se siguen salvo con `get_following`. "Sin internet" corta todo desde aquí.
mod hop;
mod http;
pub use hop::{get_following, public_host};
pub use http::{get, get_with, Fail, Limits};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Nace en `true`: hasta que la aplicación lea la configuración, nadie sale a la red.
static OFFLINE: AtomicBool = AtomicBool::new(true);
pub fn set_offline(v: bool) {
    OFFLINE.store(v, SeqCst)
}
pub fn offline() -> bool {
    OFFLINE.load(SeqCst)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    Offline,
    NoConnection,
    Timeout,
    NotSecure,
    BadResponse,
    RateLimited,
    /// Código HTTP distinto de 200.
    Server(u16),
}

/// Codifica un valor para la parte de consulta de una dirección.
pub fn encode(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char)
        } else {
            o.push_str(&format!("%{b:02X}"))
        }
    }
    o
}
