//! Sonido de la grabación: lo que suena en la PC (loopback) y el micrófono, cada uno en su pista y sobre el mismo reloj
//! que la imagen. No hay hilos propios: la grabación lee lo acumulado en cada cuadro.
use std::collections::VecDeque;
use windows::{core::{Result, HRESULT}, Win32::{Media::Audio::*, System::Com::*}};

pub const RATE: u32 = 48_000;
const HNS: i64 = 10_000_000;
/// Desajuste tolerado entre el reloj del audio y el de la imagen antes de rellenar o recortar: 20 ms.
const SLACK: i64 = RATE as i64 / 50;
/// Lo más que se guarda o se mezcla de una vez, en cuadros: pase lo que pase con los relojes, la memoria no crece.
const MOST: usize = RATE as usize * 3;
const CHUNK: i64 = RATE as i64;

/// Origen de sonido estéreo a 48 kHz.
pub trait Source {
    /// Entrega lo acumulado: (instante QPC de la primera muestra en unidades de 100 ns, muestras intercaladas).
    fn drain(&mut self, take: &mut dyn FnMut(Option<i64>, &[f32]));
    /// Cada segundo: seguir al dispositivo predeterminado si cambió.
    fn follow(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    /// ¿Hay un dispositivo abierto ahora mismo?
    fn is_open(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    System,
    Microphone,
}
pub struct Device {
    kind: Kind,
    list: IMMDeviceEnumerator,
    open: Option<Open>,
    paused: bool,
}
struct Open {
    id: Vec<u16>,
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

// SAFETY del bloque: COM está iniciado en el hilo de la grabación, el único que usa estos objetos.
impl Device {
    pub fn new(kind: Kind) -> Result<Self> {
        let list = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let mut d = Self { kind, list, open: None, paused: false };
        d.open = Some(d.start()?);
        Ok(d)
    }
    fn endpoint(&self) -> Result<IMMDevice> {
        unsafe { self.list.GetDefaultAudioEndpoint(if self.kind == Kind::System { eRender } else { eCapture }, eConsole) }
    }
    fn start(&self) -> Result<Open> {
        unsafe {
            let device = self.endpoint()?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX { wFormatTag: 3 /* coma flotante */, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
            let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if self.kind == Kind::System {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, HNS, 0, &format, None)?;
            let capture = client.GetService()?;
            if !self.paused {
                client.Start()?;
            }
            Ok(Open { id: id_of(&device), client, capture })
        }
    }
}
fn id_of(d: &IMMDevice) -> Vec<u16> {
    unsafe {
        let Ok(p) = d.GetId() else { return Vec::new() };
        let v = p.as_wide().to_vec();
        CoTaskMemFree(Some(p.0.cast()));
        v
    }
}
impl Source for Device {
    fn drain(&mut self, take: &mut dyn FnMut(Option<i64>, &[f32])) {
        let Some(o) = &self.open else { return };
        let r: Result<()> = (|| unsafe {
            while o.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut qpc) = (std::ptr::null_mut(), 0, 0, 0);
                o.capture.GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut qpc))?;
                let at = (flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0).then_some(qpc as i64);
                // El silencio marcado no trae datos fiables, y tampoco hace falta: lo que falta en la pista ya es silencio.
                if n > 0 && !data.is_null() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                    take(at, std::slice::from_raw_parts(data.cast::<f32>(), n as usize * 2));
                }
                o.capture.ReleaseBuffer(n)?;
            }
            Ok(())
        })();
        if r.is_err() {
            // Se desconectó el dispositivo: `follow` abre el nuevo.
            self.open = None;
        }
    }
    fn follow(&mut self) {
        let now = self.endpoint().map(|d| id_of(&d)).unwrap_or_default();
        if self.open.as_ref().is_none_or(|o| o.id != now) {
            self.open = self.start().ok();
        }
    }
    fn pause(&mut self) {
        self.paused = true;
        if let Some(o) = &self.open {
            unsafe {
                let _ = o.client.Stop();
                let _ = o.client.Reset();
            }
        }
    }
    fn resume(&mut self) {
        self.paused = false;
        if self.open.as_ref().is_some_and(|o| unsafe { o.client.Start() }.is_err()) {
            self.open = None;
        }
    }
    fn is_open(&self) -> bool {
        self.open.is_some()
    }
}
pub fn no_device(e: HRESULT) -> bool {
    // ERROR_NOT_FOUND
    e.0 as u32 == 0x8007_0490
}

