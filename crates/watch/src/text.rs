//! Herramientas de texto. Todo ocurre en memoria: entra un texto y sale otro.
use crate::search::folded;
use std::borrow::Cow;
use std::collections::HashSet;
use windows::Win32::Globalization::{NormalizationC, NormalizationD, NormalizeString, NORM_FORM};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextTool {
    Upper, Lower, Title, Sentence, Clean, JoinLines, SortLines, UniqueLines, StripAccents, CleanLinks, FormatJson, CompactJson, EncodeBase64, DecodeBase64, EncodeUrl, DecodeUrl,
}
impl TextTool {
    pub const ALL: [TextTool; 16] = [
        Self::Upper, Self::Lower, Self::Title, Self::Sentence, Self::Clean, Self::JoinLines, Self::SortLines, Self::UniqueLines, Self::StripAccents, Self::CleanLinks,
        Self::FormatJson, Self::CompactJson, Self::EncodeBase64, Self::DecodeBase64, Self::EncodeUrl, Self::DecodeUrl,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Upper => "MAYÚSCULAS",
            Self::Lower => "minúsculas",
            Self::Title => "Título",
            Self::Sentence => "Oración",
            Self::Clean => "Quitar formato",
            Self::JoinLines => "Quitar saltos",
            Self::SortLines => "Ordenar renglones",
            Self::UniqueLines => "Quitar repetidos",
            Self::StripAccents => "Quitar acentos",
            Self::CleanLinks => "Limpiar enlaces",
            Self::FormatJson => "Ordenar JSON",
            Self::CompactJson => "Compactar JSON",
            Self::EncodeBase64 => "A Base64",
            Self::DecodeBase64 => "De Base64",
            Self::EncodeUrl => "Codificar URL",
            Self::DecodeUrl => "Decodificar URL",
        }
    }
    /// El error se puede enseñar tal cual.
    pub fn apply(self, s: &str) -> Result<String, String> {
        Ok(match self {
            Self::Upper => s.to_uppercase(),
            Self::Lower => s.to_lowercase(),
            Self::Title => title(s),
            Self::Sentence => sentence(s),
            Self::Clean => clean(s),
            Self::JoinLines => join_lines(s),
            Self::SortLines => sort_lines(s),
            Self::UniqueLines => unique_lines(s),
            Self::StripAccents => strip_accents(s),
            Self::CleanLinks => clean_links(s),
            Self::FormatJson => return json(s, true),
            Self::CompactJson => return json(s, false),
            Self::EncodeBase64 => encode_base64(s.as_bytes()),
            Self::DecodeBase64 => return decode_base64(s),
            Self::EncodeUrl => encode_url(s),
            Self::DecodeUrl => return decode_url(s),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts { /// Como los ve una persona: "é" y "👨‍👩‍👧" cuentan uno.
    pub characters: usize, pub without_spaces: usize, pub words: usize, pub lines: usize }
pub fn count(s: &str) -> Counts {
    let mut n = Counts { lines: s.lines().count(), ..Default::default() };
    let (mut joined, mut flag) = (false, false);
    for c in s.chars() {
        if matches!(c, '\r' | '\n') { (joined, flag) = (false, false); continue; }
        // Lo que se pega al carácter anterior: acentos sueltos, variantes, tonos de piel y uniones de emoji.
        let extends = is_combining(c) || matches!(c, '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}');
        // Las banderas son dos letras especiales.
        let regional = matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
        let starts = !extends && !joined && !(regional && flag) && !is_invisible(c);
        flag = regional && !flag;
        joined = c == '\u{200d}';
        if starts { n.characters += 1; n.without_spaces += usize::from(!c.is_whitespace()); }
    }
    // Un guion o un signo suelto no es una palabra.
    n.words = s.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    n
}
fn is_combining(c: char) -> bool { matches!(c, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5bd}' | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{93c}' | '\u{94d}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe20}'..='\u{fe2f}') }
/// No se ven y estorban al buscar o comparar. Las uniones de emoji y de persa (U+200D, U+200C) sí hacen falta.
fn is_invisible(c: char) -> bool { matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}') }

/// Salto de línea que usa el texto, para devolverlo igual.
fn newline(s: &str) -> &'static str { if s.contains("\r\n") { "\r\n" } else { "\n" } }
fn capital(word: &str, out: &mut String) {
    // Los signos de delante no cuentan: "¿qué" -> "¿Qué".
    let mut pending = true;
    for c in word.chars() {
        if pending && c.is_alphanumeric() { pending = false; out.extend(c.to_uppercase()); } else { out.push(c); }
    }
}
/// Aplica `f` a cada palabra sin tocar los espacios.
fn map_words(s: &str, mut f: impl FnMut(&str, &mut String)) -> String {
    let mut out = String::with_capacity(s.len());
    for piece in s.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        f(word, &mut out);
        out.push_str(&piece[word.len()..]);
    }
    out
}
fn title(s: &str) -> String {
    const SMALL: [&str; 38] = ["a", "al", "ante", "con", "contra", "de", "del", "desde", "e", "el", "en", "entre", "hacia", "hasta", "la", "las", "lo", "los", "ni", "o", "para", "pero", "por", "que", "se", "sin", "sobre", "su", "tras", "u", "un", "una", "y", "of", "the", "and", "to", "for"];
    let mut start = true;
    map_words(&s.to_lowercase(), |word, out| {
        if word.is_empty() { return; }
        if start || !SMALL.contains(&word.trim_matches(|c: char| !c.is_alphanumeric())) { capital(word, out); } else { out.push_str(word); }
        start = word.ends_with(['.', ':', '!', '?', '—']);
    })
}
fn sentence(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // Hace falta un espacio tras el punto: "3.5" y "a.com" siguen la frase.
    let (mut start, mut ended) = (true, false);
    for c in s.to_lowercase().chars() {
        if c.is_alphanumeric() {
            if start { out.extend(c.to_uppercase()); } else { out.push(c); }
            (start, ended) = (false, false);
            continue;
        }
        match c {
            '.' | '!' | '?' | '…' => ended = true,
            '\n' | '\u{2029}' => start = true,
            c if c.is_whitespace() && ended => start = true,
            _ => {}
        }
        out.push(c);
    }
    out
}

/// Deja texto llano: sin caracteres invisibles, espacios raros ni repetidos, y con una línea en blanco como mucho.
fn clean(s: &str) -> String {
    let nl = newline(s);
    let mut lines: Vec<String> = Vec::new();
    for line in s.lines() {
        let line: String = line.chars().filter(|c| !is_invisible(*c) && (!c.is_control() || *c == '\t')).collect();
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) { lines.push(line); }
    }
    while lines.last().is_some_and(String::is_empty) { lines.pop(); }
    lines.join(nl)
}
/// Une los renglones cortados de un PDF o un correo. Las líneas en blanco separan párrafos y se quedan.
fn join_lines(s: &str) -> String {
    let nl = newline(s);
    let mut paragraphs: Vec<String> = Vec::new();
    let mut open = false;
    for line in s.lines().map(str::trim) {
        if line.is_empty() { open = false; continue; }
        if !open { paragraphs.push(line.into()); open = true; continue; }
        let Some(p) = paragraphs.last_mut() else { continue };
        // "infor-" + "mación": la palabra se cortó al final del renglón.
        let cut = p.strip_suffix('-').is_some_and(|h| h.ends_with(char::is_alphabetic)) && line.starts_with(char::is_lowercase);
        if cut { p.pop(); } else { p.push(' '); }
        p.push_str(line);
    }
    paragraphs.join(&nl.repeat(2))
}
fn with_lines(s: &str, f: impl FnOnce(&mut Vec<&str>)) -> String {
    let nl = newline(s);
    let mut lines: Vec<&str> = s.lines().collect();
    f(&mut lines);
    let mut out = lines.join(nl);
    if s.ends_with('\n') { out.push_str(nl); }
    out
}
/// Alfabético sin distinguir acentos ni mayúsculas, y con los números por su valor: "2" antes que "10".
fn sort_lines(s: &str) -> String { with_lines(s, |lines| lines.sort_by_cached_key(|l| (natural(l), l.to_string()))) }
fn natural(line: &str) -> Vec<(u8, u128, String)> {
    let line = folded(line.trim());
    let mut parts = Vec::new();
    let mut rest = line.as_str();
    while let Some(first) = rest.chars().next() {
        let digit = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let (piece, after) = rest.split_at(end);
        // Un número larguísimo se compara como texto.
        parts.push(match piece.parse::<u128>() { Ok(n) if digit => (0, n, String::new()), _ => (1, 0, piece.to_string()) });
        rest = after;
    }
    parts
}
/// Se queda con la primera vez de cada renglón. Las líneas en blanco no son repetidas.
fn unique_lines(s: &str) -> String {
    with_lines(s, |lines| {
        let mut seen = HashSet::new();
        lines.retain(|l| l.trim().is_empty() || seen.insert(l.trim_end()));
    })
}

