//! Lo que suena en los altavoces, convertido en bandas. El hilo solo existe mientras alguien mira el visualizador: se apaga
//! solo a los 2 s de silencio y quien lo tiene lo vuelve a encender cuando `heard` diga que algo suena.
//! Lee la mezcla de salida; no abre el micrófono ni guarda nada.
use crate::{picture::Com, spectrum::{Spectrum, BANDS, SIZE}};
use std::{sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, PoisonError}, thread::JoinHandle, time::{Duration, Instant}};
use windows::core::{Result, GUID};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Media::Audio::{eConsole, eRender, Endpoints::IAudioMeterInformation, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

/// Unos 30 cuadros por segundo.
const FRAME: Duration = Duration::from_millis(33);
const QUIET: Duration = Duration::from_secs(2);
/// -54 dB: menos que esto es silencio.
const FLOOR: f32 = 0.002;

pub type Bands = Arc<Mutex<[f32; BANDS]>>;

pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Capture {
    /// `wake` se llama tras cada juego de bandas nuevo.
    pub fn start(bands: Bands, wake: impl Fn() + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new().name("islet-widgets-sonido".into()).spawn(move || {
            let _com = Com::new();
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listen(&bands, &flag, &wake)));
            *bands.lock().unwrap_or_else(PoisonError::into_inner) = [0.0; BANDS];
            wake();
        });
        Self { stop, thread: thread.ok() }
    }
    pub fn done(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe fn speakers() -> Result<IMMDevice> {
    let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    all.GetDefaultAudioEndpoint(eRender, eConsole)
}
/// ¿Suena algo ahora? Consulta el medidor de Windows, sin capturar.
pub struct Meter(IAudioMeterInformation);
impl Meter {
    pub fn new() -> Option<Self> {
        // SAFETY: activación COM normal; el hilo tiene COM iniciado.
        unsafe { speakers().and_then(|d| d.Activate(CLSCTX_ALL, None)) }.ok().map(Self)
    }
    /// `None`: esa salida ya no existe.
    pub fn heard(&self) -> Option<bool> {
        unsafe { self.0.GetPeakValue() }.ok().map(|p| p > FLOOR)
    }
}

/// Muestras de coma flotante o enteras de 16, 24 o 32 bits.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Format { F32, I16, I24, I32 }
impl Format {
    fn bytes(self) -> usize {
        match self {
            Format::I16 => 2,
            Format::I24 => 3,
            _ => 4,
        }
    }
    fn read(self, b: &[u8]) -> f32 {
        match self {
            Format::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Format::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
            Format::I24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            Format::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        }
    }
}
unsafe fn format(f: *const WAVEFORMATEX) -> Option<Format> {
    const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    let w = f.read_unaligned();
    let float = match w.wFormatTag {
        3 => true,
        0xFFFE if w.cbSize >= 22 => { let e = f.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned(); let sub = e.SubFormat; sub == FLOAT }
        _ => false,
    };
    match (float, w.wBitsPerSample) {
        (true, 32) => Some(Format::F32),
        (false, 16) => Some(Format::I16),
        (false, 24) => Some(Format::I24),
        (false, 32) => Some(Format::I32),
        _ => None,
    }
}

/// Las últimas `SIZE` muestras en mono.
struct Ring { data: Vec<f32>, at: usize }
impl Ring {
    fn push(&mut self, v: f32) {
        self.data[self.at] = v;
        self.at = (self.at + 1) % SIZE;
    }
    fn iter(&self) -> impl Iterator<Item = f32> + '_ {
        self.data[self.at..].iter().chain(&self.data[..self.at]).copied()
    }
}

fn listen(out: &Bands, stop: &AtomicBool, wake: &dyn Fn()) -> Result<()> {
    // SAFETY: los búferes que da `GetBuffer` se leen antes de devolverlos y con el tamaño que él mismo informa.
    unsafe {
        let client: IAudioClient = speakers()?.Activate(CLSCTX_ALL, None)?;
        let mix = client.GetMixFormat()?;
        let (kind, wave) = (format(mix), mix.read_unaligned());
        // 200 ms de holgura: basta con recogerlo unas 30 veces por segundo en vez de atender cada paquete de 10 ms.
        let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, mix, None);
        CoTaskMemFree(Some(mix.cast()));
        r?;
        let kind = kind.ok_or(windows::core::Error::from(E_NOTIMPL))?;
        let (channels, frame) = (wave.nChannels.max(1) as usize, wave.nChannels.max(1) as usize * kind.bytes());
        let capture: IAudioCaptureClient = client.GetService()?;
        let mut spectrum = Spectrum::new(wave.nSamplesPerSec);
        let mut ring = Ring { data: vec![0.0; SIZE], at: 0 };
        client.Start()?;
        let (mut loud, mut next) = (Instant::now(), Instant::now());
        while !stop.load(Ordering::Acquire) && loud.elapsed() < QUIET {
            next += FRAME;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            let (mut fresh, mut peak) = (0, 0.0f32);
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut n, &mut flags, None, None)?;
                let quiet = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let bytes: &[u8] = if quiet { &[] } else { std::slice::from_raw_parts(data, n as usize * frame) };
                if quiet {
                    (0..n).for_each(|_| ring.push(0.0));
                }
                for f in bytes.chunks_exact(frame) {
                    let v = f.chunks_exact(kind.bytes()).map(|s| kind.read(s)).sum::<f32>() / channels as f32;
                    peak = peak.max(v.abs());
                    ring.push(v);
                }
                capture.ReleaseBuffer(n)?;
                fresh += n as usize;
            }
            // Sin nadie tocando, Windows no manda paquetes: que las barras bajen igual.
            (0..(wave.nSamplesPerSec as usize / 30).saturating_sub(fresh) * usize::from(fresh == 0)).for_each(|_| ring.push(0.0));
            if peak > FLOOR {
                loud = Instant::now();
            }
            spectrum.feed(ring.iter());
            *out.lock().unwrap_or_else(PoisonError::into_inner) = spectrum.bands;
            wake();
            if next.elapsed() > FRAME * 4 {
                next = Instant::now();
            }
        }
        client.Stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatos() {
        assert_eq!(Format::I16.read(&[0, 0x40]), 0.5);
        assert_eq!(Format::I24.read(&[0, 0, 0xC0]), -0.5);
        assert_eq!(Format::I32.read(&[0, 0, 0, 0x40]), 0.5);
        assert_eq!(Format::F32.read(&0.25f32.to_le_bytes()), 0.25);
    }
    /// Abre de verdad la salida, sin guardar nada: arranca, entrega bandas y se detiene cuando se le pide.
    #[test]
    fn escucha_y_se_detiene() {
        let _com = Com::new();
        if Meter::new().is_none() {
            return; // Sin altavoces no hay qué probar.
        }
        let bands: Bands = Arc::new(Mutex::new([0.5; BANDS]));
        let (tx, rx) = std::sync::mpsc::channel();
        let c = Capture::start(bands.clone(), move || { let _ = tx.send(()); });
        for _ in 0..5 {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        assert!(!c.done());
        let t = Instant::now();
        drop(c);
        assert!(t.elapsed() < Duration::from_millis(500));
        assert_eq!(*bands.lock().unwrap(), [0.0; BANDS]);
    }
    #[test]
    fn anillo_en_orden() {
        let mut r = Ring { data: vec![0.0; SIZE], at: 0 };
        (0..SIZE + 5).for_each(|i| r.push(i as f32));
        let v: Vec<f32> = r.iter().collect();
        assert_eq!((v[0], v[SIZE - 1]), (5.0, SIZE as f32 + 4.0));
    }
}
