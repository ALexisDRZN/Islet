//! Quita del título lo que los reproductores le cuelgan y que impide encontrar la canción.
use crate::problem::{clean, fold};

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
}
impl Song {
    /// El primero de la lista, para buscar cuando el servicio los escribe de otra forma.
    pub fn main_artist(&self) -> &str {
        let low = ascii_lower(&self.artist);
        let cut = [",", ";", " & ", " feat", " ft", " x ", " con ", " / "].iter().filter_map(|s| low.find(s)).filter(|i| *i > 0).min();
        self.artist[..cut.unwrap_or(self.artist.len())].trim()
    }
}

/// Palabras que delatan un paréntesis que no es parte del nombre.
const NOISE: [&str; 32] = [
    "official", "oficial", "video", "vídeo", "audio", "lyric", "lyrics", "letra", "clip", "videoclip", "visualizer", "visualiser", "remaster", "remastered", "remasterizado",
    "remasterizada", "mv", "hd", "hq", "4k", "explicit", "explícito", "feat", "ft", "featuring", "prod", "produced", "karaoke", "subtitulado", "ost", "color", "m/v",
];
/// "Canción - Remastered 2011": tras el último guion, una versión y no un nombre.
const VERSION: [&str; 16] =
    ["remaster", "remastered", "remasterizado", "remasterizada", "live", "vivo", "version", "versión", "edit", "mix", "mono", "stereo", "acoustic", "acústico", "demo", "bonus"];

/// Un archivo de video, un documento o la grabación de una reunión: su nombre no sale de la PC aunque el reproductor diga
/// que es música. Más vale quedarse sin la letra de una canción que se llame así.
pub fn is_private(title: &str) -> bool {
    const FILES: [&str; 40] = [
        "mp3", "m4a", "m4b", "aac", "wav", "wma", "flac", "ogg", "oga", "opus", "aiff", "amr", "3gp", "mp4", "m4v", "mkv", "avi", "mov", "wmv", "webm", "mpg", "mpeg", "flv", "mts", "m2ts", "vob", "doc",
        "docx", "pdf", "ppt", "pptx", "xls", "xlsx", "txt", "csv", "zip", "jpg", "png", "vtt", "srt",
    ];
    const MEETINGS: [&str; 16] = [
        "reunión", "reunion", "reuniones", "junta", "videollamada", "videollamadas", "videoconferencia", "videoconference", "teleconferencia", "webinar", "webinario", "meeting", "meetings", "standup", "gmt", "minuta",
    ];
    let low = title.to_lowercase();
    let file = |w: &str| w.trim_end_matches(|c: char| !c.is_alphanumeric()).rsplit_once('.').is_some_and(|(_, e)| FILES.contains(&e));
    // "GMT20260309-150000_Recording": las cifras se separan de las letras.
    let words = || low.split(|c: char| !c.is_alphabetic());
    low.split_whitespace().any(file) || words().any(|w| MEETINGS.contains(&w)) || has_date(&low)
}
/// "2026-03-09", "9/3/2026", "2026_03_09", "20260309".
fn has_date(s: &str) -> bool {
    let year = |n: u32| (1990..2100).contains(&n);
    let (month, day) = (|n: u32| (1..=12).contains(&n), |n: u32| (1..=31).contains(&n));
    let runs: Vec<(usize, &str)> = s.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).map(|d| (d.as_ptr() as usize - s.as_ptr() as usize, d)).collect();
    let n = |d: &str| d.parse::<u32>().unwrap_or(0);
    let whole = runs.iter().any(|(_, d)| d.len() == 8 && year(n(&d[..4])) && month(n(&d[4..6])) && day(n(&d[6..])));
    whole || runs.windows(3).any(|w| {
        let next = |a: (usize, &str), b: (usize, &str)| b.0 == a.0 + a.1.len() + 1 && matches!(s.as_bytes()[b.0 - 1], b'-' | b'_' | b'.' | b'/');
        let (a, b, c) = (n(w[0].1), n(w[1].1), n(w[2].1));
        next(w[0], w[1]) && next(w[1], w[2]) && (year(a) && month(b) && day(c) || year(c) && (month(a) && day(b) || day(a) && month(b)))
    })
}

/// `browser`: el "artista" suele ser el canal y el título traer "Artista - Canción".
pub fn song(title: &str, artist: &str, browser: bool) -> Song {
    let title = clean(&plain(title), 200);
    let mut artist = clean(&plain(artist), 200);
    for tail in [" - Topic", " - Tema", "VEVO", " Official", " Oficial"] {
        if let Some(a) = artist.strip_suffix(tail).filter(|a| !a.trim().is_empty()) {
            artist = a.trim().into();
        }
    }
    let mut title = title.split(" | ").next().unwrap_or_default().to_owned();
    title = without_brackets(&title);
    if let Some((head, tail)) = split_last_dash(&title) {
        if has_word(tail, &VERSION) {
            title = head.into();
        }
    }
    if let Some((left, right)) = split_first_dash(&title) {
        let (l, a) = (fold(left), fold(&artist));
        let same = !l.is_empty() && !a.is_empty() && (l.contains(&a) || a.contains(&l));
        if same || browser || artist.is_empty() {
            (artist, title) = (if same && !browser { artist } else { left.into() }, right.into());
        }
    }
    for word in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(i) = ascii_lower(&title).find(word).filter(|i| *i > 0) {
            title.truncate(i);
        }
    }
    let trim = |s: &str| s.trim_matches(|c: char| c.is_whitespace() || "\"“”-–—".contains(c)).to_owned();
    Song { title: trim(&title), artist: trim(&artist) }
}