fn normalize(form: NORM_FORM, s: &str) -> Option<String> {
    let source: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let need = NormalizeString(form, &source, None);
        let mut out = vec![0u16; usize::try_from(need).ok()?];
        let len = NormalizeString(form, &source, Some(&mut out));
        (len > 0).then(|| String::from_utf16_lossy(&out[..len as usize]))
    }
}
/// "Canción über" -> "Cancion uber". La ñ se queda, porque es otra letra, igual que la й rusa y los signos de otras escrituras.
fn strip_accents(s: &str) -> String {
    if s.is_ascii() { return s.into(); }
    let Some(apart) = normalize(NormalizationD, s) else { return s.into() };
    let mut out = String::with_capacity(apart.len());
    let mut base = ' ';
    for c in apart.chars() {
        if !is_combining(c) { base = c; out.push(c); continue; }
        if !base.is_ascii_alphabetic() || (c == '\u{303}' && matches!(base, 'n' | 'N')) { out.push(c); }
    }
    normalize(NormalizationC, &out).unwrap_or(out)
}

/// Quita de cada enlace lo que solo sirve para seguir a quien lo abre.
fn clean_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = ["https://", "http://"].iter().filter_map(|p| rest.find(p)).min() {
        out.push_str(&rest[..at]);
        let end = rest[at..].find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '«' | '»' | '“' | '”')).map_or(rest.len(), |e| at + e);
        out.push_str(&clean_link(&rest[at..end]));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}
