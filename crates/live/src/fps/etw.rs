//! Sesión ETW en tiempo real con los eventos de presentación. Requiere administrador; no toca los juegos.
use super::count::{Counter, Source, Stream};
use crate::util::{exe_path, wide};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const D3D9: GUID = GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9);
const DXGKRNL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
/// Proveedor, palabra clave y eventos. Salen de los manifiestos de Windows (`wevtutil gp <proveedor> /ge`).
const PROVIDERS: [(GUID, u64, &[u16]); 3] = [
    (DXGI, 0x2, &[42, 55]),        // Present y PresentMultiplaneOverlay, inicio
    (D3D9, 0x2, &[1]),             // Present, inicio
    (DXGKRNL, 0x800_0000, &[184]), // Present del núcleo: Vulkan y OpenGL
];
const DXGI_PRESENT_TEST: u32 = 1;

pub type Shared = Arc<Mutex<Counter>>;

/// Decide si un evento es un cuadro y de qué superficie.
fn classify(provider: &GUID, id: u16, data: &[u8], wide_pointers: bool) -> Option<(Source, u64)> {
    let u32_at = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let pointer = |i: usize| {
        let low = u32_at(i)? as u64;
        Some(if wide_pointers { low | (u32_at(i + 4)? as u64) << 32 } else { low })
    };
    let after = if wide_pointers { 8 } else { 4 };
    match (*provider, id) {
        // Un Present de prueba solo pregunta si la ventana se ve; no dibuja nada.
        (DXGI, 42 | 55) => (u32_at(after)? & DXGI_PRESENT_TEST == 0).then_some((Source::Runtime, pointer(0)?)),
        (D3D9, 1) => Some((Source::Runtime, pointer(0)?)),
        // hContext y hWindow. Un HWND solo usa 32 bits, así que caben los dos.
        (DXGKRNL, 184) => Some((Source::Kernel, (u32_at(0)? as u64) << 32 | pointer(4)? & 0xffff_ffff)),
        _ => None,
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let Some(record) = (unsafe { record.as_ref() }) else { return };
    let Some(shared) = (unsafe { record.UserContext.cast::<Mutex<Counter>>().as_ref() }) else { return };
    let data = if record.UserData.is_null() { &[][..] } else {
        unsafe { std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength as usize) }
    };
    let h = &record.EventHeader;
    let wide_pointers = h.Flags as u32 & EVENT_HEADER_FLAG_32_BIT_HEADER == 0;
    if let Some((source, chain)) = classify(&h.ProviderId, h.EventDescriptor.Id, data, wide_pointers) {
        shared.lock().unwrap_or_else(|e| e.into_inner()).push(Stream { pid: h.ProcessId, source, chain }, h.TimeStamp);
    }
}

pub fn ticks_per_sec() -> i64 { let mut v = 0; unsafe { let _ = QueryPerformanceFrequency(&mut v); } v }
pub fn now() -> i64 { let mut v = 0; unsafe { let _ = QueryPerformanceCounter(&mut v); } v }

/// Caracteres reservados para cada nombre; es el máximo de ETW.
const NAME: usize = 1024;

/// Memoria de EVENT_TRACE_PROPERTIES con hueco detrás para el nombre de la sesión y el de su archivo.
struct Properties(Vec<u64>);
impl Properties {
    fn new() -> Self {
        let size = size_of::<EVENT_TRACE_PROPERTIES>() + 2 * NAME * 2;
        let mut p = Self(vec![0; size.div_ceil(8)]);
        let bytes = (p.0.len() * 8) as u32;
        let e = p.get();
        e.Wnode.BufferSize = bytes;
        e.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        e.Wnode.ClientContext = 1; // reloj QPC: no salta si cambia la hora
        e.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        e.BufferSize = 64;
        e.MinimumBuffers = 8;
        e.MaximumBuffers = 64;
        e.FlushTimer = 1;
        e.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        p
    }
    /// Para listar sesiones ajenas, que sí pueden tener archivo.
    fn query() -> Self {
        let mut p = Self::new();
        p.get().LogFileNameOffset = (size_of::<EVENT_TRACE_PROPERTIES>() + NAME * 2) as u32;
        p
    }
    fn name(&self) -> String {
        let at = size_of::<EVENT_TRACE_PROPERTIES>() / 2;
        let text: Vec<u16> = self.0.iter().flat_map(|w| [*w as u16, (w >> 16) as u16, (w >> 32) as u16, (w >> 48) as u16]).skip(at).take(NAME).take_while(|c| *c != 0).collect();
        String::from_utf16_lossy(&text)
    }
    fn get(&mut self) -> &mut EVENT_TRACE_PROPERTIES { unsafe { &mut *self.0.as_mut_ptr().cast() } }
}

