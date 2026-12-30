//! Temperatura y consumo de una GPU NVIDIA con NVML, la biblioteca que instala su propio controlador.
//!
//! No necesita administrador. La temperatura del CPU no se ofrece: Windows no tiene una fuente documentada
//! sin administrador ni controlador propio, y las zonas térmicas ACPI no son la del CPU.
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{s, w, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuReading {
    pub name: String,
    pub celsius: Option<u32>,
    pub watts: Option<f32>,
}

type Device = *mut c_void;
type InitFn = unsafe extern "C" fn() -> c_int;
type DeviceFn = unsafe extern "C" fn(c_uint, *mut Device) -> c_int;
type NameFn = unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int;
type TempFn = unsafe extern "C" fn(Device, c_int, *mut c_uint) -> c_int;
type PowerFn = unsafe extern "C" fn(Device, *mut c_uint) -> c_int;

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) { unsafe { let _ = FreeLibrary(self.0); } }
}
impl Library {
    /// `F` debe ser el tipo de función exacto de `name`.
    unsafe fn get<F: Copy>(&self, name: PCSTR) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        let address = unsafe { GetProcAddress(self.0, name) }?;
        Some(unsafe { std::mem::transmute_copy(&address) })
    }
}

/// Primera GPU NVIDIA. Se usa desde un solo hilo.
pub struct Nvml { device: Device, name: String, temperature: TempFn, power: Option<PowerFn>, shutdown: InitFn, _library: Library }

impl Nvml {
    /// None si no hay controlador NVIDIA o no responde.
    pub fn open() -> Option<Self> {
        unsafe {
            // Solo System32: nunca una nvml.dll que alguien deje junto al programa.
            let library = Library(LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            let init: InitFn = library.get(s!("nvmlInit_v2"))?;
            let shutdown: InitFn = library.get(s!("nvmlShutdown"))?;
            let by_index: DeviceFn = library.get(s!("nvmlDeviceGetHandleByIndex_v2"))?;
            let name_of: NameFn = library.get(s!("nvmlDeviceGetName"))?;
            let temperature: TempFn = library.get(s!("nvmlDeviceGetTemperature"))?;
            let power: Option<PowerFn> = library.get(s!("nvmlDeviceGetPowerUsage"));
            if init() != 0 { return None; }
            let mut device = std::ptr::null_mut();
            if by_index(0, &mut device) != 0 { shutdown(); return None; }
            let mut text = [0u8; 96];
            let name = if name_of(device, text.as_mut_ptr().cast(), text.len() as c_uint) == 0 { c_text(&text) } else { String::new() };
            Some(Self { device, name, temperature, power, shutdown, _library: library })
        }
    }
    pub fn read(&self) -> GpuReading {
        let (mut celsius, mut milliwatts) = (0, 0);
        unsafe {
            // 0 = NVML_TEMPERATURE_GPU
            let t = (self.temperature)(self.device, 0, &mut celsius) == 0;
            let p = self.power.is_some_and(|f| f(self.device, &mut milliwatts) == 0);
            GpuReading { name: self.name.clone(), celsius: t.then_some(celsius), watts: p.then_some(milliwatts as f32 / 1000.0) }
        }
    }
}
impl Drop for Nvml {
    fn drop(&mut self) { unsafe { (self.shutdown)(); } }
}

fn c_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())]).trim().to_owned()
}

/// None: no hay GPU NVIDIA que leer.
pub type GpuCallback = Arc<dyn Fn(Option<GpuReading>) + Send + Sync>;

/// Lee cada 2 s mientras exista. Conviene tenerla solo con la vista Sistema abierta: consultar NVML puede
/// impedir que la GPU de una portátil se apague.
pub struct GpuSensors { stop: Option<Sender<()>>, thread: Option<JoinHandle<()>> }

impl GpuSensors {
    pub fn start(callback: GpuCallback) -> Self {
        let (stop, wake) = channel::<()>();
        let thread = thread::Builder::new().name("islet-gpu".into()).spawn(move || {
            let Some(nvml) = Nvml::open() else { return callback(None) };
            loop {
                callback(Some(nvml.read()));
                if !matches!(wake.recv_timeout(Duration::from_secs(2)), Err(RecvTimeoutError::Timeout)) { return; }
            }
        });
        Self { stop: Some(stop), thread: thread.ok() }
    }
}
impl Drop for GpuSensors {
    fn drop(&mut self) {
        self.stop = None;
        crate::util::join(&mut self.thread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corta_el_nombre_en_el_cero() {
        assert_eq!(c_text(b"RTX \0basura"), "RTX");
        assert_eq!(c_text(b"sin cero"), "sin cero");
    }
    #[test]
    fn abre_lee_y_cierra_varias_veces() {
        // Sin NVIDIA es None y la prueba pasa igual.
        for _ in 0..2 {
            if let Some(n) = Nvml::open() {
                assert!(n.read().celsius.is_none_or(|c| c < 130));
            }
        }
    }
}
