//! Enlaces: el secreto del calendario, que nunca se muestra, y el de la reunión de un evento.
use std::fmt;

/// Reunión en línea a la que se puede entrar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Join {
    /// "Meet", "Teams", "Zoom" o "Webex".
    pub service: &'static str,
    /// Siempre https y en el sitio de ese servicio.
    pub url: String,
}

/// Dirección secreta: quien la tiene lee el calendario entero. Sin `Display`, y `Debug` no la enseña.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    host: String,
    path: String,
}
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret(oculto)")
    }
}

/// Por qué no sirve un enlace pegado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    NotALink,
    NotSecure,
    Unsupported,
}
impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            LinkError::Empty => "Pega el enlace secreto del calendario.",
            LinkError::NotALink => "Eso no parece un enlace de calendario.",
            LinkError::NotSecure => "El enlace debe empezar por https:// o webcal://.",
            LinkError::Unsupported => "El enlace lleva usuario, contraseña o puerto, e Islet no los admite.",
        })
    }
}
impl std::error::Error for LinkError {}

fn strip_scheme<'a>(s: &'a str, scheme: &str) -> Option<&'a str> {
    let (a, b) = s.split_at_checked(scheme.len())?;
    a.eq_ignore_ascii_case(scheme).then_some(b)
}
/// (servidor, ruta con consulta) de lo que sigue a "https://".
fn split(rest: &str) -> Result<(String, &str), LinkError> {
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?', '\\']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let authority = authority.strip_suffix(":443").unwrap_or(authority);
    if authority.contains(['@', ':']) {
        return Err(LinkError::Unsupported);
    }
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if authority.len() > 253 || !authority.contains('.') || !authority.split('.').all(label) || path.contains('\\') {
        return Err(LinkError::NotALink);
    }
    Ok((authority.to_ascii_lowercase(), path))
}

impl Secret {
    pub fn parse(text: &str) -> Result<Self, LinkError> {
        let s = text.trim().trim_matches(['<', '>', '"', '\'']).trim();
        if s.is_empty() {
            return Err(LinkError::Empty);
        }
        if s.len() > 4096 || s.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(LinkError::NotALink);
        }
        let Some(rest) = ["https://", "webcal://", "webcals://"].iter().find_map(|p| strip_scheme(s, p)) else {
            return Err(if s.contains("://") { LinkError::NotSecure } else { LinkError::NotALink });
        };
        let (host, path) = split(rest)?;
        // Lo que no es ASCII viaja codificado.
        let mut p = if path.starts_with('/') { String::new() } else { "/".into() };
        for b in path.bytes() {
            if b.is_ascii_graphic() {
                p.push(b as char);
            } else {
                p.push_str(&format!("%{b:02X}"));
            }
        }
        Ok(Self { host, path: p })
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    /// Solo para cifrarlo.
    pub fn expose(&self) -> String {
        format!("https://{}{}", self.host, self.path)
    }
    /// Nombre mientras el calendario no diga el suyo. No sale nada del enlace.
    pub fn provider(&self) -> &'static str {
        let is = |h: &str| on(&self.host, h);
        if is("google.com") {
            "Google"
        } else if is("icloud.com") {
            "iCloud"
        } else if is("outlook.com") || is("live.com") || is("office365.com") || is("office.com") {
            "Outlook"
        } else {
            "Calendario"
        }
    }
}
/// A dónde puede mandar un servidor de calendarios: a sí mismo o a otro de los grandes servicios. El enlace es secreto, así
/// que a cualquier otro sitio no se le entrega.
pub fn may_follow(from: &str, to: &str) -> bool {
    to == from || ["icloud.com", "google.com", "live.com", "outlook.com", "office.com", "office365.com"].iter().any(|s| on(to, s))
}
fn on(host: &str, site: &str) -> bool {
    host.strip_suffix(site).is_some_and(|r| r.is_empty() || r.ends_with('.'))
}

