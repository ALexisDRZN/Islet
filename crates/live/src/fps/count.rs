//! Cuenta de cuadros por proceso a partir de las marcas de tiempo de cada presentación. Sin llamadas a Windows.
use std::collections::{HashMap, VecDeque};

/// Quién informó la presentación. Las de DXGI y D3D9 son un cuadro exacto; las del núcleo gráfico cubren
/// Vulkan y OpenGL, pero también repiten las de DirectX, así que solo se usan si no hay de las otras.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source { Runtime, Kernel }

/// `chain` distingue superficies del mismo proceso (cadena de intercambio, o ventana y contexto).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stream { pub pid: u32, pub source: Source, pub chain: u64 }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub pid: u32,
    pub fps: f32,
    pub frame_ms: f32,
    /// FPS medio del 1 % de cuadros más lentos de los últimos 10 s. None con menos de 100 cuadros.
    pub low_1: Option<f32>,
}

const HISTORY_SECS: i64 = 10;
/// ETW entrega cada segundo, así que lo recién llegado puede tener casi dos de retraso.
const STALE_SECS: i64 = 3;
/// Topes para que un proceso que presente sin parar no gaste memoria.
const MAX_FRAMES: usize = 16_384;
const MAX_STREAMS: usize = 256;

pub struct Counter { ticks_per_sec: i64, streams: HashMap<Stream, VecDeque<i64>> }

impl Counter {
    pub fn new(ticks_per_sec: i64) -> Self { Self { ticks_per_sec: ticks_per_sec.max(1), streams: HashMap::new() } }

    pub fn push(&mut self, stream: Stream, at: i64) {
        if !self.streams.contains_key(&stream) && self.streams.len() >= MAX_STREAMS { return; }
        let frames = self.streams.entry(stream).or_default();
        // Casi siempre va al final; entre procesadores puede llegar alguna desordenada.
        let i = frames.iter().rposition(|t| *t <= at).map_or(0, |i| i + 1);
        frames.insert(i, at);
        let oldest = frames.back().map_or(at, |t| t - HISTORY_SECS * self.ticks_per_sec);
        while frames.len() > MAX_FRAMES || frames.front().is_some_and(|t| *t < oldest) { frames.pop_front(); }
    }

    /// Un dato por proceso que siga presentando, del más rápido al más lento.
    pub fn rates(&mut self, now: i64) -> Vec<Rate> {
        let limit = now - STALE_SECS * self.ticks_per_sec;
        self.streams.retain(|_, frames| frames.back().is_some_and(|t| *t >= limit));
        let mut best: HashMap<u32, (Source, usize, Rate)> = HashMap::new();
        for (stream, frames) in &self.streams {
            let Some((count, rate)) = rate(stream.pid, frames, self.ticks_per_sec) else { continue };
            let better = best.get(&stream.pid).is_none_or(|(source, n, _)| match (stream.source, source) {
                (Source::Runtime, Source::Kernel) => true,
                (Source::Kernel, Source::Runtime) => false,
                _ => count > *n,
            });
            if better { best.insert(stream.pid, (stream.source, count, rate)); }
        }
        let mut rates: Vec<Rate> = best.into_values().map(|(_, _, r)| r).collect();
        rates.sort_by(|a, b| b.fps.total_cmp(&a.fps).then(a.pid.cmp(&b.pid)));
        rates
    }
}

