//! De lo que escribe el usuario a una dirección, y qué direcciones se permiten. Lógica pura.

/// Buscador del campo de direcciones. DuckDuckGo por defecto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    Google,
    Bing,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 3] = [Self::DuckDuckGo, Self::Google, Self::Bing];

    pub fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
        }
    }
    /// Identificador estable para guardar en la configuración.
    pub fn id(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Google => "google",
            Self::Bing => "bing",
        }
    }
    /// Lo desconocido vuelve al buscador por defecto.
    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|e| e.id().eq_ignore_ascii_case(id)).unwrap_or_default()
    }
    pub fn search_url(self, query: &str) -> String {
        let base = match self {
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Google => "https://www.google.com/search?q=",
            Self::Bing => "https://www.bing.com/search?q=",
        };
        // Un texto enorme pegado por error no debe acabar entero en la dirección.
        let query: String = query.chars().take(MAX_QUERY).collect();
        format!("{base}{}", encode_query(&query))
    }
}

const MAX_QUERY: usize = 2000;
const MAX_SHOWN: usize = 300;
pub const BLANK: &str = "about:blank";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    Url(String),
    Search(String),
    /// Archivos locales, `javascript:` y demás. Tampoco se buscan: mandarían rutas privadas al buscador.
    Blocked,
    Empty,
}

/// Decide si `input` es una dirección o una búsqueda. Un `?` al principio obliga a buscar.
pub fn resolve(input: &str, engine: SearchEngine) -> Address {
    let clean: String = input.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = clean.trim_matches(|c: char| c.is_whitespace() || is_invisible(c));
    let search = |q: &str| Address::Search(engine.search_url(q));
    if text.is_empty() {
        return Address::Empty;
    }
    if let Some(q) = text.strip_prefix('?') {
        let q = q.trim();
        return if q.is_empty() { Address::Empty } else { search(q) };
    }
    if text.eq_ignore_ascii_case(BLANK) {
        return Address::Url(BLANK.into());
    }
    // Explorador copia las rutas entre comillas.
    let bare = text.trim_start_matches(['"', '\'', '“', '«']);
    if is_local_path(bare) || starts_with_ci(bare, "file:") {
        return Address::Blocked;
    }
    if let Some((scheme, rest)) = split_scheme(text) {
        let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
        if let (true, Some(rest)) = (web, rest.strip_prefix("//")) {
            let (host, _) = host_port(authority(rest));
            return if host.is_empty() || host.contains(char::is_whitespace) {
                search(text)
            } else {
                Address::Url(format!("{}://{}", scheme.to_ascii_lowercase(), rest.replace(' ', "%20")))
            };
        }
        if rest.starts_with("//") || DANGEROUS.iter().any(|d| scheme.eq_ignore_ascii_case(d)) {
            return Address::Blocked;
        }
        // Lo demás ("localhost:3000", "define: isla") se decide abajo.
    }
    let auth = authority(text);
    let (host, port) = host_port(auth);
    let has_path = auth.len() < text.len();
    // "yo@correo.com" se busca; "usuario:clave@equipo" se abre, para que la clave no acabe en el buscador.
    let email = auth.rsplit_once('@').is_some_and(|(user, _)| !user.contains(':'));
    if auth.contains(char::is_whitespace) || email || !port.is_none_or(valid_port) {
        return search(text);
    }
    if !looks_like_host(host, has_path || port.is_some() || auth.contains('@')) {
        return search(text);
    }
    // https siempre, salvo equipos de la propia red, que casi nunca tienen certificado.
    let scheme = if is_private_host(host) { "http" } else { "https" };
    Address::Url(format!("{scheme}://{}", text.replace(' ', "%20")))
}

const DANGEROUS: [&str; 14] = [
    "file", "javascript", "data", "vbscript", "blob", "about", "edge", "chrome", "view-source", "ms-settings", "mailto", "tel",
    "filesystem", "shell",
];

