//! Traducción entre los formatos del portapapeles y `ClipContent`. Lógica pura sobre bytes.
use islet_core::{ClipContent, Pixels};
use std::path::PathBuf;

/// Más grande no se guarda: recortarlo devolvería algo distinto al pegar.
pub const MAX_TEXT: usize = 1 << 20;
/// Cabe una captura 4K (33 MB).
pub const MAX_IMAGE: usize = 40 << 20;
pub const MAX_FILES: usize = 2000;

/// Lo que un gestor de contraseñas marca para que no se guarde.
#[derive(Clone, Copy, Default)]
pub struct PrivacyMarks {
    pub exclude_from_monitors: bool,
    pub viewer_ignore: bool,
    /// Presente en `CanIncludeInClipboardHistory`; `Some(None)` si no se pudo leer.
    pub can_include: Option<Option<u32>>,
}
impl PrivacyMarks {
    /// Ante la duda, privado.
    pub fn is_private(self) -> bool {
        self.exclude_from_monitors || self.viewer_ignore || matches!(self.can_include, Some(None | Some(0)))
    }
}

/// `units` termina en el primer NUL (o al final del bloque).
pub fn parse_text(units: &[u16]) -> Option<ClipContent> {
    let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    if len > MAX_TEXT {
        return None;
    }
    let s = String::from_utf16_lossy(&units[..len]);
    if s.len() > MAX_TEXT || s.trim().is_empty() {
        return None;
    }
    Some(if is_link(s.trim()) { ClipContent::Link(s.trim().to_owned()) } else { ClipContent::Text(s) })
}

pub fn is_link(s: &str) -> bool {
    if s.len() > 2048 || s.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"')) {
        return false;
    }
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    host.starts_with('[') || host.chars().next().is_some_and(char::is_alphanumeric)
}

pub fn text_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Bloque CF_HDROP: cabecera DROPFILES de 20 bytes y rutas UTF-16 terminadas en doble NUL.
pub fn hdrop_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(20u32.to_le_bytes());
    v.extend([0u8; 12]);
    v.extend(1u32.to_le_bytes());
    for p in paths {
        v.extend(crate::util::wide(p).into_iter().flat_map(u16::to_le_bytes));
    }
    v.extend([0, 0]);
    v
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Un canal dentro de un píxel de 16 o 32 bits.
#[derive(Clone, Copy)]
struct Channel {
    mask: u32,
    shift: u32,
    max: u32,
}
impl Channel {
    fn new(mask: u32) -> Self {
        let shift = if mask == 0 { 0 } else { mask.trailing_zeros() };
        Self { mask, shift, max: mask >> shift }
    }
    fn get(self, v: u32) -> u32 {
        match self.max {
            0 => 0,
            255 => (v & self.mask) >> self.shift,
            max => ((((v & self.mask) >> self.shift) as u64 * 255 + max as u64 / 2) / max as u64).min(255) as u32,
        }
    }
}

const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;

