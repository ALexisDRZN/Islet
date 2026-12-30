//! Color de acento a partir de la portada.
use islet_core::Pixels;

const BINS: usize = 24;
/// Luminancia relativa mínima: contraste de al menos 7:1 sobre negro.
const MIN_LUMINANCE: f32 = 0.30;

/// Color dominante (no el promedio, que casi siempre es café). None si la imagen es casi gris:
/// ahí conviene el acento del tema.
pub fn accent(image: &Pixels) -> Option<[f32; 3]> {
    let count = (image.width as usize * image.height as usize).min(image.data.len() / 4);
    if count == 0 { return None; }
    // Unas 10 mil muestras bastan; el paso impar evita caer siempre en la misma columna.
    let step = (count / 10_000).max(1) | 1;
    let mut bins = [[0f32; 4]; BINS];
    let mut seen = 0f32;
    for px in image.data[..count * 4].as_chunks::<4>().0.iter().step_by(step) {
        let alpha = px[3] as f32;
        if alpha < 128.0 { continue; }
        seen += 1.0;
        let [r, g, b] = [px[2], px[1], px[0]].map(|c| (c as f32 / alpha).min(1.0));
        let (hue, sat, val) = hsv(r, g, b);
        // Lo muy oscuro o lavado tiene un matiz poco fiable.
        if sat < 0.18 || val < 0.15 { continue; }
        let w = sat * sat * val;
        let bin = &mut bins[(hue * BINS as f32) as usize % BINS];
        for (sum, c) in bin.iter_mut().zip([r, g, b, 1.0]) { *sum += c * w; }
    }
    // Con los vecinos, un tono justo entre dos casillas no pierde.
    let near = |i: usize| -> [f32; 4] {
        let mut t = bins[i];
        for j in [(i + BINS - 1) % BINS, (i + 1) % BINS] { for k in 0..4 { t[k] += bins[j][k] * 0.5; } }
        t
    };
    let best = (0..BINS).map(near).max_by(|a, b| a[3].total_cmp(&b[3]))?;
    if best[3] <= 0.0 || best[3] < seen * 0.004 { return None; }
    Some(readable([best[0] / best[3], best[1] / best[3], best[2] / best[3]]))
}

/// Aclara conservando el matiz hasta que se lea sobre negro.
pub fn readable(color: [f32; 3]) -> [f32; 3] {
    let c = color.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
    let max = c.iter().copied().fold(0.0, f32::max);
    if max <= 0.0 { return [0.8; 3]; }
    // Primero más brillo; después, si aún no alcanza (azules, morados), se mezcla con blanco.
    let c = c.map(|v| v * (max.max(0.9) / max));
    (0..=20).map(|i| { let t = i as f32 / 20.0; c.map(|v| v + (1.0 - v) * t) })
        .find(|c| luminance(*c) >= MIN_LUMINANCE).unwrap_or([1.0; 3])
}

pub fn luminance(c: [f32; 3]) -> f32 {
    let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Todo en 0..1.
fn hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if d <= 0.0 { return (0.0, 0.0, max); }
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, d / max, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image(parts: &[([u8; 4], usize)]) -> Pixels {
        let data: Vec<u8> = parts.iter().flat_map(|(c, n)| c.repeat(*n)).collect();
        Pixels { width: (data.len() / 4) as u32, height: 1, data }
    }
    const RED: [u8; 4] = [20, 20, 200, 255];
    const NAVY: [u8; 4] = [90, 10, 10, 255];
    const GRAY: [u8; 4] = [120, 120, 120, 255];

    #[test]
    fn gana_el_color_y_no_el_gris() {
        let [r, g, b] = accent(&image(&[(GRAY, 900), (RED, 100)])).unwrap();
        assert!(r > g + 0.2 && r > b + 0.2, "{r} {g} {b}");
    }
    #[test]
    fn grises_vacias_y_transparentes_no_dan_acento() {
        assert_eq!(accent(&image(&[(GRAY, 500)])), None);
        assert_eq!(accent(&image(&[([0, 0, 0, 255], 500)])), None);
        assert_eq!(accent(&image(&[([0, 0, 0, 0], 500)])), None);
        assert_eq!(accent(&image(&[])), None);
        // Datos más cortos que el tamaño declarado: no debe entrar en pánico.
        assert_eq!(accent(&Pixels { width: 50, height: 50, data: vec![1, 2, 3] }), None);
    }
    #[test]
    fn siempre_legible_sobre_negro() {
        let [r, g, b] = accent(&image(&[(NAVY, 500)])).unwrap();
        assert!(b > r && b > g, "sigue siendo azul");
        for i in 0..512u32 {
            let c = [i & 7, i >> 3 & 7, i >> 6].map(|v| v as f32 / 7.0);
            let out = readable(c);
            assert!((luminance(out) + 0.05) / 0.05 >= 7.0, "{c:?} -> {out:?}");
            assert!(out.iter().all(|v| (0.0..=1.0).contains(v)));
        }
        assert!(readable([f32::NAN, 0.0, 0.0]).iter().all(|v| v.is_finite()));
    }
    #[test]
    fn deshace_el_alfa_premultiplicado() {
        let full = accent(&image(&[(RED, 100)])).unwrap();
        let half = accent(&image(&[([14, 14, 140, 178], 100)])).unwrap();
        for i in 0..3 { assert!((full[i] - half[i]).abs() < 0.03); }
    }
}
