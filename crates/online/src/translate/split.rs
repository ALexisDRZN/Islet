//! Deja un texto listo para una sola petición: en un renglón y sin lo que no debe salir de la PC.

/// El servicio admite 500 bytes por petición. Los acentos ocupan dos y las letras chinas o japonesas, tres.
pub const MAX_BYTES: usize = 450;

/// Lo que viaja y lo que se queda aquí, en el orden de sus marcas.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub send: String,
    kept: Vec<String>,
}
fn mark(n: usize) -> String {
    format!("[#{n}]")
}
/// Correos, enlaces y números largos se cambian por marcas que el traductor deja en su sitio.
pub fn pack(text: &str) -> Packed {
    // Un párrafo: los saltos de una captura no son del autor.
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (mut send, mut kept, mut rest) = (String::with_capacity(text.len()), Vec::new(), text.as_str());
    while let Some((start, end)) = private(rest) {
        kept.push(rest[start..end].to_owned());
        send += &rest[..start];
        send += &mark(kept.len());
        rest = &rest[end..];
    }
    send += rest;
    Packed { send, kept }
}
impl Packed {
    /// ¿Queda algo que traducir, aparte de las marcas?
    pub fn has_words(&self) -> bool {
        self.send.chars().any(char::is_alphabetic)
    }
    /// Pone cada cosa donde estaba su marca. Lo que el traductor se haya comido va al final: nada se pierde.
    pub fn restore(&self, answer: &str) -> String {
        let (mut out, mut used, mut rest) = (String::with_capacity(answer.len()), vec![false; self.kept.len()], answer);
        while let Some(i) = rest.find('[') {
            out += &rest[..i];
            rest = &rest[i..];
            // Hay traductores que separan la marca: "[ # 1 ]".
            let close = rest.find(']');
            let n = close.and_then(|c| rest[1..c].trim().strip_prefix('#')?.trim().parse::<usize>().ok()).filter(|n| (1..=self.kept.len()).contains(n));
            match (n, close) {
                (Some(n), Some(c)) => {
                    out += &self.kept[n - 1];
                    used[n - 1] = true;
                    rest = &rest[c + 1..];
                }
                _ => {
                    out.push('[');
                    rest = &rest[1..];
                }
            }
        }
        out += rest;
        for (k, _) in self.kept.iter().zip(used).filter(|k| !k.1) {
            out.push(' ');
            out += k;
        }
        out
    }
}
/// El comienzo de `text` que cabe en una petición, cortado donde menos duela.
pub fn first_part(text: &str) -> &str {
    let text = text.trim();
    let mut end = text.len();
    // Las marcas y los espacios repetidos hacen que lo enviado mida distinto que lo escrito.
    while pack(&text[..end]).send.len() > MAX_BYTES {
        let over = pack(&text[..end]).send.len() - MAX_BYTES;
        let max = end.saturating_sub(over.div_ceil(2).max(1));
        end = cut(&text[..end], (0..=max).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0));
    }
    text[..end].trim_end()
}
/// Dónde cortar: fin de frase, si no una coma, si no un espacio; y si es una sola palabra enorme, donde toque.
fn cut(s: &str, max: usize) -> usize {
    let head = &s[..max];
    let after = |marks: &[char]| {
        head.char_indices().rev().find(|(i, c)| marks.contains(c) && (*c > '\u{2FFF}' || s[i + c.len_utf8()..].starts_with(char::is_whitespace))).map(|(i, c)| i + c.len_utf8()).filter(|i| *i > max / 2 && *i <= max)
    };
    after(&['.', '!', '?', '…', '。', '！', '？']).or_else(|| after(&[',', ';', ':', '、', '，'])).or_else(|| head.rfind(' ').filter(|i| *i > max / 2)).unwrap_or(max)
}
/// Primer correo, enlace o número de 6 cifras o más.
fn private(s: &str) -> Option<(usize, usize)> {
    let mut start = None;
    let mut words = s.char_indices().chain([(s.len(), ' ')]).filter_map(move |(i, c)| match (c.is_whitespace(), start) {
        (false, None) => {
            start = Some(i);
            None
        }
        (true, Some(a)) => {
            start = None;
            Some((a, i))
        }
        _ => None,
    });
    let word = words.find_map(|(a, b)| {
        let w = &s[a..b];
        let low = w.to_lowercase();
        let link = low.contains("://") || low.contains("www.") || w.contains('@') || w.contains(['/', '\\']) && w.contains(['.', ':']);
        if !link {
            return None;
        }
        let edge = |c: char| "()[]<>«»\"'“”,;.!?".contains(c);
        let a = a + (w.len() - w.trim_start_matches(edge).len());
        Some((a, (b - (w.len() - w.trim_end_matches(edge).len())).max(a)))
    });
    let number = number(s);
    match (word.filter(|(a, b)| a < b), number) {
        (Some(w), Some(n)) => Some(if n.0 < w.0 { n } else { w }),
        (w, n) => w.or(n),
    }
}
/// Teléfonos, tarjetas y cuentas, aunque vengan separados con espacios, puntos o guiones.
fn number(s: &str) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let (mut end, mut digits, mut j) = (i, 0, i);
        while j < b.len() && (b[j].is_ascii_digit() || b" .-()".contains(&b[j])) && j - end < 3 {
            if b[j].is_ascii_digit() {
                (digits, end) = (digits + 1, j + 1);
            }
            j += 1;
        }
        if digits >= 6 {
            let start = if i > 0 && b[i - 1] == b'+' { i - 1 } else { i };
            return Some((start, end));
        }
        i = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn el_comienzo_siempre_cabe() {
        for t in ["", " ", "hola", " hola \r\n\n mundo ", &"ñandú corre. ".repeat(90), &"é".repeat(2000), &"日本語の文章です。".repeat(80), &"a, ".repeat(700), "...!!!", &"a@b.co ".repeat(200), &"x   ".repeat(300)] {
            let p = first_part(t);
            assert!(t.trim().starts_with(p) && pack(p).send.len() <= MAX_BYTES, "{t}");
            assert!(pack(t).send.len() > MAX_BYTES || p == t.trim(), "lo que cabe no se toca: {t}");
        }
        assert!(first_part(&"Una frase completa. ".repeat(60)).ends_with('.'));
        assert!(first_part(&"Una frase completa. ".repeat(60)).len() > 300, "se aprovecha lo que cabe");
    }
    #[test]
    fn lo_privado_se_queda() {
        for (text, send) in [
            ("Ver https://ejemplo.com/a?b=1, gracias", "Ver [#1], gracias"),
            ("Soy (yo@ejemplo.com) y tú", "Soy ([#1]) y tú"),
            ("llama al +52 (55) 1234-5678\nhoy", "llama al [#1] hoy"),
            ("tarjeta 4111 1111 1111 1111", "tarjeta [#1]"),
            (r"abre C:\Users\alguien\nota.txt ya", "abre [#1] ya"),
            ("a yo@a.com y tu@b.com", "a [#1] y [#2]"),
            ("en 2024 hubo 15 casos y 3 más", "en 2024 hubo 15 casos y 3 más"),
            ("y/o los km/h", "y/o los km/h"),
        ] {
            let p = pack(text);
            assert_eq!(p.send, send);
            assert_eq!(p.restore(&p.send), text.replace('\n', " "));
        }
        assert!(!pack("yo@ejemplo.com").has_words() && !pack("12 34").has_words());
    }
    #[test]
    fn las_marcas_vuelven_a_su_sitio() {
        let p = pack("a yo@a.com y tu@b.com");
        assert_eq!(p.restore("[ # 2 ] and [#1]"), "tu@b.com and yo@a.com");
        assert_eq!(p.restore("and [#1] [nota] [#9] ["), "and yo@a.com [nota] [#9] [ tu@b.com");
        assert_eq!(p.restore(""), " yo@a.com tu@b.com");
    }
}