const PREFIX: &str = "Islet-FPS-";
/// El nombre lleva el proceso dueño, para reconocer las que quedaron sin él.
pub fn session_name(pid: u32) -> String { format!("{PREFIX}{pid}") }
fn owner(session: &str) -> Option<u32> { session.strip_prefix(PREFIX)?.parse().ok() }

/// Detiene las sesiones de ayudantes que murieron sin limpiar (sobreviven al proceso y al cierre de sesión).
pub fn stop_orphans() {
    let me = std::process::id();
    let own = exe_path(me);
    for name in sessions() {
        let Some(pid) = owner(&name) else { continue };
        let in_use = pid != me && own.is_some() && exe_path(pid) == own;
        if !in_use { stop_named(&name); }
    }
}
/// Nombres de las sesiones ETW que este proceso puede ver.
fn sessions() -> Vec<String> {
    let mut all: Vec<Properties> = (0..64).map(|_| Properties::query()).collect();
    let mut pointers: Vec<*mut EVENT_TRACE_PROPERTIES> = all.iter_mut().map(|p| p.get() as *mut _).collect();
    let mut count = 0;
    let result = unsafe { QueryAllTracesW(&mut pointers, &mut count) };
    if result != ERROR_SUCCESS && result != ERROR_MORE_DATA { return Vec::new(); }
    all.iter().take(count as usize).map(Properties::name).collect()
}

/// Detiene una sesión por su nombre. No por su número: Windows lo reutiliza y podría ser ya de otro programa.
pub fn stop_named(name: &str) {
    let name = wide(name);
    unsafe { let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), PCWSTR(name.as_ptr()), Properties::new().get(), EVENT_TRACE_CONTROL_STOP); }
}

pub struct Session { name: String, consumer: PROCESSTRACE_HANDLE, thread: Option<JoinHandle<()>>, _shared: Shared }