/// Primer enlace para entrar a una reunión que haya en el texto. Se exige también la ruta: los mismos sitios sirven
/// páginas de ayuda y opciones que no llevan a ninguna reunión.
pub fn join(text: &str) -> Option<Join> {
    let mut rest = text;
    // Un texto hostil puede traer miles de enlaces.
    for _ in 0..50 {
        // `to_ascii_lowercase` conserva las posiciones.
        let at = rest.as_bytes().windows(8).position(|w| w.eq_ignore_ascii_case(b"https://"))?;
        let from = &rest[at..];
        let end = from.find(|c: char| !c.is_ascii_graphic() || matches!(c, '"' | '<' | '>' | '\\' | '`' | '{' | '}' | '|' | '^')).unwrap_or(from.len());
        let url = from[..end].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?', '\'', '*']);
        if let Some(j) = service(url) {
            return Some(j);
        }
        rest = &from[8..];
    }
    None
}
fn service(url: &str) -> Option<Join> {
    if url.len() > 2048 {
        return None;
    }
    let (host, path) = split(url.get(8..)?).ok()?;
    let starts = |list: &[&str]| list.iter().any(|p| path.len() > p.len() && path.starts_with(p));
    let service = if host == "meet.google.com" {
        let code = path.trim_start_matches('/').split(['?', '/']).next()?;
        let meeting = code.len() >= 9 && code.contains('-') && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        (meeting || starts(&["/lookup/"])).then_some("Meet")
    } else if host == "teams.microsoft.com" || host == "teams.live.com" || host == "teams.cloud.microsoft" {
        starts(&["/l/meetup-join/", "/meet/"]).then_some("Teams")
    } else if on(&host, "zoom.us") || on(&host, "zoom.com") || on(&host, "zoomgov.com") {
        starts(&["/j/", "/w/", "/s/", "/my/", "/wc/"]).then_some("Zoom")
    } else if on(&host, "webex.com") {
        (starts(&["/meet/", "/join/"]) || path.contains("/j.php?")).then_some("Webex")
    } else {
        None
    }?;
    Some(Join { service, url: format!("https://{}", url.get(8..)?.split('#').next()?) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn j(s: &str) -> Option<(&'static str, String)> {
        join(s).map(|j| (j.service, j.url))
    }
    #[test]
    fn a_donde_se_sigue() {
        assert!(may_follow("p01-caldav.icloud.com", "p64-caldav.icloud.com") && may_follow("cal.ejemplo.mx", "cal.ejemplo.mx") && may_follow("outlook.live.com", "outlook.office365.com"));
        assert!(!may_follow("cal.ejemplo.mx", "ejemplo.mx") && !may_follow("calendar.google.com", "google.com.malo.net") && !may_follow("calendar.google.com", "migoogle.com"));
    }
    #[test]
    fn enlaces_de_reunion() {
        assert_eq!(j("Video: https://meet.google.com/abc-defg-hij\nO llama"), Some(("Meet", "https://meet.google.com/abc-defg-hij".into())));
        assert_eq!(j("Unirse<https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%22Tid%22%7d>"), Some(("Teams", "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%22Tid%22%7d".into())));
        assert_eq!(j("https://aka.ms/x https://teams.microsoft.com/meetingOptions/?a=1 HTTPS://us02web.ZOOM.us/j/8123?pwd=aB.1)."), Some(("Zoom", "https://us02web.ZOOM.us/j/8123?pwd=aB.1".into())));
        assert_eq!(j("(https://acme.webex.com/acme/j.php?MTID=m1)"), Some(("Webex", "https://acme.webex.com/acme/j.php?MTID=m1".into())));
    }
    #[test]
    fn enlaces_que_no_lo_son() {
        for s in [
            "", "https://", "http://meet.google.com/abc-defg-hij", "https://meet.google.com", "https://meet.google.com/", "https://meet.google.com@malo.example/abc-defg-hij",
            "https://meet.google.com.malo.example/abc-defg-hij", "https://malozoom.us/j/1", "https://zoom.us/u/abc", "https://zoom.us/j/", "https://zoom.us:8443/j/1",
            "https://meet.google.com\\@malo.example/abc-defg-hij", "https://support.google.com/meet", "javascript:https//zoom.us/j/1", "https://éé€",
        ] {
            assert_eq!(join(s), None, "{s}");
        }
        assert_eq!(join(&"https://".repeat(100_000)), None);
        assert_eq!(join(&("https://zoom.us/j/".to_owned() + &"1".repeat(5000))), None);
    }
    #[test]
    fn enlace_del_calendario() {
        let s = Secret::parse("  webcal://P12-Caldav.iCloud.com/published/2/abcÑ?x=1#y ").unwrap();
        assert_eq!((s.host(), s.path(), s.provider()), ("p12-caldav.icloud.com", "/published/2/abc%C3%91?x=1", "iCloud"));
        assert_eq!(Secret::parse(&s.expose()).unwrap(), s);
        assert_eq!(Secret::parse("https://calendar.google.com:443/calendar/ical/a%40gmail.com/private-0/basic.ics").unwrap().provider(), "Google");
        assert_eq!(Secret::parse("https://x.test?a").unwrap().path(), "/?a");
        for (t, e) in [
            (" ", LinkError::Empty),
            ("hola", LinkError::NotALink),
            ("http://a.com/b.ics", LinkError::NotSecure),
            ("file://c/a.ics", LinkError::NotSecure),
            ("https://ana:clave@a.com/b.ics", LinkError::Unsupported),
            ("https://a.com:8443/b.ics", LinkError::Unsupported),
            ("https://a.com/b c", LinkError::NotALink),
            ("https://a..com/", LinkError::NotALink),
            ("https:///x", LinkError::NotALink),
            ("https://ñ.com/x", LinkError::NotALink),
        ] {
            assert_eq!(Secret::parse(t), Err(e), "{t}");
        }
    }
    #[test]
    fn el_secreto_no_se_imprime() {
        let s = Secret::parse("https://a.com/clave-secreta").unwrap();
        assert_eq!(format!("{s:?} {:?}", Some(&s)), "Secret(oculto) Some(Secret(oculto))");
    }
}