fn clean_link(url: &str) -> Cow<'_, str> {
    let (head, fragment) = url.split_once('#').map_or((url, None), |(h, f)| (h, Some(f)));
    let Some((base, query)) = head.split_once('?') else { return Cow::Borrowed(url) };
    let host = base.split("//").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_ascii_lowercase();
    // Un punto o paréntesis pegado al final es de la frase.
    let end = query.trim_end_matches(['.', ',', ';', ')', ']', '!', '?', '\'']).len();
    let (query, tail) = if fragment.is_none() { query.split_at(end) } else { (query, "") };
    let kept: Vec<&str> = query.split('&').filter(|p| !is_tracker(p.split('=').next().unwrap_or(""), &host)).collect();
    if kept.len() == query.split('&').count() { return Cow::Borrowed(url); }
    let mut out = base.to_string();
    if !kept.is_empty() { out.push('?'); out.push_str(&kept.join("&")); }
    out.push_str(tail);
    if let Some(f) = fragment { out.push('#'); out.push_str(f); }
    Cow::Owned(out)
}
fn is_tracker(name: &str, host: &str) -> bool {
    const ANY: [&str; 27] = [
        "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "yclid", "twclid", "ttclid", "li_fat_id", "igshid", "igsh", "mc_cid", "mc_eid", "mkt_tok", "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp",
        "hsctatracking", "vero_id", "oly_anon_id", "oly_enc_id", "_openstat", "srsltid",
    ];
    let name = name.to_ascii_lowercase();
    // Un nombre tan corto puede ser importante en otro sitio: solo donde se sabe qué es.
    let on = |sites: &[&str]| sites.iter().any(|s| host == *s || host.strip_suffix(s).is_some_and(|h| h.ends_with('.')));
    name.starts_with("utm_") || ANY.contains(&name.as_str())
        || (name == "si" && on(&["youtube.com", "youtu.be", "spotify.com"])) || (name == "feature" && on(&["youtube.com", "youtu.be"]))
        || (matches!(name.as_str(), "s" | "t" | "ref_src" | "ref_url") && on(&["twitter.com", "x.com"]))
        || (matches!(name.as_str(), "tag" | "ref" | "ref_" | "pd_rd_r" | "pd_rd_w" | "pd_rd_wg" | "pd_rd_i" | "pf_rd_p" | "pf_rd_r" | "linkcode" | "ascsubtag") && host.contains("amazon."))
        || (matches!(name.as_str(), "_t" | "_r" | "is_from_webapp" | "sender_device") && on(&["tiktok.com"]))
}