/// Minúsculas sin mover ningún byte: los índices valen también en el original.
fn ascii_lower(s: &str) -> String {
    s.to_ascii_lowercase()
}
/// Sin emojis ni signos decorativos.
fn plain(s: &str) -> String {
    s.chars().filter(|c| !matches!(*c as u32, 0x2190..=0x2BFF | 0xFE00..=0xFE0F | 0x1F000..=0x1FAFF | 0x200B..=0x200F | 0xE000..=0xF8FF)).collect()
}
fn has_word(s: &str, words: &[&str]) -> bool {
    let low = s.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric() && c != '/').any(|w| words.contains(&w))
}
fn split_first_dash(s: &str) -> Option<(&str, &str)> {
    [" - ", " – ", " — "].iter().filter_map(|d| s.split_once(d)).min_by_key(|(l, _)| l.len()).filter(|(l, r)| !l.trim().is_empty() && !r.trim().is_empty())
}
fn split_last_dash(s: &str) -> Option<(&str, &str)> {
    [" - ", " – ", " — "].iter().filter_map(|d| s.rsplit_once(d)).max_by_key(|(l, _)| l.len()).filter(|(l, _)| !l.trim().is_empty())
}
/// Quita los paréntesis y corchetes con palabras de `NOISE`; los demás ("(I Can't Get No)") se quedan.
fn without_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find(['(', '[', '【']) {
        let (before, from) = rest.split_at(open);
        out.push_str(before);
        let first = from.chars().next().map_or(1, char::len_utf8);
        let Some(end) = from.find([')', ']', '】']) else {
            // Un título cortado: si lo que queda es ruido, sobra.
            if !has_word(&from[first..], &NOISE) {
                out.push_str(from);
            }
            return clean(&out, 200);
        };
        let close = end + from[end..].chars().next().map_or(1, char::len_utf8);
        if !has_word(&from[first..end.max(first)], &NOISE) {
            out.push_str(&from[..close]);
        }
        rest = &from[close..];
    }
    out.push_str(rest);
    clean(&out, 200)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(title: &str, artist: &str, browser: bool, want: (&str, &str)) {
        let s = song(title, artist, browser);
        assert_eq!((s.title.as_str(), s.artist.as_str()), want, "{title}");
    }
    #[test]
    fn titulos() {
        check("Luna de Papel (Official Video)", "Los Inventados", false, ("Luna de Papel", "Los Inventados"));
        check("Luna de Papel [4K] 🎵", "Los Inventados - Topic", true, ("Luna de Papel", "Los Inventados"));
        check("Los Inventados - Luna de Papel (Letra)", "Canal de Letras", true, ("Luna de Papel", "Los Inventados"));
        check("Los Inventados – Luna de Papel", "Los Inventados", false, ("Luna de Papel", "Los Inventados"));
        check("Luna de Papel - Remastered 2011", "Los Inventados", false, ("Luna de Papel", "Los Inventados"));
        check("Luna de Papel - En vivo", "Los Inventados", false, ("Luna de Papel", "Los Inventados"));
        check("Luna de Papel - Parte Dos", "Los Inventados", false, ("Luna de Papel - Parte Dos", "Los Inventados"));
        check("(No Me Digas) Que Llueve", "X", false, ("(No Me Digas) Que Llueve", "X"));
        check("Luna de Papel (feat. Otra Persona)", "X", false, ("Luna de Papel", "X"));
        check("Luna de Papel ft. Otra Persona | Sello", "X", false, ("Luna de Papel", "X"));
        check("Vida", "X", false, ("Vida", "X"));
        check("Videojuego (Color)", "X", false, ("Videojuego", "X"));
        check("Luna (Official Vid", "InventadosVEVO", false, ("Luna", "Inventados"));
        check("", "", true, ("", ""));
        for odd in ["(", ")", "[)", "((()", "–", " - ", "ñ(ñ", "İ ft. x", "】(", "(【video】)"] {
            song(odd, odd, true);
        }
    }
    #[test]
    fn nombres_que_no_salen_de_la_pc() {
        for t in [
            "Cliente X - Reunión.mp4", "Cliente X.MKV", "contrato final.docx", "Informe.pdf - Visor", "Reunión con Cliente X", "Weekly meeting", "GMT20260309-150000_Recording", "Llamada 2026-03-09 15.30",
            "Cliente 9/3/2026", "Cliente_2026_03_09", "WIN_20260309_15_30_00_Pro", "Videollamada: Ana", "«nota de voz.m4a»",
        ] {
            assert!(is_private(t), "{t}");
        }
        for t in ["Luna de Papel", "1999", "24/7", "Mr. Brightside", "Sr. Cobranza", "B.o.B", "T.N.T.", "Luna - Remastered 2011", "7 rings", "10.000 maneras", "Reunidos", "99 1/2 99", "", "ñ.ñ", "Sinfonía n.º 9, op. 125"] {
            assert!(!is_private(t), "{t}");
        }
    }
    #[test]
    fn artista_principal() {
        for (a, m) in [("Uno, Dos & Tres", "Uno"), ("Uno feat. Dos", "Uno"), ("Uno", "Uno"), ("Malú", "Malú"), (", Raro", ", Raro")] {
            assert_eq!(Song { title: String::new(), artist: a.into() }.main_artist(), m);
        }
    }
}
