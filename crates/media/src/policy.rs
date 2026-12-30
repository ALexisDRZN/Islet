//! Cambiar la salida predeterminada. Windows no tiene API pública para esto; `IPolicyConfig` es la interfaz
//! interna que usa su propio panel de sonido (igual desde Windows 7). Si un día falta, CoCreateInstance falla y ya.
#![allow(non_snake_case)] // Nombres de la interfaz de Windows.
use std::ffi::c_void;
use windows::core::{interface_decl, Result, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Media::Audio::{eCommunications, eConsole, eMultimedia, ERole};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

// El orden es la tabla de métodos: no mover ni quitar. Solo se llama a SetDefaultEndpoint, que es el
// 11.º después de IUnknown; los demás están para ocupar su lugar y por eso llevan punteros genéricos.
interface_decl! {
    unsafe trait IPolicyConfig(IPolicyConfig_Vtbl, IPolicyConfig_Impl) : windows::core::IUnknown
        = 0xf8679f50_850a_41cf_9c72_430f290290c8
    {
        unsafe fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
        unsafe fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
        unsafe fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
        unsafe fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        unsafe fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, period: *mut i64, minimum: *mut i64) -> HRESULT;
        unsafe fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
        unsafe fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        unsafe fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        unsafe fn GetPropertyValue(&self, device: PCWSTR, store: i32, key: *const c_void, value: *mut c_void) -> HRESULT;
        unsafe fn SetPropertyValue(&self, device: PCWSTR, store: i32, key: *const c_void, value: *mut c_void) -> HRESULT;
        unsafe fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> Result<()>;
        unsafe fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
    }
}

/// `id` debe ser de una salida activa; quien llama lo comprueba.
pub fn set_default_output(id: &str) -> Result<()> {
    let id = HSTRING::from(id);
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), eConsole)?;
        // Los otros dos papeles acompañan al principal; si alguno falla, el cambio importante ya está hecho.
        let _ = policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), eMultimedia);
        let _ = policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), eCommunications);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn set_default_endpoint_esta_en_su_lugar() {
        assert_eq!(offset_of!(IPolicyConfig_Vtbl, SetDefaultEndpoint), 13 * size_of::<usize>());
        assert_eq!(size_of::<IPolicyConfig_Vtbl>(), 15 * size_of::<usize>());
    }

    /// Solo crea el objeto y lo suelta; no cambia nada. `cargo test -- --ignored`, depende de Windows.
    #[test]
    #[ignore]
    fn windows_ofrece_la_interfaz() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL).unwrap();
        }
    }
}
