//! Códigos QR (con `rqrr`) y de barras (EAN-13, EAN-8, UPC-A, Code 128 y Code 39, propios). Solo se devuelve el texto:
//! aquí nada abre un enlace.
use crate::image;
use islet_core::Pixels;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CodeKind {
    Qr,
    Ean13,
    Ean8,
    UpcA,
    Code128,
    Code39,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub kind: CodeKind,
    pub text: String,
}
impl Code {
    /// ¿Es una dirección web de internet, sin nada que la haga leerse distinta de lo que es? Para ofrecer abrirla mostrando antes la dirección completa; nunca sola.
    pub fn is_link(&self) -> bool {
        islet_net::public_host(self.text.trim()).is_some()
    }
}

/// Todos los códigos que se vean en la imagen.
pub fn decode(p: &Pixels) -> Vec<Code> {
    let (w, h) = (p.width as usize, p.height as usize);
    if w < 8 || h < 8 {
        return Vec::new();
    }
    let gray = image::luma(p);
    let mut found = qr(&gray, w, h);
    // Modo oscuro: código claro sobre fondo oscuro.
    if found.is_empty() {
        let inverted: Vec<u8> = gray.iter().map(|v| 255 - v).collect();
        found = qr(&inverted, w, h);
    }
    // Un código visto en chico tiene módulos de 1 o 2 píxeles.
    if found.is_empty() && w.max(h) <= 900 {
        let big = image::enlarge(p, 3);
        found = qr(&image::luma(&big), w * 3, h * 3);
    }
    found.extend(bars(&gray, w, h));
    found
}

fn qr(gray: &[u8], w: usize, h: usize) -> Vec<Code> {
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| gray[y * w + x]);
    let mut found = Vec::new();
    for g in img.detect_grids() {
        let mut bytes = Vec::new();
        if g.decode_to(&mut bytes).is_ok() {
            // Los códigos viejos traen Latin-1.
            let text = String::from_utf8(bytes).unwrap_or_else(|e| e.as_bytes().iter().map(|b| *b as char).collect());
            let code = Code { kind: CodeKind::Qr, text };
            if !found.contains(&code) {
                found.push(code);
            }
        }
    }
    found
}

// --- Códigos de barras ---

/// Mira líneas a lo ancho y a lo alto; cuenta como leído lo que coincide en dos líneas.
fn bars(gray: &[u8], w: usize, h: usize) -> Vec<Code> {
    const LINES: usize = 48;
    let mut votes: HashMap<(CodeKind, String), usize> = HashMap::new();
    let mut line = Vec::new();
    let mut look = |line: &[u8]| {
        let mut runs = runs(line);
        // También de cabeza.
        for _ in 0..2 {
            for start in (0..runs.len()).filter(|i| runs[*i].0) {
                if let Some(c) = read(&runs, start) {
                    *votes.entry(c).or_default() += 1;
                    break;
                }
            }
            runs.reverse();
        }
    };
    for i in 0..LINES.min(h) {
        let y = (i * 2 + 1) * h / (LINES.min(h) * 2);
        look(&gray[y * w..(y + 1) * w]);
    }
    for i in 0..LINES.min(w) {
        let x = (i * 2 + 1) * w / (LINES.min(w) * 2);
        line.clear();
        line.extend((0..h).map(|y| gray[y * w + x]));
        look(&line);
    }
    let mut v: Vec<_> = votes.into_iter().filter(|(_, n)| *n >= 2).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0 .1.cmp(&b.0 .1)));
    v.into_iter().map(|((kind, text), _)| Code { kind, text }).collect()
}

/// Tramos (¿negro?, largo). El umbral es local: un degradado o una sombra no borra las barras.
fn runs(line: &[u8]) -> Vec<(bool, f32)> {
    const BLOCK: usize = 24;
    let range = |s: &[u8]| (*s.iter().min().unwrap_or(&0) as u32, *s.iter().max().unwrap_or(&0) as u32);
    let (lo, hi) = range(line);
    let mut out: Vec<(bool, f32)> = Vec::new();
    for (b, chunk) in line.chunks(BLOCK).enumerate() {
        let (l, h) = range(&line[(b * BLOCK).saturating_sub(BLOCK)..((b + 2) * BLOCK).min(line.len())]);
        let limit = if h - l < 40 { (lo + hi) / 2 } else { (l + h) / 2 };
        for v in chunk {
            let black = (*v as u32) < limit;
            match out.last_mut() {
                Some(r) if r.0 == black => r.1 += 1.0,
                _ => out.push((black, 1.0)),
            }
        }
    }
    out
}