/// CF_DIB o CF_DIBV5 a BGRA premultiplicado. Rechaza lo comprimido, dañado o mayor que `MAX_IMAGE`.
pub fn decode_dib(d: &[u8]) -> Option<Pixels> {
    let header = u32_at(d, 0)? as usize;
    if !(40..=124).contains(&header) || d.len() < header {
        return None;
    }
    let (w, h_raw) = (u32_at(d, 4)? as i32, u32_at(d, 8)? as i32);
    let (bits, compression, used) = (u16_at(d, 14)? as usize, u32_at(d, 16)?, u32_at(d, 32)? as usize);
    if w <= 0 || h_raw == 0 || h_raw == i32::MIN {
        return None;
    }
    let (w, h) = (w as usize, h_raw.unsigned_abs() as usize);
    let out_len = w.checked_mul(h)?.checked_mul(4).filter(|&n| n <= MAX_IMAGE)?;
    let stride = w.checked_mul(bits)?.div_ceil(32) * 4;
    let body = stride.checked_mul(h)?;

    let mut offset = header;
    let mut palette = &d[..0];
    let mut masks = [0u32; 4];
    match (bits, compression) {
        (1 | 4 | 8, BI_RGB) => {
            let n = if used == 0 { 1 << bits } else { used.min(1 << bits) };
            palette = d.get(offset..offset + n * 4)?;
            offset += n * 4;
        }
        (24, BI_RGB) => offset += used.min(256) * 4,
        (16, BI_RGB) => masks = [0x7C00, 0x03E0, 0x001F, 0],
        (32, BI_RGB) => masks = [0xFF0000, 0xFF00, 0xFF, 0],
        (16 | 32, BI_BITFIELDS | BI_ALPHABITFIELDS) => {
            let n = if header >= 56 || compression == BI_ALPHABITFIELDS { 4 } else { 3 };
            for (i, m) in masks.iter_mut().enumerate().take(n) {
                *m = u32_at(d, 40 + i * 4)?;
            }
            if header == 40 {
                offset += n * 4;
            } else if d.len() >= offset + 12 + body && d[40..52] == d[offset..offset + 12] {
                // Algunas apps repiten las máscaras tras la cabecera V4/V5.
                offset += 12;
            }
        }
        _ => return None,
    }
    let src = d.get(offset..offset.checked_add(body)?)?;
    let [r, g, b, a] = masks.map(Channel::new);

    let mut out = Vec::with_capacity(out_len);
    let mut any_alpha = false;
    for y in 0..h {
        // Alto positivo: la primera fila guardada es la de abajo.
        let row = if h_raw > 0 { h - 1 - y } else { y };
        let row = &src[row * stride..][..stride];
        match bits {
            32 | 16 => {
                let size = bits / 8;
                for p in row.chunks_exact(size).take(w) {
                    let v = if size == 4 { u32::from_le_bytes([p[0], p[1], p[2], p[3]]) } else { u16::from_le_bytes([p[0], p[1]]) as u32 };
                    let alpha = if a.mask == 0 { 255 } else { a.get(v) };
                    any_alpha |= alpha != 0;
                    out.extend([b.get(v) as u8, g.get(v) as u8, r.get(v) as u8, alpha as u8]);
                }
            }
            24 => row.as_chunks::<3>().0.iter().take(w).for_each(|p| out.extend([p[0], p[1], p[2], 255])),
            _ => {
                for x in 0..w {
                    let shift = 8 - bits - (x * bits) % 8;
                    let i = (row[x * bits / 8] >> shift) as usize & ((1 << bits) - 1);
                    let c = palette.get(i * 4..i * 4 + 3).unwrap_or(&[0, 0, 0]);
                    out.extend([c[0], c[1], c[2], 255]);
                }
            }
        }
    }
    if a.mask != 0 {
        fix_alpha(&mut out, any_alpha, true);
    }
    Some(Pixels { width: w as u32, height: h as u32, data: out })
}

