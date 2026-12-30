//! Redirecciones: a dónde se puede ir y a dónde no. Lógica pura; la petición la hace `http`.
use crate::{http::{fetch, Reply}, Fail, Limits, NetError};
use std::{net::{IpAddr, Ipv4Addr, Ipv6Addr}, time::Instant};

const PATH_MAX: usize = 4096;

/// GET por HTTPS que sigue hasta `max` redirecciones, solo hacia HTTPS (puerto 443) y nunca hacia esta PC ni su red.
/// Cada salto lleva lo mismo que `get`: ni procedencia, ni cookies, ni nada del anterior. `limits` cubre a todos juntos.
///
/// En cada salto se pregunta a `allow` por el servidor de destino, en minúsculas y sin puerto ni punto final (también si es
/// el mismo de antes; por el primero no se pregunta). Si dice que no, `NotSecure` sin conectarse a él.
/// Un destino prohibido, una dirección con usuario o un salto a HTTP dan `NotSecure`; demasiados saltos, `BadResponse`.
pub fn get_following(host: &str, path: &str, max: u32, limits: &Limits, allow: &dyn Fn(&str) -> bool, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
    if crate::offline() {
        return Err(NetError::Offline.into());
    }
    let stop = || crate::offline() || cancelled();
    match follow(host, path, max, limits, allow, &|h, p, l| fetch(h, 443, true, p, l, true, &stop)) {
        Err(Fail::Cancelled) if !cancelled() && crate::offline() => Err(NetError::Offline.into()),
        r => r,
    }
}

type Fetch<'a> = &'a dyn Fn(&str, &str, &Limits) -> Result<Reply, Fail>;
fn follow(host: &str, path: &str, max: u32, limits: &Limits, allow: &dyn Fn(&str) -> bool, fetch: Fetch) -> Result<Vec<u8>, Fail> {
    let end = Instant::now() + limits.total;
    let mut at = (host.to_ascii_lowercase(), path.to_owned());
    for _ in 0..=max {
        if !public(&at.0) {
            return Err(NetError::NotSecure.into());
        }
        let total = end.saturating_duration_since(Instant::now());
        if total.is_zero() {
            return Err(NetError::Timeout.into());
        }
        match fetch(&at.0, &at.1, &Limits { total, ..limits.clone() })? {
            Reply::Body(b) => return Ok(b),
            Reply::Moved(_, to) => {
                at = next(&at.0, &at.1, &to)?;
                if !allow(&at.0) {
                    return Err(NetError::NotSecure.into());
                }
            }
        }
    }
    Err(NetError::BadResponse.into())
}