/// Página principal: solo web (y la página en blanco).
pub fn is_allowed(url: &str) -> bool {
    is_web(url) || url.eq_ignore_ascii_case(BLANK)
}
/// Marcos internos de una página: además, los que ella misma genera, sin acceso a archivos ni a otras apps.
pub fn is_allowed_frame(url: &str) -> bool {
    is_web(url) || ["about:", "data:", "blob:"].iter().any(|p| starts_with_ci(url, p))
}
/// http o https con equipo. Lo único que se entrega al navegador predeterminado.
pub fn is_web(url: &str) -> bool {
    !url.contains(char::is_control)
        && ["http://", "https://"].iter().any(|p| starts_with_ci(url, p) && !host_port(authority(&url[p.len()..])).0.is_empty())
}
fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// La dirección partida para mostrarla: el equipo destaca y no se puede disfrazar con `banco.com@otro.com`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub host: String,
    pub rest: String,
    /// Sin cifrar y fuera de esta PC.
    pub insecure: bool,
}
pub fn shown(url: &str) -> Shown {
    if !is_web(url) {
        return Shown::default();
    }
    let secure = starts_with_ci(url, "https://");
    let body = &url[if secure { 8 } else { 7 }..];
    let auth = authority(body);
    let host_and_port = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let rest = &body[auth.len()..];
    let host = host_and_port.strip_prefix("www.").filter(|h| h.contains('.')).unwrap_or(host_and_port);
    // Una página puede ponerse una dirección de un mega; medirla entera en cada cuadro traba la ventana.
    let rest = rest.char_indices().nth(MAX_SHOWN).map_or(rest, |(i, _)| &rest[..i]);
    Shown {
        host: host.into(),
        rest: if rest == "/" { String::new() } else { rest.into() },
        insecure: !secure && !is_loopback(host_port(host_and_port).0),
    }
}
/// Solo el origen, para los avisos de permisos.
pub fn origin(url: &str) -> String {
    let s = shown(url);
    if s.host.is_empty() { "Esta página".into() } else { s.host }
}

