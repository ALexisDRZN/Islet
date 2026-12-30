//! Avisa a los servicios vivos cuando el equipo vuelve de la suspensión.
use crate::service::Shared;
use std::{
    ffi::c_void,
    sync::{Mutex, Once, Weak},
};
use windows::Win32::{
    Foundation::HANDLE,
    System::Power::{PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS},
    UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC},
};

static LISTENERS: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());
static REGISTER: Once = Once::new();

unsafe extern "system" fn on_power(_: *const c_void, kind: u32, _: *const c_void) -> u32 {
    if kind == PBT_APMRESUMEAUTOMATIC {
        let live: Vec<_> = LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade).collect();
        live.iter().for_each(|s| s.resumed());
    }
    0
}

/// Un solo registro por proceso que nunca se retira: así no hay carrera entre soltar un servicio y un
/// aviso en curso. Si Windows lo rechaza, el servicio igual revisa la hora cada pocos minutos.
pub(crate) fn watch(s: Weak<Shared>) {
    let mut l = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
    l.retain(|w| w.strong_count() > 0);
    l.push(s);
    drop(l);
    REGISTER.call_once(|| {
        let _ = register();
    });
}
fn register() -> windows::core::Result<()> {
    let p = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() };
    let mut h = std::ptr::null_mut();
    // SAFETY: Windows copia los parámetros; la función es estática.
    unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, HANDLE(&p as *const _ as *mut c_void), &mut h) }.ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_acepta_el_registro() {
        super::register().unwrap();
    }
}