/// Muestras de un origen colocadas en la línea de tiempo de la grabación. Lógica pura.
#[derive(Default)]
pub struct Track {
    queue: VecDeque<f32>,
    /// Cuadro de audio al que corresponde el principio de `queue`.
    from: u64,
}
impl Track {
    fn end(&self) -> i64 {
        (self.from as usize + self.queue.len() / 2) as i64
    }
    /// `at`: cuadro que le toca a la primera muestra según el reloj; `None`, a continuación. `now`: el momento actual.
    pub fn push(&mut self, at: Option<i64>, now: i64, mut data: &[f32]) {
        let room = MOST.saturating_sub(self.queue.len() / 2) as i64;
        let ahead = at.map_or(0, |a| (a - self.end()).max(0));
        if ahead + data.len() as i64 / 2 > room {
            return;
        }
        if let Some(at) = at {
            let gap = at - self.end();
            if at > now + RATE as i64 {
                return;
            } else if gap > SLACK {
                self.queue.extend(std::iter::repeat_n(0.0, gap as usize * 2));
            } else if gap < -SLACK {
                data = &data[((-gap) as usize * 2).min(data.len())..];
            }
        }
        self.queue.extend(data);
    }
    /// Suma a `out` lo que toca y avanza; lo que falte queda en silencio.
    fn mix(&mut self, out: &mut [f32]) {
        let n = self.queue.len().min(out.len());
        for (o, s) in out.iter_mut().zip(self.queue.drain(..n)) {
            *o += s;
        }
        self.from += out.len() as u64 / 2;
    }
}
/// Mezcla las pistas en PCM de 16 bits.
fn mix<'a>(tracks: impl Iterator<Item = &'a mut Track>, frames: usize) -> Vec<i16> {
    let mut sum = vec![0.0; frames * 2];
    tracks.for_each(|t| t.mix(&mut sum));
    sum.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

struct Channel {
    kind: Kind,
    /// None: se apagó a media grabación. El dispositivo queda cerrado y su pista sigue en silencio.
    source: Option<Box<dyn Source>>,
    track: Track,
}
/// Todo el sonido de una grabación.
pub struct Mixer {
    channels: Vec<Channel>,
    /// Cuadros de audio ya entregados.
    heard: i64,
}
impl Mixer {
    pub fn new(sources: Vec<(Kind, Box<dyn Source>)>) -> Self {
        Self { channels: sources.into_iter().map(|(kind, s)| Channel { kind, source: Some(s), track: Track::default() }).collect(), heard: 0 }
    }
    /// El video no lleva sonido. Apagarlo después no cambia eso: el archivo ya tiene su pista.
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }
    pub fn is_open(&self, kind: Kind) -> bool {
        self.channels.iter().any(|c| c.kind == kind && c.source.as_ref().is_some_and(|s| s.is_open()))
    }
    /// Cierra ese dispositivo para el resto de la grabación. false si ya lo estaba.
    pub fn shut(&mut self, kind: Kind) -> bool {
        self.channels.iter_mut().filter(|c| c.kind == kind).filter_map(|c| c.source.take()).count() > 0
    }
    fn sources(&mut self, f: impl FnMut(&mut Box<dyn Source>)) {
        self.channels.iter_mut().filter_map(|c| c.source.as_mut()).for_each(f);
    }
    pub fn pause(&mut self) {
        self.sources(|s| s.pause());
    }
    pub fn resume(&mut self) {
        self.sources(|s| s.resume());
    }
    pub fn follow(&mut self) {
        self.sources(|s| s.follow());
    }
    /// Tira lo acumulado: no es de la grabación.
    pub fn skip(&mut self) {
        self.sources(|s| s.drain(&mut |_, _| ()));
    }
    /// Recoge lo que llegó. `start`: instante cero de la grabación; `t`: lo que lleva.
    pub fn listen(&mut self, start: i64, t: i64) {
        let now = frames(t);
        for c in &mut self.channels {
            let track = &mut c.track;
            if let Some(s) = &mut c.source {
                s.drain(&mut |at, data| track.push(at.map(|a| frames(a - start)), now, data));
            }
        }
    }
    /// El siguiente trozo mezclado hasta `until` (en cuadros), de un segundo como mucho, y dónde empieza.
    pub fn next(&mut self, until: i64) -> Option<(i64, Vec<i16>)> {
        let n = (until - self.heard).min(CHUNK);
        if n <= 0 || self.is_empty() {
            return None;
        }
        let at = self.heard;
        self.heard += n;
        Some((at, mix(self.channels.iter_mut().map(|c| &mut c.track), n as usize)))
    }
}
/// De tiempo (100 ns) a cuadros de audio.
pub fn frames(t: i64) -> i64 {
    (t as i128 * RATE as i128 / HNS as i128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn la_pista_rellena_y_recorta() {
        let one = |n: usize| vec![0.5f32; n * 2];
        let now = 1_000_000;
        let mut t = Track::default();
        t.push(Some(100), now, &one(100)); // dentro de la holgura: sin hueco
        assert_eq!(t.end(), 100);
        t.push(Some(5000), now, &one(10)); // silencio de por medio
        assert_eq!(t.end(), 5010);
        t.push(Some(3000), now, &one(100)); // ya cubierto
        assert_eq!(t.end(), 5010);
        t.push(Some(3000), now, &one(3000)); // se solapa a medias
        assert_eq!(t.end(), 6000);
        t.push(None, now, &one(5));
        assert_eq!(t.end(), 6005);
        t.push(Some(now * 9), now, &one(5)); // hora absurda
        assert_eq!(t.end(), 6005);
        let m = mix([&mut t].into_iter(), 5005);
        assert_eq!((m[0], m[199], m[200], m[9999], m[10000]), (16383, 16383, 0, 0, 16383));
        // Lo que nunca llegó cuenta como silencio y lo atrasado se tira.
        mix([&mut t].into_iter(), 10_000);
        assert_eq!((t.from, t.end()), (15_005, 15_005));
        t.push(Some(9000), now, &one(100));
        assert_eq!(t.end(), 15_005);
    }
    /// Suena siempre a 0.5. `_open` cuenta los que siguen abiertos.
    struct Tone {
        _open: std::sync::Arc<()>,
    }
    impl Source for Tone {
        fn drain(&mut self, take: &mut dyn FnMut(Option<i64>, &[f32])) {
            take(None, &[0.5; 960]);
        }
    }
    #[test]
    fn apagar_el_microfono_lo_cierra_y_sigue_en_silencio() {
        let (mic, pc) = (std::sync::Arc::new(()), std::sync::Arc::new(()));
        let mut m = Mixer::new(vec![(Kind::Microphone, Box::new(Tone { _open: mic.clone() })), (Kind::System, Box::new(Tone { _open: pc.clone() }))]);
        m.listen(0, HNS / 100);
        assert_eq!(m.next(480).unwrap().1[0], 32767);
        assert!(m.is_open(Kind::Microphone) && m.shut(Kind::Microphone));
        assert_eq!(std::sync::Arc::strong_count(&mic), 1, "el dispositivo se soltó en el acto");
        assert!(!m.is_open(Kind::Microphone) && m.is_open(Kind::System) && !m.shut(Kind::Microphone));
        m.resume();
        m.follow();
        m.listen(0, HNS / 50);
        assert_eq!(m.next(960).unwrap(), (480, vec![16383; 960]), "solo queda la PC");
        // Sin ninguno abierto la pista del archivo sigue, en silencio.
        m.shut(Kind::System);
        m.listen(0, HNS / 25);
        assert_eq!(m.next(1440).unwrap(), (960, vec![0; 960]));
        assert!(!m.is_empty() && m.next(1440).is_none());
    }
    #[test]
    fn la_memoria_tiene_tope() {
        let mut t = Track::default();
        let hours = 8 * 3600 * RATE as i64;
        t.push(Some(hours), hours, &[0.5; 960]);
        assert_eq!(t.queue.len(), 0, "ocho horas de hueco no se rellenan");
        for _ in 0..1000 {
            t.push(None, 0, &[0.5; 960]);
        }
        assert!(t.queue.len() <= MOST * 2);
        let mut m = Mixer::new(vec![(Kind::System, Box::new(Tone { _open: Default::default() }))]);
        let mut total = 0;
        while let Some((at, pcm)) = m.next(10 * RATE as i64 + 7) {
            assert!(at == total && pcm.len() <= CHUNK as usize * 2);
            total += pcm.len() as i64 / 2;
        }
        assert_eq!(total, 10 * RATE as i64 + 7);
    }
    #[test]
    fn suma_sin_desbordar() {
        let (mut a, mut b) = (Track::default(), Track::default());
        a.push(None, 0, &[0.8, -0.8]);
        b.push(None, 0, &[0.8, -0.8]);
        assert_eq!(mix([&mut a, &mut b].into_iter(), 2), [32767, -32767, 0, 0]);
        assert_eq!(frames(HNS), 48_000);
    }
}
