use islet_net::{Fail, Limits, NetError};
use std::sync::Arc;

/// Por qué un servicio de internet no contestó.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// "Sin internet" está activado: no se intentó conectar.
    Offline,
    NoConnection,
    Timeout,
    NotSecure,
    /// El servicio pide esperar.
    Busy,
    Unavailable,
    BadResponse,
}
impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Problem::Offline => "Activaste \"Sin internet\"",
            Problem::NoConnection => "Sin conexión con el servicio",
            Problem::Timeout => "El servicio tardó demasiado",
            Problem::NotSecure => "No se pudo establecer una conexión segura",
            Problem::Busy => "El servicio pide esperar un poco",
            Problem::Unavailable => "El servicio no está disponible",
            Problem::BadResponse => "El servicio respondió algo inesperado",
        }
    }
}
impl From<NetError> for Problem {
    fn from(e: NetError) -> Self {
        match e {
            NetError::Offline => Problem::Offline,
            NetError::NoConnection => Problem::NoConnection,
            NetError::Timeout => Problem::Timeout,
            NetError::NotSecure => Problem::NotSecure,
            NetError::BadResponse => Problem::BadResponse,
            NetError::RateLimited => Problem::Busy,
            NetError::Server(_) => Problem::Unavailable,
        }
    }
}

/// (servidor, ruta, ¿cancelado?) -> cuerpo. Se sustituye en las pruebas.
pub(crate) type Transport = Arc<dyn Fn(&str, &str, &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> + Send + Sync>;
pub(crate) fn https(max_body: usize) -> Transport {
    Arc::new(move |host, path, cancelled| islet_net::get_with(host, path, &Limits { max_body, ..Default::default() }, cancelled))
}
/// Procesar datos ajenos no puede tumbar el hilo del servicio.
pub(crate) fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}
/// Una línea limpia y con tope, para textos que vienen de fuera.
pub(crate) fn clean(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// Minúsculas, sin acentos, solo letras y números: para comparar.
pub(crate) fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}
/// Servidor de una dirección https, en minúsculas y sin puerto. `None` si no es https o trae usuario y contraseña.
pub(crate) fn https_host(url: &str) -> Option<String> {
    let rest = url.get(..8).filter(|p| p.eq_ignore_ascii_case("https://")).map(|_| &url[8..])?;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host = authority.split(':').next()?.trim_end_matches('.').to_ascii_lowercase();
    let ok = !authority.contains('@') && host.contains('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
    ok.then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direcciones() {
        assert_eq!(https_host("HTTPS://Radio.Example.com:8443/x").as_deref(), Some("radio.example.com"));
        for bad in ["http://a.com", "https://a@b.com/", "https://localhost/", "https://", "ñ", "https://a.com\\@b.com:x@/ñ@", "https://[::1]/"] {
            assert_ne!(https_host(bad).as_deref(), Some("b.com"), "{bad}");
        }
        assert_eq!(https_host("https://localhost/"), None);
        assert_eq!(fold("Beyoncé – Déjà Vu!"), "beyoncedejavu");
        assert_eq!(clean("  a\n\tb  c", 20), "a b c");
    }
}