type Runs = [(bool, f32)];
fn read(r: &Runs, at: usize) -> Option<(CodeKind, String)> {
    // Zona blanca antes del código; al borde de la imagen vale.
    let quiet = |module: f32, end: usize| (at == 0 || r[at - 1].1 >= module * 4.0) && r.get(end).is_none_or(|n| n.1 >= module * 4.0);
    ean13(&r[at..]).filter(|x| quiet(x.2, at + 59)).map(|x| (x.0, x.1))
        .or_else(|| ean8(&r[at..]).filter(|x| quiet(x.1, at + 43)).map(|x| (CodeKind::Ean8, x.0)))
        .or_else(|| code128(&r[at..]).filter(|x| quiet(x.1, at + x.2)).map(|x| (CodeKind::Code128, x.0)))
        .or_else(|| code39(&r[at..]).filter(|x| quiet(x.1, at + x.2)).map(|x| (CodeKind::Code39, x.0)))
}
fn total(r: &Runs) -> f32 {
    r.iter().map(|x| x.1).sum()
}
/// Cuánto se aparta un grupo de barras de un patrón, en módulos; `None` si alguna no cuadra.
fn distance(r: &Runs, pattern: &[u8]) -> Option<f32> {
    let k = pattern.iter().map(|p| *p as f32).sum::<f32>() / total(r);
    let mut sum = 0.0;
    for (r, p) in r.iter().zip(pattern) {
        let d = (r.1 * k - *p as f32).abs();
        if d > 0.75 {
            return None;
        }
        sum += d;
    }
    Some(sum)
}
fn best<'a>(r: &Runs, patterns: impl Iterator<Item = &'a [u8]>) -> Option<usize> {
    patterns.enumerate().filter_map(|(i, p)| Some((i, distance(r, p)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}

const DIGITS: [[u8; 4]; 10] = [[3, 2, 1, 1], [2, 2, 2, 1], [2, 1, 2, 2], [1, 4, 1, 1], [1, 1, 3, 2], [1, 2, 3, 1], [1, 1, 1, 4], [1, 3, 1, 2], [1, 2, 1, 3], [3, 1, 1, 2]];
/// Primer dígito de un EAN-13: qué dígitos de la mitad izquierda van al revés.
const FIRST: [u8; 10] = [0b000000, 0b001011, 0b001101, 0b001110, 0b010011, 0b011001, 0b011100, 0b010101, 0b010110, 0b011010];

fn guards(r: &Runs, len: usize, middle: usize, modules: f32) -> Option<f32> {
    let r = r.get(..len)?;
    let m = total(r) / modules;
    let ok = |r: &Runs| r.iter().all(|x| (x.1 / m - 1.0).abs() < 0.75);
    (ok(&r[..3]) && ok(&r[middle..middle + 5]) && ok(&r[len - 3..])).then_some(m)
}
fn check(d: &[u8]) -> bool {
    let (last, rest) = (d[d.len() - 1] as u32, &d[..d.len() - 1]);
    let sum: u32 = rest.iter().rev().enumerate().map(|(i, v)| *v as u32 * if i % 2 == 0 { 3 } else { 1 }).sum();
    (10 - sum % 10) % 10 == last
}
fn text(d: &[u8]) -> String {
    d.iter().map(|v| (b'0' + v) as char).collect()
}
fn ean13(r: &Runs) -> Option<(CodeKind, String, f32)> {
    let m = guards(r, 59, 27, 95.0)?;
    let mirrored = DIGITS.map(|mut d| {
        d.reverse();
        d
    });
    let (mut d, mut parity) = (vec![0], 0);
    for i in 0..6 {
        let n = best(&r[3 + i * 4..7 + i * 4], DIGITS.iter().chain(&mirrored).map(|p| &p[..]))?;
        parity = parity << 1 | (n >= 10) as u8;
        d.push((n % 10) as u8);
    }
    for i in 0..6 {
        d.push(best(&r[32 + i * 4..36 + i * 4], DIGITS.iter().map(|p| &p[..]))? as u8);
    }
    d[0] = FIRST.iter().position(|p| *p == parity)? as u8;
    // Un UPC-A es un EAN-13 que empieza con cero; su número impreso no lleva ese cero.
    check(&d).then(|| if d[0] == 0 { (CodeKind::UpcA, text(&d[1..]), m) } else { (CodeKind::Ean13, text(&d), m) })
}
fn ean8(r: &Runs) -> Option<(String, f32)> {
    let m = guards(r, 43, 19, 67.0)?;
    let d = (0..8).map(|i| {
        let at = if i < 4 { 3 + i * 4 } else { 8 + i * 4 };
        best(&r[at..at + 4], DIGITS.iter().map(|p| &p[..])).map(|n| n as u8)
    }).collect::<Option<Vec<_>>>()?;
    check(&d).then(|| (text(&d), m))
}

const C128: &str = "212222222122222221121223121322131222122213122312132212221213221312231212112232122132122231113222123122123221223211221132221231213212223112312131311222321122321221312212322112322211212123212321232121111323131123131321112313132113132311211313231113231311112133112331132131113123113321133121313121211331231131213113213311213131311123311321331121312113312311332111314111221411431111111224111422121124121421141122141221112214112412122114122411142112142211241211221114413111241112134111111242121142121241114212124112124211411212421112421211212141214121412121111143111341131141114113114311411113411311113141114131311141411131211412211214211232";
const STOP: [u8; 7] = [2, 3, 3, 1, 1, 1, 2];
fn c128() -> impl Iterator<Item = [u8; 6]> {
    C128.as_bytes().as_chunks::<6>().0.iter().map(|c| c.map(|b| b - b'0'))
}
/// (texto, módulo, tramos que ocupa)
fn code128(r: &Runs) -> Option<(String, f32, usize)> {
    let table: Vec<[u8; 6]> = c128().collect();
    let find = |i: usize| best(r.get(i * 6..i * 6 + 6)?, table.iter().map(|p| &p[..]));
    let start = find(0).filter(|s| *s >= 103)?;
    let mut codes = vec![start];
    loop {
        let i = codes.len();
        if r.get(i * 6..i * 6 + 7).is_some_and(|x| distance(x, &STOP).is_some_and(|d| d < 2.0)) {
            break;
        }
        codes.push(find(i).filter(|c| *c < 103)?);
    }
    let sum = codes.pop()?;
    if codes.len() < 2 || codes.iter().enumerate().map(|(i, c)| c * i.max(1)).sum::<usize>() % 103 != sum {
        return None;
    }
    let (mut set, mut shift, mut out) = (b"ABC"[start - 103], false, String::new());
    for &c in &codes[1..] {
        let now = if std::mem::take(&mut shift) { if set == b'A' { b'B' } else { b'A' } } else { set };
        match (now, c) {
            (b'C', 0..=99) => out += &format!("{c:02}"),
            (b'A', 0..=63) | (b'B', 0..=95) => out.push((c as u8 + 32) as char),
            (b'A', 64..=95) => out.push((c as u8 - 64) as char),
            (b'A' | b'B', 98) => shift = true,
            (_, 99) => set = b'C',
            (b'A' | b'C', 100) if now == b'C' || c == 100 => set = b'B',
            (b'B' | b'C', 101) => set = b'A',
            // FNC1 separa campos en GS1; al principio solo lo anuncia.
            (_, 102) if !out.is_empty() => out.push('\u{1d}'),
            _ => {}
        }
    }
    let used = codes.len() * 6 + 13;
    (!out.is_empty()).then(|| (out, total(&r[..6]) / 11.0, used))
}

const C39: &[u8; 44] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%*";
/// Nueve tramos por letra, los anchos en 1, el primero en el bit alto.
const C39_WIDE: [u16; 44] = [
    0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, 0x109, 0x049, 0x148, 0x019, 0x118, 0x058, 0x00D, 0x10C, 0x04C, 0x01C, 0x103, 0x043,
    0x142, 0x013, 0x112, 0x052, 0x007, 0x106, 0x046, 0x016, 0x181, 0x0C1, 0x1C0, 0x091, 0x190, 0x0D0, 0x085, 0x184, 0x0C4, 0x0A8, 0x0A2, 0x08A, 0x02A, 0x094,
];
fn code39(r: &Runs) -> Option<(String, f32, usize)> {
    let find = |i: usize| -> Option<(u8, f32)> {
        let r = r.get(i * 10..i * 10 + 9)?;
        let mut w: Vec<f32> = r.iter().map(|x| x.1).collect();
        w.sort_by(f32::total_cmp);
        // Seis angostos y tres anchos, bien separados.
        if w[6] < w[5] * 1.5 || w[5] > w[0] * 2.0 + 1.0 || w[8] > w[6] * 1.6 + 1.0 {
            return None;
        }
        let limit = (w[5] + w[6]) / 2.0;
        let bits = r.iter().fold(0, |b, x| b << 1 | (x.1 > limit) as u16);
        Some((C39[C39_WIDE.iter().position(|p| *p == bits)?], w[2]))
    };
    let (_, m) = find(0).filter(|x| x.0 == b'*')?;
    let mut out = String::new();
    for i in 1.. {
        match find(i)?.0 {
            b'*' => return (out.len() >= 3).then_some((out, m, i * 10 + 9)),
            c => out.push(c as char),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja módulos (1 = negro) como barras de `k` píxeles, con margen y algo de ruido.
    fn draw(modules: &[bool], k: usize, h: usize) -> Pixels {
        let margin = 12 * k;
        let w = modules.len() * k + 2 * margin;
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let black = x >= margin && modules.get((x - margin) / k).copied().unwrap_or(false);
                let noise = ((x * 7 + y * 13) % 11) as u8;
                data.extend([if black { 20 + noise } else { 240 - noise }; 3]);
                data.push(255);
            }
        }
        Pixels { width: w as u32, height: h as u32, data }
    }
    fn widths(w: impl IntoIterator<Item = u8>) -> Vec<bool> {
        w.into_iter().enumerate().flat_map(|(i, n)| std::iter::repeat_n(i % 2 == 0, n as usize)).collect()
    }
    fn turned(p: &Pixels) -> Pixels {
        let (w, h) = (p.width as usize, p.height as usize);
        let data = (0..w).flat_map(|x| (0..h).rev().flat_map(move |y| p.data[(y * w + x) * 4..][..4].to_vec())).collect();
        Pixels { width: h as u32, height: w as u32, data }
    }
    fn ean(d: &str) -> Vec<bool> {
        let d: Vec<usize> = d.bytes().map(|b| (b - b'0') as usize).collect();
        let (first, left, right) = if d.len() == 13 { (FIRST[d[0]], &d[1..7], &d[7..]) } else { (0, &d[..4], &d[4..]) };
        let mut w = vec![1, 1, 1];
        for (i, n) in left.iter().enumerate() {
            let mut p = DIGITS[*n];
            if first >> (left.len() - 1 - i) & 1 == 1 {
                p.reverse();
            }
            w.extend(p);
        }
        w.extend([1; 5]);
        right.iter().for_each(|n| w.extend(DIGITS[*n]));
        w.extend([1; 3]);
        widths(w)
    }
    fn one(p: &Pixels) -> Option<(CodeKind, String)> {
        let v = decode(p);
        assert!(v.len() <= 1, "{v:?}");
        v.into_iter().next().map(|c| (c.kind, c.text))
    }

    #[test]
    fn tablas() {
        let t: Vec<_> = c128().collect();
        assert_eq!(t.len(), 106);
        assert!(t.iter().all(|p| p.iter().sum::<u8>() == 11 && (p[0] + p[2] + p[4]) % 2 == 0));
        assert_eq!(t.iter().collect::<std::collections::HashSet<_>>().len(), 106);
        assert!(C39_WIDE.iter().all(|p| p.count_ones() == 3));
        assert_eq!(C39_WIDE.iter().collect::<std::collections::HashSet<_>>().len(), 44);
    }
    #[test]
    fn ean_y_upc() {
        for k in [1, 2, 3, 7] {
            // Ejemplos públicos de los estándares.
            assert_eq!(one(&draw(&ean("4006381333931"), k, 40)), Some((CodeKind::Ean13, "4006381333931".into())), "x{k}");
            assert_eq!(one(&draw(&ean("0036000291452"), k, 40)), Some((CodeKind::UpcA, "036000291452".into())));
            assert_eq!(one(&draw(&ean("73513537"), k, 40)), Some((CodeKind::Ean8, "73513537".into())));
        }
        let side = turned(&draw(&ean("4006381333931"), 2, 40));
        assert_eq!(one(&side), Some((CodeKind::Ean13, "4006381333931".into())), "de lado");
        assert_eq!(one(&turned(&turned(&side))), Some((CodeKind::Ean13, "4006381333931".into())), "de cabeza");
        assert_eq!(one(&draw(&ean("4006381333932"), 2, 40)), None, "dígito de control malo");
    }
    #[test]
    fn code_128_y_39() {
        let t: Vec<_> = c128().collect();
        let encode = |codes: &[usize]| {
            let sum = codes.iter().enumerate().map(|(i, c)| c * i.max(1)).sum::<usize>() % 103;
            widths(codes.iter().chain([&sum]).flat_map(|c| t[*c]).chain(STOP))
        };
        // Juego B: "Islet-7", luego C: "2026", luego A: tabulador.
        let mut codes = vec![104];
        codes.extend("Islet-7".bytes().map(|b| b as usize - 32));
        codes.extend([99, 20, 26, 101, 64 + 9]);
        for k in [1, 2, 4] {
            assert_eq!(one(&draw(&encode(&codes), k, 30)), Some((CodeKind::Code128, "Islet-72026\t".into())), "x{k}");
        }
        // Cambio de una sola letra: B -> A -> B.
        assert_eq!(one(&draw(&encode(&[104, 33, 98, 34, 65]), 2, 30)), Some((CodeKind::Code128, "ABa".into())));
        let c39 = |s: &str| {
            let mut w = Vec::new();
            for c in s.bytes() {
                let bits = C39_WIDE[C39.iter().position(|x| *x == c).unwrap()];
                w.extend((0..9).rev().map(|i| if bits >> i & 1 == 1 { 3 } else { 1 }));
                w.push(1);
            }
            widths(w)
        };
        assert_eq!(one(&draw(&c39("*ISLET-39*"), 2, 30)), Some((CodeKind::Code39, "ISLET-39".into())));
    }
    fn qr_image(text: &[u8], k: usize, dark: [u8; 3], light: [u8; 3]) -> Pixels {
        let c = qrcode::QrCode::new(text).unwrap();
        let (n, m) = (c.width(), c.to_colors());
        let side = (n + 8) * k;
        let data = (0..side * side).flat_map(|i| {
            let (x, y) = ((i % side / k).wrapping_sub(4), (i / side / k).wrapping_sub(4));
            let on = x < n && y < n && m[y * n + x] == qrcode::Color::Dark;
            let c = if on { dark } else { light };
            [c[0], c[1], c[2], 255]
        }).collect();
        Pixels { width: side as u32, height: side as u32, data }
    }
    #[test]
    fn qr_normal_chico_y_en_oscuro() {
        let link = "https://example.com/menú?mesa=4";
        for k in [1, 2, 3, 8] {
            assert_eq!(one(&qr_image(link.as_bytes(), k, [0; 3], [255; 3])), Some((CodeKind::Qr, link.into())), "x{k}");
        }
        assert_eq!(one(&qr_image(link.as_bytes(), 4, [240; 3], [20; 3])), Some((CodeKind::Qr, link.into())), "invertido");
        assert_eq!(one(&qr_image(b"caf\xE9", 4, [0; 3], [255; 3])), Some((CodeKind::Qr, "café".into())), "Latin-1");
    }
    #[test]
    fn nada_que_leer_y_enlaces() {
        let noise = Pixels { width: 300, height: 200, data: (0..300 * 200u32).flat_map(|i| [(i.wrapping_mul(2654435761) >> 24) as u8; 3].into_iter().chain([255])).collect() };
        assert!(decode(&noise).is_empty());
        assert!(decode(&Pixels { width: 1, height: 1, data: vec![0; 4] }).is_empty());
        let link = |s: &str| Code { kind: CodeKind::Qr, text: s.into() }.is_link();
        assert!(link("https://a.mx") && link("HTTP://A.MX/x"));
        assert!(!link("https://") && !link("javascript:alert(1)") && !link("file:///c:/x") && !link("https://a.mx y más") && !link("ñandú"));
        assert!(!link("https://a.mx/\u{202E}fdp.exe") && !link("https://a.mx@b.mx/") && !link("http://192.168.1.1/apagar"), "engañosas o de la red de casa");
    }
}
