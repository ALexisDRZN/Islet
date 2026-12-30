//! El interruptor "No molestar" de Windows.
//!
//! No hay API pública para cambiarlo. `IQuietHoursSettings` es la interfaz interna que usan Configuración y el centro de
//! notificaciones (la atiende el servicio de notificaciones del usuario). El orden de sus métodos se comprobó con los
//! símbolos públicos de `QuietHours.dll` en la compilación 26200. Si un día cambia el identificador, CoCreateInstance
//! falla y no se toca nada. Para saber si está activo sí hay API pública: `NotificationMode`.
#![allow(non_snake_case)] // Nombres de la interfaz de Windows.
use crate::util::{take_pwstr, wide, Mail};
use windows::core::{interface_decl, Result, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
use windows::UI::Notifications::{ToastNotificationManager, ToastNotificationManagerForUser, ToastNotificationMode};

/// Lo que pone el botón "No molestar" de Windows: solo pasan las prioritarias.
pub const DO_NOT_DISTURB: &str = "Microsoft.QuietHoursProfile.PriorityOnly";
const QUIET_HOURS_SETTINGS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);

// El orden es la tabla de métodos: no mover ni quitar. Los que siguen no se usan y no hace falta declararlos.
interface_decl! {
    unsafe trait IQuietHoursSettings(IQuietHoursSettings_Vtbl, IQuietHoursSettings_Impl) : windows::core::IUnknown
        = 0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f
    {
        unsafe fn get_UserSelectedProfile(&self, profile: *mut PWSTR) -> HRESULT;
        unsafe fn put_UserSelectedProfile(&self, profile: PCWSTR) -> HRESULT;
    }
}

pub trait Profile {
    /// El perfil elegido por el usuario. No cambia con las reglas automáticas (juegos, horario).
    fn get(&self) -> Result<String>;
    fn set(&self, profile: &str) -> Result<()>;
}

pub struct Windows;
impl Windows {
    // Se pide cada vez: el servicio puede reiniciarse, y se usa unas pocas veces al día.
    fn open() -> Result<IQuietHoursSettings> { unsafe { CoCreateInstance(&QUIET_HOURS_SETTINGS, None, CLSCTX_LOCAL_SERVER) } }
}
impl Profile for Windows {
    fn get(&self) -> Result<String> {
        let mut text = PWSTR::null();
        unsafe { Self::open()?.get_UserSelectedProfile(&mut text).ok()?; }
        Ok(take_pwstr(text))
    }
    fn set(&self, profile: &str) -> Result<()> {
        let profile = wide(profile);
        unsafe { Self::open()?.put_UserSelectedProfile(PCWSTR(profile.as_ptr())).ok() }
    }
}

/// Si Windows está callando notificaciones, por el motivo que sea, con aviso de cambios.
pub struct Mode { manager: ToastNotificationManagerForUser, token: Option<i64> }
impl Mode {
    pub fn watch<M: Send + 'static>(mail: Mail<M>, changed: fn() -> M) -> Result<Self> {
        let manager = ToastNotificationManager::GetDefault()?;
        let token = manager.NotificationModeChanged(&TypedEventHandler::new(move |_, _| { mail.send(changed()); Ok(()) })).ok();
        Ok(Self { manager, token })
    }
    pub fn quiet(&self) -> bool { self.manager.NotificationMode().is_ok_and(|m| m != ToastNotificationMode::Unrestricted) }
}
impl Drop for Mode { fn drop(&mut self) { if let Some(t) = self.token { let _ = self.manager.RemoveNotificationModeChanged(t); } } }

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    #[test]
    fn los_metodos_estan_en_su_lugar() {
        assert_eq!(offset_of!(IQuietHoursSettings_Vtbl, get_UserSelectedProfile), 3 * size_of::<usize>());
        assert_eq!(offset_of!(IQuietHoursSettings_Vtbl, put_UserSelectedProfile), 4 * size_of::<usize>());
    }
}