/// Un canal alfa todo en cero es una app (o GDI) que no lo llenó: la imagen es opaca.
pub fn fix_alpha(data: &mut [u8], any_alpha: bool, premultiply: bool) {
    for p in data.as_chunks_mut::<4>().0 {
        if !any_alpha {
            p[3] = 255;
        } else if premultiply && p[3] != 255 {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
}

/// Devuelve (tiene transparencia, bloque): CF_DIBV5 si la tiene y CF_DIB si no. Windows sintetiza los demás formatos.
pub fn encode_dib(p: &Pixels) -> Option<(bool, Vec<u8>)> {
    let row = p.width as usize * 4;
    if row == 0 || p.height == 0 || p.data.len() != row * p.height as usize {
        return None;
    }
    let alpha = p.data.as_chunks::<4>().0.iter().any(|c| c[3] != 255);
    let mut v = Vec::with_capacity(124 + p.data.len());
    let header: u32 = if alpha { 124 } else { 40 };
    v.extend(header.to_le_bytes());
    v.extend(p.width.to_le_bytes());
    v.extend(p.height.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(32u16.to_le_bytes());
    v.extend(if alpha { BI_BITFIELDS } else { BI_RGB }.to_le_bytes());
    v.extend((p.data.len() as u32).to_le_bytes());
    v.resize(40, 0);
    if alpha {
        for m in [0xFF0000u32, 0xFF00, 0xFF, 0xFF000000] {
            v.extend(m.to_le_bytes());
        }
        v.extend(0x7352_4742u32.to_le_bytes()); // LCS_sRGB
        v.resize(108, 0);
        v.extend(4u32.to_le_bytes()); // LCS_GM_IMAGES
        v.resize(124, 0);
    }
    for line in p.data.chunks_exact(row).rev() {
        if alpha {
            for c in line.as_chunks::<4>().0 {
                let a = c[3] as u32;
                let un = |x: u8| (x as u32 * 255 + a / 2).checked_div(a).unwrap_or(0).min(255) as u8;
                v.extend([un(c[0]), un(c[1]), un(c[2]), c[3]]);
            }
        } else {
            v.extend_from_slice(line);
        }
    }
    Some((alpha, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0, 65, 66]).collect()
    }
    fn header(size: u32, w: i32, h: i32, bits: u16, comp: u32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(size.to_le_bytes());
        v.extend(w.to_le_bytes());
        v.extend(h.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(bits.to_le_bytes());
        v.extend(comp.to_le_bytes());
        v.resize(size as usize, 0);
        v
    }

    #[test]
    fn privacidad() {
        let m = PrivacyMarks::default();
        assert!(!m.is_private());
        assert!(PrivacyMarks { exclude_from_monitors: true, ..m }.is_private());
        assert!(PrivacyMarks { viewer_ignore: true, ..m }.is_private());
        assert!(PrivacyMarks { can_include: Some(Some(0)), ..m }.is_private());
        assert!(PrivacyMarks { can_include: Some(None), ..m }.is_private());
        assert!(!PrivacyMarks { can_include: Some(Some(1)), ..m }.is_private());
    }
    #[test]
    fn texto_y_enlaces() {
        assert_eq!(parse_text(&units("hola\r\nmundo ")), Some(ClipContent::Text("hola\r\nmundo ".into())));
        assert_eq!(parse_text(&units(" https://ejemplo.mx/a?b=1 \r\n")), Some(ClipContent::Link("https://ejemplo.mx/a?b=1".into())));
        assert_eq!(parse_text(&units(" \r\n\t")), None);
        assert_eq!(parse_text(&[]), None);
        assert_eq!(parse_text(&vec![65; MAX_TEXT + 1]), None);
        for s in ["http://localhost:3000", "HTTPS://A.B", "http://[::1]/", "https://u:p@host/x", "https://ñandú.cl"] {
            assert!(is_link(s), "{s}");
        }
        for s in ["https://", "http:///x", "ftp://a", "javascript://a", "ver https://a.b", "https://a.b c", "a.com", ""] {
            assert!(!is_link(s), "{s}");
        }
    }
    #[test]
    fn hdrop_lo_entiende_windows() {
        use windows::Win32::{
            Foundation::GlobalFree,
            System::Memory::*,
            UI::Shell::{DragQueryFileW, HDROP},
        };
        let paths = [PathBuf::from(r"C:\uno.txt"), PathBuf::from(r"D:\dos ñ\日本")];
        let bytes = hdrop_bytes(&paths);
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h) as *mut u8, bytes.len());
            let _ = GlobalUnlock(h);
            assert_eq!(crate::clipboard::hdrop_paths(HDROP(h.0)), paths);
            assert_eq!(DragQueryFileW(HDROP(h.0), u32::MAX, None), 2);
            let _ = GlobalFree(Some(h));
        }
    }
    #[test]
    fn imagen_ida_y_vuelta() {
        let opaque = Pixels { width: 2, height: 2, data: vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255] };
        let (alpha, d) = encode_dib(&opaque).unwrap();
        assert!(!alpha);
        assert_eq!(d.len(), 40 + 16);
        assert_eq!(&d[40..43], [7, 8, 9], "la primera fila guardada es la de abajo");
        assert_eq!(decode_dib(&d).unwrap(), opaque);

        let clear = Pixels { width: 1, height: 3, data: vec![0, 0, 0, 0, 64, 32, 16, 128, 9, 8, 7, 255] };
        let (alpha, d) = encode_dib(&clear).unwrap();
        assert!(alpha);
        assert_eq!(decode_dib(&d).unwrap(), clear);
        assert!(encode_dib(&Pixels { width: 2, height: 2, data: vec![0; 3] }).is_none());
    }
    #[test]
    fn dib_de_24_con_relleno_y_de_arriba_abajo() {
        let mut d = header(40, 1, -2, 24, 0);
        d.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        assert_eq!(decode_dib(&d).unwrap().data, [1, 2, 3, 255, 4, 5, 6, 255]);
    }
    #[test]
    fn dib_con_paleta() {
        let mut d = header(40, 3, 1, 1, 0);
        d.extend([0, 0, 0, 0, 255, 254, 253, 0]);
        d.extend([0b1010_0000, 0, 0, 0]);
        assert_eq!(decode_dib(&d).unwrap().data, [255, 254, 253, 255, 0, 0, 0, 255, 255, 254, 253, 255]);
    }
    #[test]
    fn dib_de_16_y_mascaras() {
        let mut d = header(40, 1, 1, 16, 0);
        d.extend([0x00, 0x7C, 0, 0]);
        assert_eq!(decode_dib(&d).unwrap().data, [0, 0, 255, 255]);
        // Cabecera de 40 con máscaras aparte, orden RGBA.
        let mut d = header(40, 1, 1, 32, 3);
        for m in [0xFFu32, 0xFF00, 0xFF0000] {
            d.extend(m.to_le_bytes());
        }
        d.extend([10, 20, 30, 0]);
        assert_eq!(decode_dib(&d).unwrap().data, [30, 20, 10, 255]);
    }
    #[test]
    fn v5_con_mascaras_repetidas_y_alfa_vacio() {
        let mut d = header(124, 1, 1, 32, 3);
        for (i, m) in [0xFF0000u32, 0xFF00, 0xFF, 0xFF000000].iter().enumerate() {
            d[40 + i * 4..44 + i * 4].copy_from_slice(&m.to_le_bytes());
        }
        let masks = d[40..52].to_vec();
        d.extend(masks);
        d.extend([1, 2, 3, 0]);
        assert_eq!(decode_dib(&d).unwrap().data, [1, 2, 3, 255]);
    }
    #[test]
    fn dib_danado_no_truena() {
        let mut good = header(40, 2, 2, 32, 0);
        good.extend([0; 16]);
        assert!(decode_dib(&good).is_some());
        for n in 0..good.len() {
            assert!(decode_dib(&good[..n]).is_none());
        }
        for (w, h) in [(0, 1), (1, 0), (-1, 1), (1, i32::MIN), (i32::MAX, i32::MAX), (100_000, 100_000)] {
            assert!(decode_dib(&header(40, w, h, 32, 0)).is_none());
        }
        assert!(decode_dib(&header(40, 1, 1, 32, 4)).is_none(), "JPEG incrustado");
        assert!(decode_dib(&header(40, 1, 1, 7, 0)).is_none());
        // Cabeceras con basura: basta con que no haya pánico.
        let mut seed = 7u32;
        for _ in 0..20_000 {
            let mut d = header(*[40, 52, 56, 108, 124].get(seed as usize % 5).unwrap(), 3, 3, 32, 3);
            d.resize(d.len() + 60, 9);
            for _ in 0..3 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = (seed >> 8) as usize % d.len();
                d[at] = seed as u8;
            }
            let _ = decode_dib(&d);
        }
    }
}