/// A dónde lleva `Location` desde `host` y `path`.
fn next(host: &str, path: &str, to: &str) -> Result<(String, String), NetError> {
    let to = to.trim();
    let to = to.split('#').next().unwrap_or_default();
    // Un espacio o un salto de línea dentro podrían colar otra cabecera; `\` lo entienden distinto unos y otros.
    if to.is_empty() || to.len() > PATH_MAX || !to.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return Err(NetError::BadResponse);
    }
    let scheme = to.split_once(':').filter(|(s, _)| s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)));
    let rest = match scheme {
        Some((s, rest)) if s.eq_ignore_ascii_case("https") => rest.strip_prefix("//").ok_or(NetError::BadResponse)?,
        Some(_) => return Err(NetError::NotSecure),
        None => match to.strip_prefix("//") {
            Some(rest) => rest,
            None => return Ok((host.to_owned(), relative(path, to))),
        },
    };
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (place, path) = rest.split_at(cut);
    let place = place.strip_suffix(":443").unwrap_or(place).to_ascii_lowercase();
    let place = place.strip_suffix('.').map(str::to_owned).unwrap_or(place);
    // Usuario y contraseña, otro puerto, o una dirección que no es un nombre.
    if place.contains('@') || !public(&place) {
        return Err(NetError::NotSecure);
    }
    Ok((place, if path.starts_with('/') { path.to_owned() } else { format!("/{path}") }))
}
fn relative(path: &str, to: &str) -> String {
    let base = path.split(['?', '#']).next().unwrap_or("/");
    if to.starts_with('/') {
        return to.to_owned();
    }
    if to.starts_with('?') {
        return format!("{base}{to}");
    }
    let (to, query) = to.split_at(to.find('?').unwrap_or(to.len()));
    let mut parts: Vec<&str> = base.split('/').skip(1).collect();
    parts.pop();
    let last = to.split('/').next_back().unwrap_or_default();
    for p in to.split('/') {
        match p {
            "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    if matches!(last, "." | "..") {
        parts.push("");
    }
    format!("/{}{query}", parts.join("/"))
}

/// Servidor de una dirección http o https, en minúsculas y sin puerto, si está en internet y no hay nada en ella que engañe:
/// ni usuario, ni caracteres invisibles o que cambian el sentido del texto, ni otra forma de escribir una dirección local.
pub fn public_host(url: &str) -> Option<String> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}');
    let (scheme, rest) = url.split_once("://")?;
    if !["http", "https"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) || url.contains(odd) {
        return None;
    }
    let place = rest.split(['/', '?', '#']).next()?;
    // En "[::1]:8080" el puerto va después del corchete.
    let cut = place.find(']').map_or(0, |i| i + 1);
    let host = match place[cut..].split_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => &place[..cut + h.len()],
        Some(_) => return None,
        None => place,
    };
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    public(&host).then_some(host)
}
/// ¿Es un nombre o una dirección de internet? Lo de esta PC y lo de la red de casa, no.
fn public(host: &str) -> bool {
    if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return v6.parse::<Ipv6Addr>().is_ok_and(|a| public_ip(a.into()));
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    let labels: Vec<&str> = name.split('.').collect();
    let fine = |l: &&str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if name.len() > 253 || !labels.iter().all(fine) {
        return false;
    }
    let last = labels[labels.len() - 1];
    // "2130706433", "0x7f.1" y "127.1" también son direcciones: si acaba en número, solo vale la forma normal.
    if last.starts_with(|c: char| c.is_ascii_digit()) {
        return name.parse::<Ipv4Addr>().is_ok_and(|a| public_ip(a.into()));
    }
    const HOME: [&str; 8] = ["localhost", "local", "localdomain", "internal", "intranet", "lan", "home", "arpa"];
    // Un nombre sin punto solo existe en la red de casa.
    labels.len() > 1 && !HOME.iter().any(|h| last.eq_ignore_ascii_case(h))
}
pub(crate) fn public_ip(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => {
            let [x, y, z, _] = a.octets();
            let shared = x == 100 && (64..128).contains(&y);
            let test = matches!((x, y, z), (192, 0, 0) | (192, 0, 2) | (198, 51, 100) | (203, 0, 113)) || (x == 198 && (18..20).contains(&y));
            !(x == 0 || x >= 224 || a.is_private() || a.is_loopback() || a.is_link_local() || shared || test)
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            // Las que llevan una IPv4 dentro valen lo que valga esa.
            let inner = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
            match s {
                [0, 0, 0, 0, 0, 0xFFFF, h, l] | [0x64, 0xFF9B, 0, 0, 0, 0, h, l] => public_ip(inner(h, l).into()),
                [0x2002, h, l, ..] => public_ip(inner(h, l).into()),
                [0x2001, 0xDB8, ..] | [0x2001, 0, ..] => false,
                // Todo lo repartido para internet está en 2000::/3.
                _ => s[0] & 0xE000 == 0x2000,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn servidor_de_una_direccion() {
        for (url, host) in [("https://A.mx", "a.mx"), ("HTTP://a.mx.:8080/x?y=http://b.mx", "a.mx"), ("https://a.mx/menú", "a.mx"), ("https://8.8.8.8/", "8.8.8.8")] {
            assert_eq!(public_host(url).as_deref(), Some(host), "{url}");
        }
        for url in [
            "https://", "ftp://a.mx/", "a.mx", "https://a.mx@b.mx/", "https://a.mx:x@b.mx/", "https://a.mx\\@b.mx/", "https://a.mx/\u{202E}gpj.exe", "https://a\u{200B}.mx/", "https://a.mx/ b",
            "https://0x7f.0.0.1/", "https://127.1/", "https://2130706433/", "http://192.168.1.1/", "https://[::1]:8080/", "https://nas.local/", "https://localhost/", "https://аррle.com/",
        ] {
            assert_eq!(public_host(url), None, "{url}");
        }
    }
    use crate::http::tests::serve;
    use std::{io::Write, sync::atomic::Ordering, time::Duration};

    #[test]
    fn destinos() {
        let n = |to: &str| next("a.example.com", "/dir/x?q=1", to);
        let ok = |h: &str, p: &str| Ok((h.to_owned(), p.to_owned()));
        assert_eq!(n("https://b.example.com/y?z=1#frag"), ok("b.example.com", "/y?z=1"));
        assert_eq!(n("HTTPS://B.example.com:443"), ok("b.example.com", "/"));
        assert_eq!(n("https://b.example.com./"), ok("b.example.com", "/"));
        assert_eq!(n("https://b.example.com?z=1"), ok("b.example.com", "/?z=1"));
        assert_eq!(n("//b.example.com/y"), ok("b.example.com", "/y"));
        assert_eq!(n("/otra"), ok("a.example.com", "/otra"));
        assert_eq!(n("hermano?a=/b:c"), ok("a.example.com", "/dir/hermano?a=/b:c"));
        assert_eq!(n("../../../arriba/."), ok("a.example.com", "/arriba/"));
        assert_eq!(n("?solo=1"), ok("a.example.com", "/dir/x?solo=1"));
        for bad in ["http://b.example.com/", "ftp://b.example.com/", "file:///c:/x", "javascript:alert(1)", "https://b.example.com:8443/", "https://u:p@b.example.com/", "https://127.0.0.1/", "//localhost/", "https://[::1]/", "https:///x"] {
            assert_eq!(n(bad), Err(NetError::NotSecure), "{bad}");
        }
        for bad in ["", "  ", "https:/b", "/a b", "/a\r\nX: 1", "https://b.example.com\\@localhost/", "/ñ"] {
            assert_eq!(n(bad), Err(NetError::BadResponse), "{bad:?}");
        }
    }
    #[test]
    fn direcciones_locales() {
        for h in ["localhost", "LOCALHOST.", "x.localhost", "router", "nas.local", "pc.lan", "x.home.arpa", "vm.internal", "127.0.0.1", "127.1", "2130706433", "0x7f.0.0.1", "0177.0.0.1", "0x7f000001", "10.0.0.8", "172.20.1.1",
            "192.168.1.1", "169.254.169.254", "100.100.1.1", "0.0.0.0", "224.0.0.1", "255.255.255.255", "[::1]", "[::]", "[fe80::1]", "[fd00::1]", "[::ffff:192.168.1.1]", "[64:ff9b::7f00:1]", "[2002:c0a8:101::1]", "[2001:db8::1]", "", ".", "a..b", "a b.com", "ñ.com"] {
            assert!(!public(h), "{h}");
        }
        for h in ["example.com", "a-b.c_d.example.com.", "8.8.8.8", "172.32.0.1", "[2606:4700::1111]", "[::ffff:8.8.8.8]", "xn--maana-pta.com", "3com.com"] {
            assert!(public(h), "{h}");
        }
    }

    /// Contra un servidor local: los nombres se inventan y todos van a parar a él.
    fn local(port: u16, max: u32, total: Duration) -> Result<Vec<u8>, Fail> {
        follow("uno.example.com", "/inicio", max, &Limits { total, ..Default::default() }, &|_| true, &|_, p, l| fetch("127.0.0.1", port, false, p, l, false, &|| false))
    }
    fn moves(to: impl Fn(&str) -> String + Send + 'static) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>, std::sync::mpsc::Receiver<String>) {
        serve(move |s, head| {
            let path = head.split(' ').nth(1).unwrap_or("/");
            let to = to(path);
            let _ = if to.is_empty() {
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhola")
            } else {
                write!(s, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nSet-Cookie: a=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            };
        })
    }
    const LONG: Duration = Duration::from_secs(10);
    #[test]
    fn sigue_sin_mandar_nada_extra() {
        let (port, hits, heads) = moves(|p| match p {
            "/inicio" => "https://dos.example.com/medio?x=1".into(),
            "/medio?x=1" => "fin".into(),
            _ => String::new(),
        });
        assert_eq!(local(port, 2, LONG), Ok(b"hola".to_vec()));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        for (head, line) in heads.iter().take(3).zip(["GET /inicio ", "GET /medio?x=1 ", "GET /fin "]) {
            assert!(head.starts_with(line), "{head}");
            let names: Vec<_> = head.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, _)| k.to_ascii_lowercase()).collect();
            assert!(names.iter().all(|n| ["connection", "user-agent", "host"].contains(&n.as_str())), "{names:?}");
        }
        // Con un salto menos no alcanza, y no se pide de más.
        assert_eq!(local(port, 1, LONG), Err(NetError::BadResponse.into()));
        assert_eq!(hits.load(Ordering::SeqCst), 5);
        assert_eq!(local(port, 0, LONG), Err(NetError::BadResponse.into()));
    }
    #[test]
    fn se_detiene_ante_un_destino_prohibido() {
        for to in ["http://dos.example.com/", "https://192.168.1.1/", "https://localhost/", "//router/"] {
            let (port, hits, _rx) = moves(move |_| to.into());
            assert_eq!(local(port, 5, LONG), Err(NetError::NotSecure.into()), "{to}");
            assert_eq!(hits.load(Ordering::SeqCst), 1);
        }
        assert_eq!(follow("127.0.0.1", "/", 5, &Limits::default(), &|_| true, &|_, _, _| panic!("no debe pedirse")), Err(NetError::NotSecure.into()));
    }
    /// Cada servidor inventado va a su propio puerto: así se ve a quién se llegó a conectar.
    #[test]
    fn un_servidor_no_permitido_no_recibe_conexion() {
        let (one, hits_one, _a) = moves(|p| if p == "/inicio" { "/aqui".into() } else { "https://DOS.example.com./x".into() });
        let (two, hits_two, _b) = moves(|_| String::new());
        let run = |allow: &dyn Fn(&str) -> bool| {
            follow("uno.example.com", "/inicio", 5, &Limits::default(), allow, &|h, p, l| fetch("127.0.0.1", if h == "uno.example.com" { one } else { two }, false, p, l, false, &|| false))
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let r = run(&|h| {
            asked.borrow_mut().push(h.to_owned());
            h == "uno.example.com"
        });
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!((r, hits_one.load(Ordering::SeqCst), hits_two.load(Ordering::SeqCst)), (Err(NetError::NotSecure.into()), 2, 0));
        assert_eq!(*asked.borrow(), ["uno.example.com", "dos.example.com"]);
        assert_eq!(run(&|h| h.ends_with(".example.com")), Ok(b"hola".to_vec()));
        assert_eq!(hits_two.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn el_plazo_cubre_todos_los_saltos() {
        let (port, hits, _rx) = serve(|s, _| {
            std::thread::sleep(Duration::from_millis(300));
            let _ = s.write_all(b"HTTP/1.1 302 Found\r\nLocation: /otra\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        let t = Instant::now();
        assert_eq!(local(port, 50, Duration::from_millis(800)), Err(NetError::Timeout.into()));
        assert!(t.elapsed() < Duration::from_secs(4) && hits.load(Ordering::SeqCst) < 6);
    }
    /// Un nombre de internet que en realidad apunta a esta PC se corta al resolverlo, antes de pedir nada.
    #[test]
    fn un_nombre_que_resuelve_a_esta_pc() {
        let (port, _, heads) = moves(|_| String::new());
        let r = fetch("localhost", port, false, "/", &Limits::default(), true, &|| false);
        assert!(matches!(r, Err(Fail::Error(NetError::NotSecure))));
        assert!(heads.recv_timeout(Duration::from_millis(300)).map_or(true, |h| h.is_empty()), "no llegó ninguna petición");
        assert!(matches!(fetch("localhost", port, false, "/", &Limits::default(), false, &|| false), Ok(Reply::Body(_))));
    }
    #[test]
    fn una_redireccion_sin_destino() {
        let (port, _, _rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 301 Moved\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        assert_eq!(local(port, 3, LONG), Err(NetError::Server(301).into()));
    }
}
