//! ICO escrito a mano: BMP de 32 bits hasta 128 px y PNG para 256 px, que es lo que mejor entienden todos los programas.
use crate::{err::{Ctx, Res}, wic::{Image, Wic}};
use std::{fs, path::Path};
use windows::Win32::Graphics::Imaging::WICRect;

const SIZES: [u32; 8] = [16, 24, 32, 48, 64, 96, 128, 256];

pub(crate) fn write(wic: &Wic, img: &Image, to: &Path, ctx: &Ctx) -> Res<()> {
    let (base, w, h) = wic.fit(&img.src, img.w, img.h, 512)?;
    ctx.progress(0.5)?;
    let mut entries = Vec::new();
    // Nunca se inventan tamaños mayores que el original, salvo el mínimo de 16.
    for side in SIZES.into_iter().filter(|&s| s == 16 || s <= img.w.max(img.h)) {
        ctx.check()?;
        let (small, sw, sh) = wic.fit(&base, w, h, side)?;
        let mut data = vec![0u8; (sw * sh * 4) as usize];
        // SAFETY: `data` mide `sw * sh * 4`.
        unsafe { small.CopyPixels(&WICRect { X: 0, Y: 0, Width: sw as i32, Height: sh as i32 }, sw * 4, &mut data)? };
        let square = center(&data, sw, sh, side);
        entries.push((side, if side == 256 { png(wic, &square, side, to, ctx)? } else { dib(&square, side) }));
    }
    fs::write(to, assemble(&entries))?;
    ctx.progress(1.0)
}
/// El tamaño mayor de un .ico cuando está guardado como PNG: WIC rechaza los iconos con PNG de menos de 256 px.
pub(crate) fn largest_png(d: &[u8]) -> Option<&[u8]> {
    if d.get(..4)? != [0, 0, 1, 0] { return None; }
    let n = u16::from_le_bytes([*d.get(4)?, *d.get(5)?]) as usize;
    let side = |b: u8| if b == 0 { 256 } else { b as u32 };
    let e = d.get(6..6 + 16 * n)?.as_chunks::<16>().0.iter().max_by_key(|e| (side(e[0]) * side(e[1]), e[6]))?;
    let (len, at) = (u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize, u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize);
    d.get(at..at.checked_add(len)?).filter(|b| b.starts_with(b"\x89PNG"))
}
/// Centra en un cuadrado transparente.
fn center(data: &[u8], w: u32, h: u32, side: u32) -> Vec<u8> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    let (ox, oy) = ((side - w) / 2, (side - h) / 2);
    for y in 0..h {
        let (a, b) = ((y * w * 4) as usize, (((y + oy) * side + ox) * 4) as usize);
        out[b..b + (w * 4) as usize].copy_from_slice(&data[a..a + (w * 4) as usize]);
    }
    out
}
fn png(wic: &Wic, data: &[u8], side: u32, to: &Path, ctx: &Ctx) -> Res<Vec<u8>> {
    let tmp = to.with_extension("256.png");
    wic.png_bgra(data, side, side, &tmp, ctx)?;
    Ok(fs::read(tmp)?)
}
fn dib(data: &[u8], side: u32) -> Vec<u8> {
    let mask = side.div_ceil(32) * 4;
    let mut v = Vec::new();
    // BITMAPINFOHEADER: el alto cuenta imagen y máscara.
    for x in [40, side, side * 2] { v.extend(x.to_le_bytes()); }
    v.extend(1u16.to_le_bytes());
    v.extend(32u16.to_le_bytes());
    for x in [0, side * side * 4 + mask * side, 0, 0, 0, 0] { v.extend(x.to_le_bytes()); }
    let rows = || data.chunks_exact(side as usize * 4).rev();
    rows().for_each(|r| v.extend(r));
    for r in rows() {
        let mut bits = vec![0u8; mask as usize];
        for (x, p) in r.as_chunks::<4>().0.iter().enumerate() { if p[3] == 0 { bits[x / 8] |= 0x80 >> (x % 8); } }
        v.extend(bits);
    }
    v
}
fn assemble(entries: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut v = vec![0, 0, 1, 0];
    v.extend((entries.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * entries.len() as u32;
    for (side, data) in entries {
        // 256 se escribe como 0.
        v.extend([*side as u8, *side as u8, 0, 0, 1, 0, 32, 0]);
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(at.to_le_bytes());
        at += data.len() as u32;
    }
    entries.iter().for_each(|(_, d)| v.extend(d));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estructura() {
        let ico = assemble(&[(16, dib(&[9; 1024], 16)), (256, vec![1, 2, 3])]);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(ico[6], 16);
        assert_eq!(ico[22], 0);
        let first = u32::from_le_bytes(ico[14..18].try_into().unwrap());
        assert_eq!(first, 40 + 1024 + 16 * 4);
        assert_eq!(&ico[ico.len() - 3..], &[1, 2, 3]);
    }
    #[test]
    fn extrae_el_png_mayor() {
        let png = |n: u8| [b"\x89PNG".as_slice(), &[n]].concat();
        let ico = assemble(&[(16, png(1)), (256, png(2)), (48, png(3))]);
        assert_eq!(largest_png(&ico), Some(png(2).as_slice()));
        assert_eq!(largest_png(&assemble(&[(16, png(1)), (32, dib(&[9; 4096], 32))])), None);
        for n in 0..ico.len() { let _ = largest_png(&ico[..n]); }
    }
    #[test]
    fn centrado() {
        let v = center(&[7; 8], 2, 1, 4);
        assert_eq!(v.iter().filter(|&&b| b == 7).count(), 8);
        assert_eq!(v[(4 + 1) * 4], 7);
    }
}
