//! FPS del programa en primer plano, medidos con ETW y sin inyectar nada.
//!
//! Leer esos eventos exige administrador, así que Islet se lanza a sí mismo como ayudante elevado (UAC) solo
//! cuando el usuario lo activa. El ayudante manda números por una tubería y termina al cerrarse `Fps`.
//! `main` debe llamar a `helper_main` antes que nada si el primer argumento es `HELPER_ARG`.
mod count;
mod etw;
mod helper;
mod protocol;
mod screen;

pub use count::Rate;

use crate::util::{event, join, signal, wide, Com, Handle};
use protocol::{Message, Target, MAX_BYTES};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{w, Error, Result, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessId, OpenProcessToken, ResetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// Primer argumento del modo ayudante.
pub const HELPER_ARG: &str = "--fps-helper";

/// Punto de entrada del ayudante. `args` son los que siguen a `HELPER_ARG`; devuelve el código de salida.
pub fn helper_main(args: &[String]) -> i32 { helper::main(args) }

#[derive(Clone, Debug, PartialEq)]
pub struct FpsSample {
    pub rate: Rate,
    /// Nombre del ejecutable sin extensión; vacío si el proceso no se deja consultar.
    pub app: String,
    pub fullscreen: bool,
    /// Suposición: pantalla completa y no es un navegador, reproductor ni el escritorio.
    pub game: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FpsEvent {
    /// El usuario ya aceptó y se está midiendo.
    Running,
    /// Una vez por segundo. None si lo que está al frente no presenta cuadros.
    Sample(Option<FpsSample>),
    /// El usuario rechazó el permiso. No volver a pedirlo sin otro clic.
    Declined,
    /// No se pudo o se interrumpió. Código de Windows.
    Failed(u32),
}
pub type FpsCallback = Arc<dyn Fn(FpsEvent) + Send + Sync>;

/// Medición en curso. Soltarla cierra la tubería y el ayudante termina en un segundo como mucho.
pub struct Fps { stop: Arc<Handle>, asking: Arc<AtomicBool>, thread: Option<JoinHandle<()>> }

/// **Muestra el aviso de administrador de Windows**: llamar solo tras un clic del usuario. No bloquea.
/// `owner` es el HWND de Islet (0 si no hay) para que el aviso salga delante.
pub fn start_fps(owner: isize, callback: FpsCallback) -> Result<Fps> {
    start_with(callback, screen::foreground, Duration::from_secs(30), move |target| launch_elevated(owner, target))
}

type Pick = fn(&[Rate]) -> Option<FpsSample>;

fn start_with(callback: FpsCallback, pick: Pick, limit: Duration, launch: impl FnOnce(&Target) -> Result<Handle> + Send + 'static) -> Result<Fps> {
    let stop = Arc::new(event()?);
    let asking = Arc::new(AtomicBool::new(true));
    let (stop2, asking2) = (stop.clone(), asking.clone());
    let thread = thread::Builder::new().name("islet-fps".into()).spawn(move || {
        let cb = callback.clone();
        let result = serve(&stop2, &asking2, limit, launch, pick, &*callback);
        if is_set(&stop2) { return; }
        match result {
            Err(e) if win32_code(&e) == ERROR_CANCELLED.0 => cb(FpsEvent::Declined),
            Err(e) => cb(FpsEvent::Failed(win32_code(&e))),
            Ok(()) => {}
        }
    }).map_err(|_| Error::from_hresult(E_OUTOFMEMORY))?;
    Ok(Fps { stop, asking, thread: Some(thread) })
}

impl Fps {
    /// False cuando la medición terminó sola (rechazada, fallida o el ayudante murió).
    pub fn is_active(&self) -> bool { self.thread.as_ref().is_some_and(|t| !t.is_finished()) }
}
impl Drop for Fps {
    fn drop(&mut self) {
        signal(&self.stop);
        // Con el aviso de UAC abierto el hilo no puede volver: se deja solo y termina en cuanto se responda.
        if self.asking.load(Ordering::Acquire) { self.thread.take(); }
        join(&mut self.thread);
    }
}

/// Código de Windows contenido en un HRESULT, o el HRESULT entero.
fn win32_code(e: &Error) -> u32 {
    let code = e.code().0 as u32;
    if code & 0xffff_0000 == 0x8007_0000 { code & 0xffff } else { code }
}
fn is_set(event: &Handle) -> bool { unsafe { WaitForMultipleObjects(&[event.0], false, 0) == WAIT_OBJECT_0 } }

fn serve(stop: &Handle, asking: &AtomicBool, limit: Duration, launch: impl FnOnce(&Target) -> Result<Handle>, pick: Pick, callback: &(dyn Fn(FpsEvent) + Send + Sync)) -> Result<()> {
    let target = Target { token: format!("{:032x}", GUID::new()?.to_u128()), parent: std::process::id() };
    let pipe = create_pipe(&target.pipe())?;
    if is_set(stop) { return Ok(()); }
    let child = launch(&target);
    asking.store(false, Ordering::Release);
    let child = child?;
    let mut io = Overlapped::new(&pipe)?;
    // Si el ayudante muere antes de conectar no hay que agotar el límite.
    io.connect(&[stop.0, child.0], limit)?;
    let mut client = 0;
    unsafe {
        GetNamedPipeClientProcessId(pipe.0, &mut client)?;
        if client == 0 || client != GetProcessId(child.0) { return Err(ERROR_ACCESS_DENIED.into()); }
    }
    let mut running = false;
    loop {
        let mut buffer = [0u8; MAX_BYTES];
        let n = io.read(&mut buffer, stop.0)?;
        // Podía haber datos esperando si se soltó con el aviso de UAC abierto.
        if is_set(stop) { return Ok(()); }
        match Message::decode(&buffer[..n]).ok_or(Error::from(ERROR_INVALID_DATA))? {
            Message::Error(code) => return Err(WIN32_ERROR(code).into()),
            Message::Rates(rates) => {
                if !running { running = true; callback(FpsEvent::Running); }
                callback(FpsEvent::Sample(pick(&rates)));
            }
        }
    }
}

/// Operación de tubería que se puede abandonar: el búfer y la estructura viven hasta que Windows la suelta.
struct Overlapped<'a> { pipe: &'a Handle, done: Handle, state: Box<OVERLAPPED> }
impl<'a> Overlapped<'a> {
    fn new(pipe: &'a Handle) -> Result<Self> { Ok(Self { pipe, done: event()?, state: Box::default() }) }
    fn reset(&mut self) -> *mut OVERLAPPED {
        unsafe { let _ = ResetEvent(self.done.0); }
        *self.state = OVERLAPPED { hEvent: self.done.0, ..Default::default() };
        &mut *self.state
    }
    fn connect(&mut self, others: &[HANDLE], limit: Duration) -> Result<()> {
        let state = self.reset();
        match unsafe { ConnectNamedPipe(self.pipe.0, Some(state)) } {
            // NO_DATA: conectó, escribió y ya cerró. Lo que dejó (por qué falló) todavía se puede leer.
            Err(e) if matches!(WIN32_ERROR(win32_code(&e)), ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => Ok(()),
            started => self.finish(started, others, limit.as_millis() as u32).map(|_| ()),
        }
    }
    fn read(&mut self, buffer: &mut [u8], stop: HANDLE) -> Result<usize> {
        let state = self.reset();
        let started = unsafe { ReadFile(self.pipe.0, Some(buffer), None, Some(state)) };
        self.finish(started, &[stop], INFINITE)
    }
    fn finish(&mut self, started: Result<()>, others: &[HANDLE], limit: u32) -> Result<usize> {
        if let Err(e) = started {
            if win32_code(&e) != ERROR_IO_PENDING.0 { return Err(e); }
        }
        let handles: Vec<HANDLE> = [self.done.0].into_iter().chain(others.iter().copied()).collect();
        let mut n = 0;
        unsafe {
            let waited = WaitForMultipleObjects(&handles, false, limit);
            if waited != WAIT_OBJECT_0 { let _ = CancelIoEx(self.pipe.0, Some(&*self.state)); }
            // Tras cancelar también se espera: hasta entonces Windows puede escribir en el búfer.
            let result = GetOverlappedResult(self.pipe.0, &*self.state, &mut n, true);
            // Si justo terminó bien, vale aunque también venciera el plazo.
            result.map_err(|e| match waited { WAIT_OBJECT_0 => e, WAIT_TIMEOUT => ERROR_TIMEOUT.into(), _ => ERROR_PROCESS_ABORTED.into() })?;
        }
        Ok(n as usize)
    }
}

/// Tubería de una sola instancia, solo de entrada, local y con acceso únicamente para el usuario actual.
fn create_pipe(name: &str) -> Result<Handle> {
    let sddl = wide(&format!("D:P(A;;GA;;;{})", user_sid()?));
    let name = wide(name);
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: false.into() };
        let pipe = CreateNamedPipeW(PCWSTR(name.as_ptr()), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 4096, 0, Some(&attributes));
        let error = Error::from_thread();
        LocalFree(Some(HLOCAL(descriptor.0)));
        if pipe.is_invalid() { Err(error) } else { Ok(Handle(pipe)) }
    }
}

fn user_sid() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        let mut size = 0;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut size);
        // u64 para que TOKEN_USER quede alineado.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
        GetTokenInformation(token.0, TokenUser, Some(buffer.as_mut_ptr().cast()), size, &mut size)?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let sid = String::from_utf16_lossy(text.as_wide());
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid)
    }
}

fn launch_elevated(owner: isize, target: &Target) -> Result<Handle> {
    let _com = Com::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    let exe = std::env::current_exe().map_err(|_| Error::from(ERROR_FILE_NOT_FOUND))?;
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let args = wide(&target.args());
    let mut system = [0u16; 260];
    unsafe {
        // Carpeta de trabajo fija, para que el proceso elevado no herede una cualquiera.
        GetSystemDirectoryW(Some(&mut system));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: HWND(owner as *mut _),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            lpDirectory: PCWSTR(system.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info)?;
        if info.hProcess.is_invalid() { return Err(ERROR_INVALID_HANDLE.into()); }
        Ok(Handle(info.hProcess))
    }
}

#[cfg(test)]
mod tests;
