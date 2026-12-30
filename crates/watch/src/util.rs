//! Piezas pequeñas: identificadores que se cierran solos, registro, espera combinada y apartamento COM.
use std::sync::{Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT};

/// Un hilo caído no debe arrastrar a los demás: se ignora el envenenamiento.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// HANDLE que se cierra solo.
pub struct Handle(pub HANDLE);
// Un HANDLE de evento o proceso se puede usar desde cualquier hilo.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() { unsafe { let _ = CloseHandle(self.0); } }
    }
}
/// Evento de reinicio manual sin nombre.
pub fn event() -> Result<Handle> { Ok(Handle(unsafe { CreateEventW(None, true, false, None) }?)) }
pub fn signal(event: &Handle) { unsafe { let _ = SetEvent(event.0); } }
pub fn reset(event: &Handle) { unsafe { let _ = ResetEvent(event.0); } }
pub fn is_set(handle: HANDLE) -> bool { unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 } }

/// Duerme hasta que se active alguno, venza `until` o (con `messages`) llegue un mensaje. Sin plazo, para siempre.
pub fn sleep_on(handles: &[HANDLE], until: Option<Instant>, messages: bool) {
    let ms = until.map_or(u32::MAX, |t| {
        // Hacia arriba: despertar un milisegundo antes daría una vuelta en vano.
        t.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(u128::from(u32::MAX - 1)) as u32
    });
    let woke = unsafe {
        if messages { MsgWaitForMultipleObjectsEx(Some(handles), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) } else { WaitForMultipleObjects(handles, false, ms) }
    };
    // No debería pasar, pero si pasa no hay que girar en vacío.
    if woke == WAIT_FAILED { thread::sleep(Duration::from_secs(1)); }
}
/// Atiende los mensajes pendientes: así llegan los avisos de Windows y las llamadas de COM.
pub fn pump() {
    let mut msg = MSG::default();
    unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&msg); } }
}

/// Espera a que termine un hilo, salvo que sea el actual: soltar un servicio desde su propio aviso no debe colgarse.
pub fn join(thread: &mut Option<JoinHandle<()>>) {
    if let Some(t) = thread.take().filter(|t| t.thread().id() != thread::current().id()) { let _ = t.join(); }
}

pub struct Com(bool);
impl Com {
    pub fn enter() -> Self { Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok()) }
}
impl Drop for Com {
    fn drop(&mut self) { if self.0 { unsafe { CoUninitialize() } } }
}

/// Copia un texto que Windows reservó con CoTaskMemAlloc y lo libera.
pub fn take(p: PWSTR) -> String {
    if p.is_null() { return String::new(); }
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Clave del registro abierta solo para leer y recibir avisos.
pub struct Key(HKEY);
impl Key {
    pub fn open(parent: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        (unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, KEY_READ, &mut key) } == ERROR_SUCCESS).then_some(Self(key))
    }
    pub fn child(&self, name: &str) -> Option<Self> { Self::open(self.0, name) }
    pub fn children(&self) -> Vec<String> {
        let mut names = Vec::new();
        // El nombre de una clave no pasa de 255 caracteres.
        let mut buffer = [0u16; 256];
        loop {
            let mut len = buffer.len() as u32;
            if unsafe { RegEnumKeyExW(self.0, names.len() as u32, Some(PWSTR(buffer.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS { return names; }
            names.push(String::from_utf16_lossy(&buffer[..len as usize]));
        }
    }
    pub fn number(&self, name: &str) -> Option<u64> {
        let (mut value, mut size) = (0u64, 8u32);
        let read = unsafe { RegGetValueW(self.0, None, &HSTRING::from(name), RRF_RT_REG_QWORD, None, Some(&raw mut value as _), Some(&mut size)) };
        (read == ERROR_SUCCESS).then_some(value)
    }
    /// Pide el aviso del próximo cambio. Es de un solo uso: hay que pedirlo otra vez, y antes de leer, para no perder nada.
    pub fn notify(&self, changed: &Handle) -> bool {
        reset(changed);
        unsafe { RegNotifyChangeKeyValue(self.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(changed.0), true) == ERROR_SUCCESS }
    }
}
impl Drop for Key {
    fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.0); } }
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;
    /// Carpeta temporal que se borra sola.
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("islet-watch-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
}
