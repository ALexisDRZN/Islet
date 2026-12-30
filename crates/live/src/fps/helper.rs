//! El lado elevado: mide y manda solo números a Islet. No recibe órdenes ni lee nada de la tubería.
use super::count::Counter;
use super::etw::{self, Session, Shared};
use super::protocol::{Message, Target, MAX_RATES};
use crate::util::{exe_path, wide, Handle};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::{SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, SetNamedPipeHandleState, PIPE_READMODE_MESSAGE};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, WaitForSingleObject, PROCESS_SYNCHRONIZE};

pub const OK: i32 = 0;
pub const BAD_ARGS: i32 = 2;
pub const NO_PIPE: i32 = 3;
pub const BAD_PEER: i32 = 4;
pub const NOT_ELEVATED: i32 = 5;
pub const ETW_FAILED: i32 = 6;

/// De dónde salen los cuadros: ETW de verdad o, en las pruebas, un hilo que los inventa.
pub trait Feed { fn alive(&self) -> bool; }
impl Feed for Session { fn alive(&self) -> bool { Session::alive(self) } }

pub fn main(args: &[String]) -> i32 {
    // Elevado: ninguna biblioteca se busca en la carpeta del programa, donde cualquiera podría dejarla.
    unsafe { let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32); }
    run(args, Duration::from_secs(1), |shared| {
        if !elevated() { return Err((NOT_ELEVATED, 5)); }
        etw::stop_orphans();
        // Una por ayudante: al apagar y encender rápido conviven dos y no deben detenerse entre sí.
        let name = etw::session_name(unsafe { GetCurrentProcessId() });
        // Una sesión ETW sobrevive al proceso. La versión final aborta en un pánico sin pasar por Drop.
        let (previous, stale) = (std::panic::take_hook(), name.clone());
        std::panic::set_hook(Box::new(move |info| { etw::stop_named(&stale); previous(info); }));
        Session::start(&name, shared).map_err(|code| (ETW_FAILED, code))
    })
}

pub fn run<F: Feed>(args: &[String], every: Duration, start: impl FnOnce(Shared) -> Result<F, (i32, u32)>) -> i32 {
    let Some(target) = Target::parse(args) else { return BAD_ARGS };
    let Some(pipe) = connect(&target) else { return NO_PIPE };
    let Some(parent) = verify(&pipe, &target) else { return BAD_PEER };
    let counter = Arc::new(Mutex::new(Counter::new(etw::ticks_per_sec())));
    let feed = match start(counter.clone()) {
        Ok(feed) => feed,
        Err((exit, code)) => { send(&pipe, &Message::Error(code)); return exit }
    };
    loop {
        if !feed.alive() { send(&pipe, &Message::Error(1062)); return ETW_FAILED; } // ERROR_SERVICE_NOT_ACTIVE
        let mut rates = counter.lock().unwrap_or_else(|e| e.into_inner()).rates(etw::now());
        rates.truncate(MAX_RATES);
        // Si Islet cerró la tubería, el envío falla y aquí termina todo; Drop detiene la sesión ETW.
        if !send(&pipe, &Message::Rates(rates)) { return OK; }
        // La espera es sobre el proceso padre: si muere, no hay que aguardar al siguiente segundo.
        if unsafe { WaitForSingleObject(parent.0, every.as_millis() as u32) } != WAIT_TIMEOUT { return OK; }
    }
}

fn connect(target: &Target) -> Option<Handle> {
    let name = wide(&target.pipe());
    unsafe {
        // SECURITY_ANONYMOUS: quien esté del otro lado no puede hacerse pasar por este proceso elevado.
        let flags = SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS;
        let pipe = Handle(CreateFileW(PCWSTR(name.as_ptr()), GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None).ok()?);
        let _ = SetNamedPipeHandleState(pipe.0, Some(&PIPE_READMODE_MESSAGE), None, None);
        Some(pipe)
    }
}

/// El servidor debe ser el proceso que lanzó al ayudante y el mismo ejecutable. Devuelve su identificador para vigilarlo.
fn verify(pipe: &Handle, target: &Target) -> Option<Handle> {
    unsafe {
        let mut server = 0;
        GetNamedPipeServerProcessId(pipe.0, &mut server).ok()?;
        if server != target.parent { return None; }
        let parent = Handle(OpenProcess(PROCESS_SYNCHRONIZE, false, server).ok()?);
        let own = exe_path(GetCurrentProcessId())?;
        exe_path(server)?.eq_ignore_ascii_case(&own).then_some(parent)
    }
}

fn send(pipe: &Handle, message: &Message) -> bool {
    let bytes = message.encode();
    let mut written = 0;
    unsafe { WriteFile(pipe.0, Some(&bytes), Some(&mut written), None) }.is_ok() && written as usize == bytes.len()
}

pub fn elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() { return false; }
        let token = Handle(token);
        let mut info = TOKEN_ELEVATION::default();
        let mut size = 0;
        GetTokenInformation(token.0, TokenElevation, Some((&raw mut info).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size).is_ok() && info.TokenIsElevated != 0
    }
}
