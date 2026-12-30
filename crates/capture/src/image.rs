//! Operaciones sobre imágenes en memoria.
use crate::Zone;
use islet_core::Pixels;
use std::hash::{BuildHasher, Hasher};
use windows::{core::Result, Win32::{Foundation::E_FAIL, Graphics::Imaging::*, System::Com::{CoCreateInstance, StructuredStorage::CreateStreamOnHGlobal, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET}}};

pub fn crop(p: &Pixels, z: Zone) -> Pixels {
    let z = z.intersect(&Zone::new(0, 0, p.width as i32, p.height as i32)).max_one();
    let row = p.width as usize * 4;
    let data = (z.y..z.bottom()).flat_map(|y| &p.data[y as usize * row + z.x as usize * 4..][..z.w as usize * 4]).copied().collect();
    Pixels { width: z.w as u32, height: z.h as u32, data }
}
/// Amplía `n` veces sin suavizar.
pub fn magnify(p: &Pixels, n: usize) -> Pixels {
    let mut data = Vec::with_capacity(p.data.len() * n * n);
    for row in p.data.chunks_exact(p.width as usize * 4) {
        let wide: Vec<u8> = row.as_chunks::<4>().0.iter().flat_map(|c| std::iter::repeat_n(*c, n).flatten()).collect();
        (0..n).for_each(|_| data.extend_from_slice(&wide));
    }
    Pixels { width: p.width * n as u32, height: p.height * n as u32, data }
}
/// Agranda con interpolación lineal; ayuda al OCR con letra chica.
pub fn enlarge(p: &Pixels, n: u32) -> Pixels {
    let (w, h, nw, nh) = (p.width as usize, p.height as usize, (p.width * n) as usize, (p.height * n) as usize);
    // Posición de cada píxel nuevo: vecino, siguiente y peso del siguiente en 1/256.
    let axis = |len: usize, max: usize| -> Vec<(usize, usize, u32)> {
        (0..len).map(|i| {
            let f = ((i as f32 + 0.5) / n as f32 - 0.5).clamp(0.0, (max - 1) as f32);
            (f as usize, (f as usize + 1).min(max - 1), (f.fract() * 256.0) as u32)
        }).collect()
    };
    let (xs, ys) = (axis(nw, w), axis(nh, h));
    let mut data = Vec::with_capacity(nw * nh * 4);
    for &(y0, y1, fy) in &ys {
        let (a, b) = (&p.data[y0 * w * 4..], &p.data[y1 * w * 4..]);
        for &(x0, x1, fx) in &xs {
            for c in 0..4 {
                let mix = |r: &[u8]| r[x0 * 4 + c] as u32 * (256 - fx) + r[x1 * 4 + c] as u32 * fx;
                data.push(((mix(a) * (256 - fy) + mix(b) * fy) >> 16) as u8);
            }
        }
    }
    Pixels { width: nw as u32, height: nh as u32, data }
}
/// Copia reducida (promedio de cada bloque) que cabe en `max` por `max`.
pub fn thumb(p: &Pixels, max: u32) -> Pixels {
    let n = p.width.max(p.height).div_ceil(max).max(1);
    let (w, h) = (p.width.div_ceil(n), p.height.div_ceil(n));
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut count) = ([0u32; 4], 0);
            for sy in y * n..((y + 1) * n).min(p.height) {
                for sx in x * n..((x + 1) * n).min(p.width) {
                    let i = (sy as usize * p.width as usize + sx as usize) * 4;
                    sum.iter_mut().zip(&p.data[i..i + 4]).for_each(|(s, v)| *s += *v as u32);
                    count += 1;
                }
            }
            data.extend(sum.map(|s| (s / count) as u8));
        }
    }
    Pixels { width: w, height: h, data }
}
pub fn luma(p: &Pixels) -> Vec<u8> {
    p.data.as_chunks::<4>().0.iter().map(|c| ((c[0] as u32 * 29 + c[1] as u32 * 150 + c[2] as u32 * 77) >> 8) as u8).collect()
}