impl Session {
    /// El error es un código de Windows (5 = falta ser administrador).
    pub fn start(name: &str, shared: Shared) -> Result<Self, u32> {
        let check = |e: WIN32_ERROR| if e == ERROR_SUCCESS { Ok(()) } else { Err(e.0) };
        let mut wide_name = wide(name);
        let mut control = CONTROLTRACE_HANDLE::default();
        let mut begin = || unsafe { StartTraceW(&mut control, PCWSTR(wide_name.as_ptr()), Properties::new().get()) };
        let mut result = begin();
        if result == ERROR_ALREADY_EXISTS {
            stop_named(name);
            result = begin();
        }
        check(result)?;
        // Desde aquí, cualquier salida la detiene en Drop.
        let mut session = Self { name: name.to_owned(), consumer: PROCESSTRACE_HANDLE { Value: u64::MAX }, thread: None, _shared: shared };
        for (provider, keyword, ids) in PROVIDERS {
            // EVENT_FILTER_EVENT_ID: FilterIn = 1, cuántos y cuáles. Evita recibir el resto de eventos del núcleo.
            let filter: Vec<u16> = [1, ids.len() as u16].into_iter().chain(ids.iter().copied()).collect();
            let mut descriptor = EVENT_FILTER_DESCRIPTOR { Ptr: filter.as_ptr() as u64, Size: (filter.len() * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
            let parameters = ENABLE_TRACE_PARAMETERS {
                Version: ENABLE_TRACE_PARAMETERS_VERSION_2, EnableProperty: 0, ControlFlags: 0, SourceId: GUID::zeroed(),
                EnableFilterDesc: &mut descriptor, FilterDescCount: 1,
            };
            let result = unsafe {
                EnableTraceEx2(control, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, keyword, 0, 0, Some(&parameters))
            };
            // Con que falten D3D9 o el núcleo todavía sirve para casi todo.
            if provider == DXGI { check(result)?; }
        }
        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(wide_name.as_mut_ptr()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        // `_shared` mantiene vivo el contador hasta después de unir el hilo.
        log.Context = Arc::as_ptr(&session._shared).cast_mut().cast();
        let consumer = unsafe { OpenTraceW(&mut log) };
        if consumer.Value == u64::MAX { return Err(windows::core::Error::from_thread().code().0 as u32 & 0xffff); }
        session.consumer = consumer;
        session.thread = thread::Builder::new().name("islet-etw".into()).spawn(move || unsafe {
            // Bloquea hasta que la sesión se detiene.
            let _ = ProcessTrace(&[consumer], None, None);
        }).ok();
        if session.thread.is_none() { return Err(8); } // ERROR_NOT_ENOUGH_MEMORY
        Ok(session)
    }
    /// False si algo de fuera detuvo la sesión.
    pub fn alive(&self) -> bool { self.thread.as_ref().is_some_and(|t| !t.is_finished()) }
}
impl Drop for Session {
    fn drop(&mut self) {
        stop_named(&self.name);
        if self.consumer.Value != u64::MAX { unsafe { let _ = CloseTrace(self.consumer); } }
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxgi(chain: u64, flags: u32) -> Vec<u8> {
        [&chain.to_le_bytes()[..], &flags.to_le_bytes(), &[0; 12]].concat()
    }
    #[test]
    fn reconoce_los_cuadros() {
        assert_eq!(classify(&DXGI, 42, &dxgi(0x1_0000_0002, 0), true), Some((Source::Runtime, 0x1_0000_0002)));
        assert_eq!(classify(&DXGI, 55, &dxgi(9, 0x200), true), Some((Source::Runtime, 9)));
        assert_eq!(classify(&DXGI, 42, &dxgi(9, DXGI_PRESENT_TEST), true), None, "presentación de prueba");
        assert_eq!(classify(&DXGI, 43, &dxgi(9, 0), true), None, "fin de presentación");
        assert_eq!(classify(&D3D9, 1, &dxgi(9, 0), true), Some((Source::Runtime, 9)));
        assert_eq!(classify(&GUID::zeroed(), 42, &dxgi(9, 0), true), None);
        // Juego de 32 bits: puntero de 4 bytes y luego Flags.
        assert_eq!(classify(&DXGI, 42, &[7, 0, 0, 0, 0, 0, 0, 0], false), Some((Source::Runtime, 7)));
        assert_eq!(classify(&DXGI, 42, &[7, 0, 0, 0, 1, 0, 0, 0], false), None);
        let kernel = [&5u32.to_le_bytes()[..], &0x30422u64.to_le_bytes(), &[0; 32]].concat();
        assert_eq!(classify(&DXGKRNL, 184, &kernel, true), Some((Source::Kernel, 5 << 32 | 0x30422)));
    }
    #[test]
    fn los_datos_cortos_no_se_leen_de_mas() {
        for n in 0..12 { assert_eq!(classify(&DXGI, 42, &dxgi(9, 0)[..n], true), None); }
        for n in 0..12 { assert_eq!(classify(&DXGKRNL, 184, &[0; 12][..n], true), None); }
    }
    #[test]
    fn la_funcion_de_etw_cuenta_eventos_armados_a_mano() {
        let hz = 10_000_000;
        let counter = Mutex::new(Counter::new(hz));
        let mut data = dxgi(77, 0);
        for i in 0..=120 {
            let mut record = EVENT_RECORD { UserContext: (&raw const counter).cast_mut().cast(), UserData: data.as_mut_ptr().cast(), UserDataLength: data.len() as u16, ..Default::default() };
            record.EventHeader.ProviderId = DXGI;
            record.EventHeader.EventDescriptor.Id = 42;
            record.EventHeader.ProcessId = 1234;
            record.EventHeader.TimeStamp = i * hz / 60;
            unsafe { on_event(&mut record) };
        }
        let r = counter.lock().unwrap().rates(2 * hz)[0];
        assert!(r.pid == 1234 && (r.fps - 60.0).abs() < 0.5);
        unsafe { on_event(std::ptr::null_mut()) };
    }
    #[test]
    fn reconoce_sus_sesiones() {
        assert_eq!(owner(&session_name(4321)), Some(4321));
        for other in ["Islet-FPS-", "Islet-FPS-x", "islet-fps-1", "NT Kernel Logger", ""] { assert_eq!(owner(other), None, "{other}"); }
        // El nombre se lee de donde lo escribe Windows, y listar sin permiso no falla.
        let mut p = Properties::query();
        let at = p.get().LoggerNameOffset as usize;
        let text = wide(&session_name(7));
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), p.0.as_mut_ptr().cast::<u8>().add(at).cast(), text.len()); }
        assert_eq!(p.name(), "Islet-FPS-7");
        assert!(sessions().iter().all(|n| !n.is_empty()));
    }
    #[test]
    fn sin_administrador_falla_limpio() {
        if super::super::helper::elevated() { return; }
        let shared = Arc::new(Mutex::new(Counter::new(1)));
        assert_eq!(Session::start("Islet-FPS-prueba", shared.clone()).err(), Some(5));
        assert_eq!(Arc::strong_count(&shared), 1);
    }
}
