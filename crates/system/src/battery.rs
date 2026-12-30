//! Batería. `charging` significa "conectada a la corriente": así llegar al 100 % no parece una desconexión.
use islet_core::Battery;
use windows::Win32::{
    Foundation::{HANDLE, NO_ERROR},
    System::{
        Power::*,
        SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING},
    },
    UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK,
};

fn parse(s: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    // 128: no hay batería. 255: desconocido.
    if s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
        return None;
    }
    let charging = s.ACLineStatus == 1;
    let minutes_left = (!charging && s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime / 60);
    Some(Battery { percent: s.BatteryLifePercent, charging, minutes_left })
}

/// None en equipos de escritorio.
pub fn read() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    parse(&s)
}

/// Mientras viva, Windows llama a `wake` al conectar el cargador o cambiar el porcentaje.
pub struct PowerWatch(Vec<HPOWERNOTIFY>);
impl PowerWatch {
    pub fn new() -> Self {
        // Windows copia los parámetros; el contexto no se usa.
        let mut params = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() };
        let mut handles = Vec::new();
        for guid in [&GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING] {
            let mut h = std::ptr::null_mut();
            let r = unsafe { PowerSettingRegisterNotification(guid, DEVICE_NOTIFY_CALLBACK, HANDLE(&raw mut params as _), &mut h) };
            if r == NO_ERROR {
                handles.push(HPOWERNOTIFY(h as isize));
            }
        }
        Self(handles)
    }
}
impl Drop for PowerWatch {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            unsafe {
                let _ = PowerSettingUnregisterNotification(h);
            }
        }
    }
}
unsafe extern "system" fn on_power(_: *const core::ffi::c_void, _: u32, _: *const core::ffi::c_void) -> u32 {
    crate::monitor::wake();
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpreta() {
        let s = |ac, flag, pct, secs| SYSTEM_POWER_STATUS { ACLineStatus: ac, BatteryFlag: flag, BatteryLifePercent: pct, BatteryLifeTime: secs, ..Default::default() };
        assert_eq!(parse(&s(1, 128, 255, u32::MAX)), None);
        assert_eq!(parse(&s(255, 255, 255, u32::MAX)), None);
        assert_eq!(parse(&s(0, 1, 80, 5400)), Some(Battery { percent: 80, charging: false, minutes_left: Some(90) }));
        assert_eq!(parse(&s(0, 1, 80, u32::MAX)), Some(Battery { percent: 80, charging: false, minutes_left: None }));
        assert_eq!(parse(&s(1, 1, 100, 60)), Some(Battery { percent: 100, charging: true, minutes_left: None }));
    }
}