fn split_scheme(s: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = s.split_once(':')?;
    let ok = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    ok.then_some((scheme, rest))
}
/// Marcas sin dibujo que se cuelan al copiar: la ventana de Propiedades antepone U+202A a las rutas.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}
fn is_local_path(s: &str) -> bool {
    let b = s.as_bytes();
    // %USERPROFILE%\x
    let variable = s.strip_prefix('%').and_then(|r| r.split_once('%')).is_some_and(|(n, r)| !n.is_empty() && !n.contains(char::is_whitespace) && r.starts_with(['\\', '/']));
    let relative = ["~", ".", ".."].iter().any(|p| s.strip_prefix(p).is_some_and(|r| r.starts_with(['\\', '/'])));
    variable || relative || s.starts_with('\\') || s.starts_with("//") || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || b[2] == b'\\' || b[2] == b'/'))
}
/// Hasta el primer `/`, `\`, `?` o `#`. Chromium trata `\` como `/`.
fn authority(s: &str) -> &str {
    &s[..s.find(['/', '\\', '?', '#']).unwrap_or(s.len())]
}
fn host_port(auth: &str) -> (&str, Option<&str>) {
    let h = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    if h.starts_with('[') {
        return match h.find(']') {
            Some(i) => (&h[..=i], h[i + 1..].strip_prefix(':')),
            None => ("", None),
        };
    }
    match h.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (h, None),
    }
}
fn valid_port(p: &str) -> bool {
    p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0)
}
fn ipv4(h: &str) -> Option<std::net::Ipv4Addr> {
    h.parse().ok()
}
fn ipv6(h: &str) -> Option<std::net::Ipv6Addr> {
    h.strip_prefix('[')?.strip_suffix(']')?.parse().ok()
}
fn is_loopback(h: &str) -> bool {
    h.eq_ignore_ascii_case("localhost") || ipv4(h).is_some_and(|a| a.is_loopback()) || ipv6(h).is_some_and(|a| a.is_loopback())
}
fn is_private_host(h: &str) -> bool {
    is_loopback(h) || ipv4(h).is_some_and(|a| a.is_private() || a.is_link_local())
}
/// Terminaciones de archivo que no son dominios: "node.js" es una búsqueda.
const FILES: [&str; 26] = [
    "js", "ts", "tsx", "jsx", "json", "exe", "dll", "txt", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "html", "htm", "css",
    "cpp", "png", "jpg", "jpeg", "gif", "mp3", "mp4", "toml",
];
/// `explicit`: trae puerto o ruta, así que se acepta un nombre sin punto ("router/", "nas:5000").
fn looks_like_host(h: &str, explicit: bool) -> bool {
    if ipv4(h).is_some() || ipv6(h).is_some() || h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let h = h.strip_suffix('.').unwrap_or(h);
    let label = |l: &str| {
        !l.is_empty() && l.chars().count() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    if h.len() > 253 || !h.split('.').all(label) {
        return false;
    }
    match h.rsplit_once('.') {
        Some((_, tld)) => {
            let named = tld.chars().count() >= 2 && (tld.chars().all(char::is_alphabetic) || starts_with_ci(tld, "xn--"));
            named && (explicit || !FILES.iter().any(|f| f.eq_ignore_ascii_case(tld)))
        }
        None => explicit && h.chars().any(char::is_alphabetic),
    }
}
/// `application/x-www-form-urlencoded` en UTF-8.
fn encode_query(q: &str) -> String {
    let mut out = String::with_capacity(q.len() * 3);
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const E: SearchEngine = SearchEngine::DuckDuckGo;
    fn url(i: &str) -> String {
        match resolve(i, E) {
            Address::Url(u) => u,
            o => panic!("{i:?} dio {o:?}"),
        }
    }
    fn search(i: &str) -> String {
        match resolve(i, E) {
            Address::Search(u) => u.strip_prefix("https://duckduckgo.com/?q=").expect("buscador").into(),
            o => panic!("{i:?} dio {o:?}"),
        }
    }

    #[test]
    fn direcciones_con_https_por_defecto() {
        for (i, o) in [
            ("example.com", "https://example.com"),
            ("  example.com/a b?x=1 ", "https://example.com/a%20b?x=1"),
            ("sub.dominio.com.mx:8443/x", "https://sub.dominio.com.mx:8443/x"),
            ("HTTP://Example.com", "http://Example.com"),
            ("https://example.com/#x", "https://example.com/#x"),
            ("8.8.8.8", "https://8.8.8.8"),
            ("ñandú.cl", "https://ñandú.cl"),
            ("xn--and-6ma2c.cl", "https://xn--and-6ma2c.cl"),
            ("example.com?q=1", "https://example.com?q=1"),
            ("nodejs.org/index.js", "https://nodejs.org/index.js"),
            ("nas:5000", "https://nas:5000"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(url(i), o);
        }
    }
    #[test]
    fn red_local_sin_cifrar() {
        assert_eq!(url("localhost:3000/x"), "http://localhost:3000/x");
        assert_eq!(url("192.168.1.1"), "http://192.168.1.1");
        assert_eq!(url("[::1]:80"), "http://[::1]:80");
        assert_eq!(url("https://localhost"), "https://localhost");
    }
    #[test]
    fn busquedas() {
        for (i, o) in [
            ("clima mañana", "clima+ma%C3%B1ana"),
            ("rust", "rust"),
            ("node.js", "node.js"),
            ("3.14", "3.14"),
            ("1.2.3", "1.2.3"),
            ("a & b=c+d", "a+%26+b%3Dc%2Bd"),
            ("?example.com", "example.com"),
            ("yo@correo.com", "yo%40correo.com"),
            ("define: isla", "define%3A+isla"),
            ("site:example.com gato", "site%3Aexample.com+gato"),
            ("¿qué es example.com?", "%C2%BFqu%C3%A9+es+example.com%3F"),
            ("example..com", "example..com"),
            ("-x.com", "-x.com"),
            ("example.com:99999", "example.com%3A99999"),
            ("uno\r\ndos", "uno++dos"),
            ("https://", "https%3A%2F%2F"),
        ] {
            assert_eq!(search(i), o);
        }
    }
    #[test]
    fn lo_local_y_peligroso_ni_se_abre_ni_se_busca() {
        for i in [
            "file:///C:/secreto.txt", r"C:\Users\yo\x.pdf", "c:/x", r"\\servidor\carpeta", "javascript:alert(1)", "JaVaScRiPt:alert(1)",
            "data:text/html,x", "edge://settings", "ftp://x.com", "mailto:a@b.com", "about:config", "\tjavascript:alert(1)", "view-source:https://x.com",
        ] {
            assert_eq!(resolve(i, E), Address::Blocked, "{i}");
        }
        assert_eq!(resolve("  ", E), Address::Empty);
        assert_eq!(resolve("? ", E), Address::Empty);
    }
    #[test]
    fn rutas_pegadas_no_llegan_al_buscador() {
        for i in [
            // "Copiar como ruta de acceso" pone comillas; la ventana de Propiedades, una marca invisible delante.
            "\"C:\\Users\\yo\\nómina.pdf\"", "\u{202A}C:\\Users\\yo\\x.pdf", "\u{feff}\"D:/x y.txt\"", "'C:\\x'", "\"\\\\nas\\privado\"",
            r"%USERPROFILE%\secreto.txt", r"%APPDATA%/x", r"\Users\yo", r"..\x.txt", r".\x.txt", r"~\x", "~/.ssh/id_rsa", "\"file:///C:/x\"", "\u{200B}javascript:alert(1)", r"\\?\C:\x",
        ] {
            assert_eq!(resolve(i, E), Address::Blocked, "{i:?}");
        }
        // Las comillas normales siguen siendo una búsqueda exacta.
        assert_eq!(search("\"isla del tesoro\""), "%22isla+del+tesoro%22");
        assert_eq!(search("50% de 80"), "50%25+de+80");
    }
    #[test]
    fn una_clave_no_llega_al_buscador() {
        assert_eq!(url("admin:clave@192.168.1.1"), "http://admin:clave@192.168.1.1");
        assert_eq!(url("yo:clave@example.com/x"), "https://yo:clave@example.com/x");
        assert_eq!(search("yo@correo.com"), "yo%40correo.com");
    }
    #[test]
    fn direccion_enorme_se_recorta_al_mostrarla() {
        let s = shown(&format!("https://a.com/{}", "ñ".repeat(1_000_000)));
        assert!(s.host == "a.com" && s.rest.chars().count() <= 301);
        assert_eq!(shown("https://www.com/").host, "www.com");
    }
    #[test]
    fn navegacion_permitida() {
        for u in ["https://a.com", "http://a.com/x", "about:blank", "HTTPS://A.com"] {
            assert!(is_allowed(u), "{u}");
        }
        for u in ["file:///c:/", "javascript:1", "data:text/html,x", "about:srcdoc", "ms-settings:", "https://", "https:///x", "http:a", "", "edge://flags", "é"] {
            assert!(!is_allowed(u), "{u}");
        }
        assert!(is_allowed_frame("about:srcdoc") && is_allowed_frame("blob:https://a.com/1") && !is_allowed_frame("file:///c:/x"));
        assert!(!is_web("about:blank") && !is_web("https://a.com/\n"));
    }
    #[test]
    fn se_muestra_el_equipo_real() {
        let s = shown("https://banco.com@malo.com/entrar?x");
        assert_eq!((s.host.as_str(), s.rest.as_str(), s.insecure), ("malo.com", "/entrar?x", false));
        assert_eq!(shown(r"https://malo.com\@banco.com/").host, "malo.com");
        assert_eq!(shown("http://www.a.com/").host, "a.com");
        assert!(shown("http://a.com/").insecure && !shown("http://localhost:3000/").insecure);
        assert_eq!(shown("http://localhost:3000/").host, "localhost:3000");
        assert_eq!(origin("about:blank"), "Esta página");
    }
    #[test]
    fn buscadores() {
        assert_eq!(resolve("a b", SearchEngine::Google), Address::Search("https://www.google.com/search?q=a+b".into()));
        assert_eq!(resolve("a b", SearchEngine::Bing), Address::Search("https://www.bing.com/search?q=a+b".into()));
        for e in SearchEngine::ALL {
            assert_eq!(SearchEngine::from_id(e.id()), e);
        }
        assert_eq!(SearchEngine::from_id("otro"), SearchEngine::DuckDuckGo);
        assert!(E.search_url(&"ñ".repeat(100_000)).len() < 13_000);
    }
}