/// Mosaico que no se puede deshacer. Un promedio exacto por cuadro permite adivinar el texto probando letras; aquí cada
/// cuadro sale de unos pocos píxeles tomados al azar de su vecindario, así que no guarda una medida fiel de nada.
pub fn scramble(p: &Pixels) -> Pixels {
    let (w, h) = (p.width as usize, p.height as usize);
    let cell = (w.min(h) / 5).clamp(10, 40);
    let mut seed = std::collections::hash_map::RandomState::new().build_hasher().finish() | 1;
    let mut random = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % n.max(1)
    };
    let mut data = p.data.clone();
    for y in (0..h).step_by(cell) {
        for x in (0..w).step_by(cell) {
            let (x0, y0) = (x.saturating_sub(cell), y.saturating_sub(cell));
            let (x1, y1) = ((x + 2 * cell).min(w), (y + 2 * cell).min(h));
            let mut sum = [0usize; 3];
            const PICKS: usize = 12;
            for _ in 0..PICKS {
                let i = ((y0 + random(y1 - y0)) * w + x0 + random(x1 - x0)) * 4;
                (0..3).for_each(|c| sum[c] += p.data[i + c] as usize);
            }
            let color = [(sum[0] / PICKS) as u8, (sum[1] / PICKS) as u8, (sum[2] / PICKS) as u8, 255];
            for yy in y..(y + cell).min(h) {
                data[(yy * w + x) * 4..(yy * w + (x + cell).min(w)) * 4].as_chunks_mut::<4>().0.fill(color);
            }
        }
    }
    Pixels { data, ..*p }
}

/// PNG en memoria. La imagen debe ser opaca. COM iniciado en el hilo.
pub fn png(p: &Pixels) -> Result<Vec<u8>> {
    // SAFETY: interfaces recién creadas y punteros a variables locales; el búfer tiene el tamaño que informa el flujo.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut opts) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut opts)?;
        let frame: IWICBitmapFrameEncode = frame.ok_or(E_FAIL)?;
        frame.Initialize(opts.as_ref())?;
        frame.SetSize(p.width, p.height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        if format != GUID_WICPixelFormat24bppBGR {
            return Err(E_FAIL.into());
        }
        let bgr: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        frame.WritePixels(p.height, p.width * 3, &bgr)?;
        frame.Commit()?;
        enc.Commit()?;
        let mut s = STATSTG::default();
        stream.Stat(&mut s, STATFLAG_NONAME)?;
        let mut out = vec![0u8; s.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        stream.Read(out.as_mut_ptr().cast(), out.len() as u32, None).ok()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ramp(w: u32, h: u32) -> Pixels {
        Pixels { width: w, height: h, data: (0..w * h).flat_map(|i| [i as u8, (i / 3) as u8, (i * 7) as u8, 255]).collect() }
    }
    #[test]
    fn miniatura() {
        for (w, h) in [(1920, 1080), (3, 2000), (10, 10), (257, 1)] {
            let t = thumb(&ramp(w, h), 256);
            assert!(t.width <= 256 && t.height <= 256 && t.width > 0 && t.height > 0 && t.data.len() == (t.width * t.height * 4) as usize, "{w}x{h}: {t:?}");
        }
        let same = ramp(20, 9);
        assert_eq!(thumb(&same, 256), same);
    }
    #[test]
    fn recorte_y_ampliacion() {
        let p = ramp(5, 4);
        let c = crop(&p, Zone::new(3, 1, 9, 2));
        assert_eq!((c.width, c.height, c.data[0], c.data[8]), (2, 2, 8, 13));
        let m = magnify(&c, 3);
        assert_eq!((m.width, m.height, m.data.len()), (6, 6, 144));
        assert_eq!((m.data[8], m.data[12], m.data[6 * 4 * 3]), (8, 9, 13));
        let e = enlarge(&c, 2);
        assert_eq!((e.width, e.height, e.data[0], e.data[3], e.data[e.data.len() - 4]), (4, 4, 8, 255, 14));
    }
    #[test]
    fn el_mosaico_no_repite_ni_conserva() {
        let p = Pixels { width: 120, height: 60, data: (0..120 * 60).flat_map(|i| if i % 120 / 3 % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }).collect() };
        let (a, b) = (scramble(&p), scramble(&p));
        assert!(a != b, "cada vez sale distinto: no se puede comparar contra intentos");
        // Cuadros planos: dentro de uno no queda ningún detalle.
        assert!(a.data[..12 * 4].as_chunks::<4>().0.iter().all(|c| *c == a.data[..4]));
        let distinct: std::collections::HashSet<[u8; 4]> = a.data.as_chunks::<4>().0.iter().copied().collect();
        assert!(distinct.len() <= 50 && a.data.iter().skip(3).step_by(4).all(|v| *v == 255));
        scramble(&ramp(1, 1));
    }
    #[test]
    fn png_valido() {
        let _com = crate::os::Com::new();
        let d = png(&ramp(33, 17)).unwrap();
        assert!(d.starts_with(b"\x89PNG") && d.ends_with(b"IEND\xAEB`\x82"));
        assert_eq!(d[16..24], [0, 0, 0, 33, 0, 0, 0, 17]);
    }
}