fn rate(pid: u32, frames: &VecDeque<i64>, ticks_per_sec: i64) -> Option<(usize, Rate)> {
    let last = *frames.back()?;
    let from = frames.partition_point(|t| *t < last - ticks_per_sec);
    let intervals = frames.len() - from - 1;
    // Se mide de cuadro a cuadro, no contando por segundo: así el retraso de ETW no falsea el dato.
    let span = last - frames[from];
    if intervals == 0 || span <= 0 { return None; }
    let ms = |ticks: f64| ticks * 1000.0 / ticks_per_sec as f64;
    let frame_ms = ms(span as f64 / intervals as f64);
    let mut times: Vec<i64> = frames.iter().zip(frames.iter().skip(1)).map(|(a, b)| b - a).collect();
    let low_1 = (times.len() >= 100).then(|| {
        times.sort_unstable_by(|a, b| b.cmp(a));
        let n = times.len().div_ceil(100);
        let worst = ms(times[..n].iter().sum::<i64>() as f64 / n as f64);
        (1000.0 / worst) as f32
    });
    Some((intervals, Rate { pid, fps: (1000.0 / frame_ms) as f32, frame_ms: frame_ms as f32, low_1 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    const HZ: i64 = 10_000_000;
    fn stream(pid: u32, source: Source, chain: u64) -> Stream { Stream { pid, source, chain } }
    fn feed(c: &mut Counter, s: Stream, fps: i64, from: i64, secs: i64) {
        for i in 0..=fps * secs { c.push(s, from + i * HZ / fps); }
    }

    #[test]
    fn cuadros_parejos() {
        let mut c = Counter::new(HZ);
        feed(&mut c, stream(7, Source::Runtime, 1), 144, 0, 5);
        let r = c.rates(5 * HZ)[0];
        assert!((r.fps - 144.0).abs() < 0.5 && (r.frame_ms - 6.944).abs() < 0.05, "{r:?}");
        assert!((r.low_1.unwrap() - 144.0).abs() < 0.5);
    }
    #[test]
    fn el_retraso_de_entrega_no_baja_los_fps() {
        let mut c = Counter::new(HZ);
        feed(&mut c, stream(7, Source::Runtime, 1), 60, 0, 2);
        assert!((c.rates(2 * HZ + 19 * HZ / 10)[0].fps - 60.0).abs() < 0.5);
        assert!(c.rates(6 * HZ).is_empty(), "un juego parado deja de informarse");
        assert!(c.streams.is_empty());
    }
    #[test]
    fn el_uno_por_ciento_ve_los_tirones() {
        let mut c = Counter::new(HZ);
        let s = stream(1, Source::Runtime, 1);
        let mut t = 0;
        // 500 cuadros de 10 ms, con 5 de 50 ms.
        for i in 0..500 { t += if i % 100 == 50 { HZ / 20 } else { HZ / 100 }; c.push(s, t); }
        let r = c.rates(t)[0];
        assert!((r.low_1.unwrap() - 20.0).abs() < 0.5, "{r:?}");
        assert!(r.fps > 90.0);
    }
    #[test]
    fn sin_cuadros_suficientes_no_inventa() {
        let mut c = Counter::new(HZ);
        c.push(stream(1, Source::Runtime, 1), 5);
        assert!(c.rates(5).is_empty());
        c.push(stream(1, Source::Runtime, 1), 5);
        assert!(c.rates(5).is_empty(), "dos marcas iguales no dividen entre cero");
        feed(&mut c, stream(2, Source::Runtime, 1), 30, 0, 1);
        assert_eq!(c.rates(HZ)[0].low_1, None);
    }
    #[test]
    fn prefiere_directx_y_la_superficie_principal() {
        let mut c = Counter::new(HZ);
        feed(&mut c, stream(1, Source::Runtime, 1), 60, 0, 2);
        feed(&mut c, stream(1, Source::Runtime, 2), 10, 0, 2);
        feed(&mut c, stream(1, Source::Kernel, 3), 120, 0, 2);
        feed(&mut c, stream(2, Source::Kernel, 3), 90, 0, 2);
        let r = c.rates(2 * HZ);
        assert_eq!(r.len(), 2);
        assert!(r[0].pid == 2 && (r[0].fps - 90.0).abs() < 0.5, "Vulkan sale del núcleo");
        assert!(r[1].pid == 1 && (r[1].fps - 60.0).abs() < 0.5);
    }
    #[test]
    fn acepta_desorden_y_acota_memoria() {
        let mut c = Counter::new(HZ);
        let s = stream(1, Source::Runtime, 1);
        for t in [0, 2, 1, 4, 3, 5] { c.push(s, t * HZ / 10); }
        assert!((c.rates(HZ)[0].fps - 10.0).abs() < 0.01);
        for i in 0..100_000 { c.push(s, HZ + i); }
        assert!(c.streams[&s].len() <= MAX_FRAMES);
        for p in 0..5000 { c.push(stream(p, Source::Runtime, 9), 0); }
        assert!(c.streams.len() <= MAX_STREAMS);
    }
}
