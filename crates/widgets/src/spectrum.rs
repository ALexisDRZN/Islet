//! De sonido a bandas para el visualizador. Matemática pura.
pub const SIZE: usize = 2048;
pub const BANDS: usize = 40;

pub struct Spectrum {
    /// Ventana de Hann.
    window: Vec<f32>,
    /// Raíces de la unidad para la FFT.
    turn: Vec<(f32, f32)>,
    edges: Vec<usize>,
    buf: Vec<(f32, f32)>,
    /// Bandas suavizadas, 0..1, de graves a agudos.
    pub bands: [f32; BANDS],
}
impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let tau = std::f32::consts::TAU;
        // Reparto logarítmico, como el oído: cada octava ocupa lo mismo.
        let (low, high) = (45.0f32, 15_000f32.min(rate as f32 * 0.45));
        let bin = rate as f32 / SIZE as f32;
        let mut edges: Vec<usize> = Vec::with_capacity(BANDS + 1);
        for i in 0..=BANDS {
            let e = (low * (high / low).powf(i as f32 / BANDS as f32) / bin).round() as usize;
            edges.push(e.max(edges.last().map_or(1, |l| l + 1)).min(SIZE / 2));
        }
        Self {
            window: (0..SIZE).map(|i| 0.5 - 0.5 * (tau * i as f32 / SIZE as f32).cos()).collect(),
            turn: (0..SIZE / 2).map(|i| { let (s, c) = (-tau * i as f32 / SIZE as f32).sin_cos(); (c, s) }).collect(),
            edges,
            buf: vec![(0.0, 0.0); SIZE],
            bands: [0.0; BANDS],
        }
    }
    /// `samples`: las últimas `SIZE` muestras en mono, la más nueva al final.
    pub fn feed(&mut self, samples: impl Iterator<Item = f32>) {
        for ((b, w), s) in self.buf.iter_mut().zip(&self.window).zip(samples) {
            *b = (s * w, 0.0);
        }
        fft(&mut self.buf, &self.turn);
        for i in 0..BANDS {
            let (a, b) = (self.edges[i], self.edges[i + 1].max(self.edges[i] + 1));
            let power = self.buf[a..b].iter().map(|c| c.0 * c.0 + c.1 * c.1).fold(0.0, f32::max);
            // Una senoidal a tope vale 1: Hann la deja a la mitad y el espectro es de dos lados.
            let level = power.sqrt() * 4.0 / SIZE as f32;
            // Los agudos llevan menos energía: se compensan para que la derecha no quede plana.
            let db = 20.0 * level.max(1e-6).log10() + 14.0 * i as f32 / BANDS as f32;
            let v = ((db + 58.0) / 52.0).clamp(0.0, 1.0);
            let s = &mut self.bands[i];
            *s += (v - *s) * if v > *s { 0.65 } else { 0.20 };
        }
    }
}
/// FFT de base 2 en el sitio.
fn fft(a: &mut [(f32, f32)], turn: &[(f32, f32)]) {
    let n = a.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            a.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let step = n / (2 * half);
        for block in a.chunks_exact_mut(2 * half) {
            let (l, r) = block.split_at_mut(half);
            for (k, (x, y)) in l.iter_mut().zip(r).enumerate() {
                let w = turn[k * step];
                let t = (y.0 * w.0 - y.1 * w.1, y.0 * w.1 + y.1 * w.0);
                *y = (x.0 - t.0, x.1 - t.1);
                *x = (x.0 + t.0, x.1 + t.1);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cada_tono_en_su_banda() {
        let peak = |hz: f32| {
            let mut s = Spectrum::new(48_000);
            for _ in 0..12 {
                s.feed((0..SIZE).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin() * 0.5));
            }
            let (i, v) = s.bands.iter().enumerate().fold((0, 0.0), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
            assert!(v > 0.7, "{hz} Hz: {v}");
            i
        };
        let (a, b, c) = (peak(80.0), peak(1000.0), peak(9000.0));
        assert!(a < 6 && (18..26).contains(&b) && c > 33, "{a} {b} {c}");
    }
    #[test]
    fn silencio_y_bordes() {
        for rate in [22_050, 44_100, 192_000] {
            let mut s = Spectrum::new(rate);
            assert!(s.edges.windows(2).all(|w| w[1] >= w[0]) && s.edges[BANDS] <= SIZE / 2, "{rate}");
            s.feed(std::iter::repeat_n(0.0, SIZE));
            assert!(s.bands.iter().all(|b| *b == 0.0));
        }
    }
}