/// Da formato sin rehacer el contenido: conserva el orden, los números enormes y las claves repetidas.
fn json(s: &str, pretty: bool) -> Result<String, String> {
    let s = s.trim_start_matches('\u{feff}').trim();
    if s.is_empty() { return Err("No hay texto".into()); }
    if let Err(e) = serde_json::from_str::<serde::de::IgnoredAny>(s) { return Err(format!("El JSON tiene un error en el renglón {}, columna {}", e.line(), e.column())); }
    let mut out = String::with_capacity(s.len() * 2);
    let mut depth = 0usize;
    let line = |out: &mut String, depth: usize| if pretty { out.push('\n'); out.extend(std::iter::repeat_n("  ", depth)); };
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '\\' { out.extend(chars.next()); } else if c == '"' { break; }
                }
            }
            '{' | '[' => {
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                out.push(c);
                if let Some(end) = chars.next_if(|c| matches!(c, '}' | ']')) { out.push(end); } else { depth += 1; line(&mut out, depth); }
            }
            '}' | ']' => { depth = depth.saturating_sub(1); line(&mut out, depth); out.push(c); }
            ',' => { out.push(','); line(&mut out, depth); }
            ':' => out.push_str(if pretty { ": " } else { ":" }),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Ok(out)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..4 { out.push(if i <= chunk.len() { BASE64[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' }); }
    }
    out
}
/// También la variante para direcciones (`-` y `_`), con renglones cortados o sin el relleno final.
fn decode_base64(s: &str) -> Result<String, String> {
    let bad = || Err("No es Base64".to_string());
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let body = clean.strip_suffix(b"==").or_else(|| clean.strip_suffix(b"=")).unwrap_or(&clean);
    if body.is_empty() || body.len() % 4 == 1 { return bad(); }
    let mut out = Vec::with_capacity(body.len() / 4 * 3 + 2);
    for chunk in body.chunks(4) {
        let mut n = 0u32;
        for b in chunk {
            let b = match b { b'-' => b'+', b'_' => b'/', b => *b };
            let Some(v) = BASE64.iter().position(|c| *c == b) else { return bad() };
            n = n << 6 | v as u32;
        }
        n <<= 6 * (4 - chunk.len());
        out.extend(&n.to_be_bytes()[1..chunk.len()]);
    }
    String::from_utf8(out).map_err(|_| "Contiene un archivo, no texto".into())
}

/// Codifica todo lo que no sea letra, número o `-_.~`, para usarlo como valor dentro de una dirección.
fn encode_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}
fn decode_url(s: &str) -> Result<String, String> {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => { out.push((a * 16 + b) as u8); i += 3; continue; }
            // El "+" solo es un espacio en los valores de un formulario, después del "?".
            (b'+', ..) if bytes[..i].contains(&b'?') => out.push(b' '),
            (b, ..) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).map_err(|_| "Usa una codificación que no es UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use TextTool::*;
    fn check(tool: TextTool, list: &[(&str, &str)]) { for (from, to) in list { assert_eq!(tool.apply(from).as_deref(), Ok(*to), "{tool:?}: {from:?}"); } }

    #[test]
    fn mayusculas() {
        check(Upper, &[("canción ñ straße", "CANCIÓN Ñ STRASSE"), ("", "")]);
        check(Lower, &[("ÁRBOL Ñ ΟΔΟΣ", "árbol ñ οδος")]);
        check(Title, &[("EL SEÑOR de los ANILLOS", "El Señor de los Anillos"), ("¿qué  es\testo?\r\nla casa", "¿Qué  Es\tEsto?\r\nLa Casa"), ("fin. la otra", "Fin. La Otra"), ("(árbol) de «élite»", "(Árbol) de «Élite»"), ("  ", "  ")]);
        check(Sentence, &[("HOLA MUNDO. ¿CÓMO ESTÁS? bien", "Hola mundo. ¿Cómo estás? Bien"), ("cuesta 3.5 en a.com ok", "Cuesta 3.5 en a.com ok"), ("uno\ndos", "Uno\nDos"), ("¡ñandú!", "¡Ñandú!"), ("fin… otra", "Fin… Otra")]);
    }
    #[test]
    fn limpiar() {
        check(Clean, &[
            ("  hola \u{a0}\u{a0} mundo  ", "hola mundo"), ("a\u{200b}b\u{ad}c\u{feff}", "abc"), ("a\r\n\r\n\r\n\r\nb\r\n", "a\r\n\r\nb"), ("\n\na", "a"), ("👨\u{200d}👩\u{200d}👧  x", "👨\u{200d}👩\u{200d}👧 x"), ("a\tb\u{7}", "a b"), ("", ""),
        ]);
        check(JoinLines, &[("una infor-\nmación muy\nlarga", "una información muy larga"), ("p1 a\np1 b\n\n\np2", "p1 a p1 b\n\np2"), ("a\r\nb", "a b"), ("Ana-\nMaría", "Ana- María"), ("5-\n6", "5- 6"), ("\n\n", "")]);
    }
    #[test]
    fn renglones() {
        check(SortLines, &[("ñu\nárbol\nZorro\nbeso\nAra", "Ara\nárbol\nbeso\nñu\nZorro"), ("a10\na2\na1", "a1\na2\na10"), ("b\r\na\r\n", "a\r\nb\r\n"), ("99999999999999999999999999999999999999999999\n1", "1\n99999999999999999999999999999999999999999999"), ("", "")]);
        check(UniqueLines, &[("a\nb\na\nA\n\n\nb  ", "a\nb\nA\n\n"), ("x\r\nx\r\n", "x\r\n")]);
    }
    #[test]
    fn acentos() {
        check(StripAccents, &[("Canción über Ñandú ñ", "Cancion uber Ñandu ñ"), ("n\u{303} e\u{301}", "ñ e"), ("й がぎ हिन्दी", "й がぎ हिन्दी"), ("Ç Å Ệ", "C A E"), ("abc", "abc"), ("😀 é", "😀 e"), ("ß ø", "ß ø"), ("", "")]);
    }
    #[test]
    fn enlaces() {
        check(CleanLinks, &[
            ("https://a.com/x?utm_source=b&id=5&fbclid=zz", "https://a.com/x?id=5"), ("https://a.com/?utm_source=b", "https://a.com/"), ("https://a.com/?UTM_Source=b#parte", "https://a.com/#parte"),
            ("Mira https://youtu.be/abc?si=XyZ&t=30, vale", "Mira https://youtu.be/abc?t=30, vale"), ("(https://youtu.be/abc?si=XyZ).", "(https://youtu.be/abc)."), ("https://a.com/?si=1&s=2&t=3&ref=4", "https://a.com/?si=1&s=2&t=3&ref=4"),
            ("https://x.com/u/status/1?s=20&t=ab", "https://x.com/u/status/1"), ("https://www.amazon.com.mx/dp/B0?tag=x&th=1", "https://www.amazon.com.mx/dp/B0?th=1"), ("https://notx.com/?s=1", "https://notx.com/?s=1"),
            ("https://a.com/b?x=1&&y=%20ñ#utm_source=1", "https://a.com/b?x=1&&y=%20ñ#utm_source=1"), ("sin enlaces ? utm_source=1", "sin enlaces ? utm_source=1"), ("http://a.co?gclid=1 y https://b.co?q=2", "http://a.co y https://b.co?q=2"), ("https://", "https://"),
        ]);
    }
    #[test]
    fn json_fiel() {
        check(FormatJson, &[
            (r#"{"b":1,"a":[1,2,{}],"c":"x, y: {\"z\"}"}"#, "{\n  \"b\": 1,\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"c\": \"x, y: {\\\"z\\\"}\"\n}"), ("[ ]", "[]"), ("12345678901234567890123.10", "12345678901234567890123.10"), (r#"{"a":1,"a":2}"#, "{\n  \"a\": 1,\n  \"a\": 2\n}"), ("\"ñ 😀\"", "\"ñ 😀\""),
        ]);
        check(CompactJson, &[("{ \"a b\" : [ 1 , 2 ] ,\n \"c\" : { } }", r#"{"a b":[1,2],"c":{}}"#)]);
        assert_eq!(FormatJson.apply("{\n\"a\": }"), Err("El JSON tiene un error en el renglón 2, columna 6".into()));
        for bad in ["", "  ", "{", "{'a':1}", "[1,]", "hola", "{} {}", &"[".repeat(5000)] { assert!(FormatJson.apply(bad).is_err()); }
    }
    #[test]
    fn base64() {
        check(EncodeBase64, &[("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("ñ😀", "w7Hwn5iA")]);
        check(DecodeBase64, &[("Zg==", "f"), ("Zg", "f"), ("Zm9v\r\nZm9v", "foofoo"), ("w7Hwn5iA", "ñ😀"), ("Pz8_Pj4-", "???>>>")]);
        for bad in ["", "=", "A", "hola mundo!", "Zg=a", "ñ"] { assert_eq!(DecodeBase64.apply(bad), Err("No es Base64".into()), "{bad}"); }
        assert_eq!(DecodeBase64.apply("/////w=="), Err("Contiene un archivo, no texto".into()));
    }
    #[test]
    fn url() {
        check(EncodeUrl, &[("a b&ñ/😀~", "a%20b%26%C3%B1%2F%F0%9F%98%80~")]);
        check(DecodeUrl, &[("a%20b%26%C3%B1", "a b&ñ"), ("100% y %zz %4", "100% y %zz %4"), ("c++", "c++"), ("http://a+b?q=c+d%2B", "http://a+b?q=c d+"), ("ñ%41", "ñA")]);
        assert!(DecodeUrl.apply("%FF").is_err());
    }
    #[test]
    fn contar() {
        assert_eq!(count(""), Counts::default());
        assert_eq!(count("Hola, ¿qué tal?\r\n— bien\n"), Counts { characters: 21, without_spaces: 18, words: 4, lines: 2 });
        for (s, n) in [("e\u{301}", 1), ("👨\u{200d}👩\u{200d}👧", 1), ("👍🏽", 1), ("🇲🇽🇪🇸", 2), ("❤\u{fe0f}", 1), ("a\u{200b}b", 2), ("微信", 2)] { assert_eq!(count(s).characters, n, "{s}"); }
    }
    #[test]
    fn ida_y_vuelta_y_sin_panico() {
        let odd = ["", "\0", "\r", "\n\r\n", "ﷺ e\u{301}\u{301}", "a\u{202e}b", "?&=#", "https://?#&", "\u{10ffff}", "%", "\"\\", "---\n-\n", "😀-\nb"];
        for s in odd {
            for t in TextTool::ALL { let _ = t.apply(s); }
            count(s);
            assert_eq!(decode_url(&encode_url(s)).as_deref(), Ok(s));
            if !s.is_empty() { assert_eq!(decode_base64(&encode_base64(s.as_bytes())).as_deref(), Ok(s)); }
        }
        let names: HashSet<_> = TextTool::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(names.len(), TextTool::ALL.len());
    }
}
