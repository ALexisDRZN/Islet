//! Formato LRC: `[mm:ss.xx]texto`.
use super::Line;
use crate::problem::clean;
use std::time::Duration;

pub const MAX_LINES: usize = 2000;
pub const MAX_TEXT: usize = 300;

/// Marcas repetidas en un renglón (estribillos), décimas, centésimas o milésimas, y `[offset:±ms]`.
pub fn parse(text: &str) -> Vec<Line> {
    let mut offset = 0i64;
    let mut out: Vec<(i64, String)> = Vec::new();
    for raw in text.lines() {
        let (mut rest, mut stamps) = (raw.trim_start(), Vec::new());
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(ms) = stamp(tag) {
                stamps.push(ms);
            } else {
                if let Some(ms) = tag.trim().to_ascii_lowercase().strip_prefix("offset:").and_then(|v| v.trim().parse::<i32>().ok()) {
                    offset = ms.into();
                }
                // Otra etiqueta ("[ar:…]", "[Coro]"): si va después de una marca, es parte del texto.
                break;
            }
            rest = after.trim_start();
        }
        let text = clean(&without_word_stamps(rest), MAX_TEXT);
        out.extend(stamps.into_iter().map(|ms| (ms, text.clone())));
        if out.len() >= MAX_LINES {
            break;
        }
    }
    out.truncate(MAX_LINES);
    out.sort_by_key(|(ms, _)| *ms);
    // Un desfase positivo adelanta la letra.
    out.into_iter().map(|(ms, text)| Line { at: Duration::from_millis((ms - offset).max(0) as u64), text }).collect()
}
/// "01:23.4", "01:23.45", "01:23.456", "01:23:45" o "01:23", en milésimas.
fn stamp(s: &str) -> Option<i64> {
    let digits = |s: &str| (!s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<i64>().ok()).flatten();
    let (min, rest) = s.trim().split_once(':')?;
    let (sec, frac) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    let sec = digits(sec).filter(|s| *s < 60)?;
    Some(digits(min)? * 60_000 + sec * 1000 + digits(frac)? * [100, 10, 1][frac.len() - 1])
}
/// Algunas letras marcan cada palabra: `<00:12.30> palabra`.
fn without_word_stamps(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        match rest[i + 1..].split_once('>') {
            Some((t, after)) if stamp(t).is_some() => rest = after,
            _ => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lines(s: &str) -> Vec<(u64, String)> {
        parse(s).into_iter().map(|l| (l.at.as_millis() as u64, l.text)).collect()
    }
    #[test]
    fn formatos_de_tiempo() {
        for (t, ms) in [("01:02.5", 62_500), ("01:02.50", 62_500), ("01:02.503", 62_503), ("1:2", 62_000), ("01:02:07", 62_070), ("100:00.00", 6_000_000)] {
            assert_eq!(stamp(t), Some(ms), "{t}");
        }
        for t in ["", ":", "1", "01:60", "a:b", "01:02.", "01:02.1234", "-1:00", "ar:Nadie", "٣:٠٠", "1:2.é"] {
            assert_eq!(stamp(t), None, "{t}");
        }
    }
    #[test]
    fn renglones() {
        let text = "[ar:Nadie]\n[00:10.00][00:30.00] verso inventado\n[00:05.5]<00:05.50>otro <00:06.00>verso\r\nsin marca\n[00:20.00]\n[00:25.00][Coro] a < b\n[xx";
        let want = [(5_500, "otro verso"), (10_000, "verso inventado"), (20_000, ""), (25_000, "[Coro] a < b"), (30_000, "verso inventado")];
        assert_eq!(lines(text), want.map(|(a, b)| (a, b.to_owned())));
    }
    #[test]
    fn desfase() {
        assert_eq!(lines("[offset:+500]\n[00:01.00]a\n[00:00.10]b"), [(0, "b".into()), (500, "a".into())]);
        assert_eq!(lines("[offset: -500]\n[00:01.00]a"), [(1500, "a".into())]);
        assert_eq!(lines("[offset:99999999999]\n[00:01.00]a"), [(1000, "a".into())]);
    }
    #[test]
    fn con_topes() {
        let l = parse(&"[00:01.00][00:02.00]x\n".repeat(5000));
        assert_eq!(l.len(), MAX_LINES);
        assert_eq!(parse(&format!("[00:01.00]{}", "ñ".repeat(5000)))[0].text.chars().count(), MAX_TEXT);
    }
}
