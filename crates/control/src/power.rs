//! Bloquear, suspender, reiniciar y apagar.
//!
//! **Todo salvo bloquear debe llamarse solo después de que el usuario lo confirme en la interfaz**: aquí no se pregunta
//! nada. Nunca se fuerza: si un programa tiene algo sin guardar, Windows lo muestra y el usuario decide.
use crate::util::Handle;
use std::thread;
use std::time::Duration;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_NOT_ALL_ASSIGNED, ERROR_SHUTDOWN_IN_PROGRESS, ERROR_SHUTDOWN_IS_SCHEDULED, ERROR_SHUTDOWN_USERS_LOGGED_ON, ERROR_SUCCESS, HANDLE, LPARAM, LUID, WIN32_ERROR, WPARAM};
use windows::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
use windows::Win32::System::Power::{GetPwrCapabilities, SetSuspendState, SYSTEM_POWER_CAPABILITIES};
use windows::Win32::System::Shutdown::{InitiateShutdownW, LockWorkStation, SHTDN_REASON_FLAG_PLANNED, SHUTDOWN_FLAGS, SHUTDOWN_HYBRID, SHUTDOWN_POWEROFF, SHUTDOWN_RESTART};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW, SC_MONITORPOWER, WINDOW_EX_STYLE, WM_SYSCOMMAND, WS_POPUP};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerOrder { Lock, Sleep, Restart, ShutDown }

/// Vuelve enseguida; `failed` llega desde otro hilo solo si Windows se negó.
/// **`Sleep`, `Restart` y `ShutDown`: únicamente tras confirmarlo el usuario.**
pub fn power(order: PowerOrder, failed: impl FnOnce(String) + Send + 'static) {
    let _ = thread::Builder::new().name("islet-energia".into()).spawn(move || if let Err(e) = run(order, &Windows) { failed(e); });
}

trait Machine {
    fn lock(&self) -> Result<()>;
    /// El equipo solo tiene la suspensión moderna (S0): la clásica falla.
    fn modern_standby(&self) -> bool;
    fn suspend(&self) -> Result<()>;
    fn screen_off(&self) -> Result<()>;
    fn allow_shutdown(&self) -> Result<()>;
    fn shut_down(&self, flags: SHUTDOWN_FLAGS) -> WIN32_ERROR;
}

fn run(order: PowerOrder, pc: &dyn Machine) -> std::result::Result<(), String> {
    let refused = |what: &str| format!("Windows no permitió {what}.");
    match order {
        PowerOrder::Lock => pc.lock().map_err(|_| refused("bloquear la sesión")),
        PowerOrder::Sleep if pc.modern_standby() => pc.screen_off().map_err(|_| refused("suspender")),
        PowerOrder::Sleep => pc.allow_shutdown().and_then(|()| pc.suspend()).map_err(|_| refused("suspender")),
        PowerOrder::Restart | PowerOrder::ShutDown => {
            // Híbrido es el "Inicio rápido" de Windows; si está desactivado, apaga por completo.
            let (flags, what) = if order == PowerOrder::Restart { (SHUTDOWN_RESTART, "reiniciar") } else { (SHUTDOWN_POWEROFF | SHUTDOWN_HYBRID, "apagar") };
            pc.allow_shutdown().map_err(|_| refused(what))?;
            match pc.shut_down(flags) {
                ERROR_SUCCESS => Ok(()),
                ERROR_SHUTDOWN_IN_PROGRESS | ERROR_SHUTDOWN_IS_SCHEDULED => Err("El equipo ya se está apagando o reiniciando.".into()),
                ERROR_SHUTDOWN_USERS_LOGGED_ON => Err("Otra persona tiene la sesión abierta en este equipo.".into()),
                _ => Err(refused(what)),
            }
        }
    }
}

struct Windows;
impl Machine for Windows {
    fn lock(&self) -> Result<()> { unsafe { LockWorkStation() } }
    fn modern_standby(&self) -> bool {
        let mut c = SYSTEM_POWER_CAPABILITIES::default();
        unsafe { GetPwrCapabilities(&mut c) != 0 && c.AoAc != 0 && c.SystemS3 == 0 }
    }
    fn suspend(&self) -> Result<()> {
        // Vuelve al despertar.
        if unsafe { SetSuspendState(0, 0, 0) } == 0 { return Err(Error::from_thread()); }
        Ok(())
    }
    /// En la suspensión moderna el equipo entra en reposo al apagarse la pantalla; no hay otra función pública.
    fn screen_off(&self) -> Result<()> {
        // Que el ratón que acaba de confirmar no la vuelva a encender.
        thread::sleep(Duration::from_millis(700));
        unsafe {
            // Una ventana propia, nunca visible: mandarlo a todas dependería de que ninguna esté colgada.
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
            SendMessageW(window, WM_SYSCOMMAND, Some(WPARAM(SC_MONITORPOWER as usize)), Some(LPARAM(2)));
            DestroyWindow(window)
        }
    }
    fn allow_shutdown(&self) -> Result<()> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
            let token = Handle(token);
            let mut luid = LUID::default();
            LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid)?;
            let wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            AdjustTokenPrivileges(token.0, false, Some(&wanted), 0, None, None)?;
            // "Correcto" también cuando no concedió nada.
            if GetLastError() == ERROR_NOT_ALL_ASSIGNED { return Err(ERROR_NOT_ALL_ASSIGNED.into()); }
            Ok(())
        }
    }
    fn shut_down(&self, flags: SHUTDOWN_FLAGS) -> WIN32_ERROR {
        WIN32_ERROR(unsafe { InitiateShutdownW(PCWSTR::null(), PCWSTR::null(), 0, flags, SHTDN_REASON_FLAG_PLANNED) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::System::Shutdown::{SHUTDOWN_FORCE_OTHERS, SHUTDOWN_FORCE_SELF};

    struct Fake { modern: bool, answer: WIN32_ERROR, calls: RefCell<Vec<String>> }
    impl Fake {
        fn new(modern: bool, answer: WIN32_ERROR) -> Self { Self { modern, answer, calls: RefCell::default() } }
        fn note(&self, what: &str) -> Result<()> { self.calls.borrow_mut().push(what.into()); Ok(()) }
    }
    impl Machine for Fake {
        fn lock(&self) -> Result<()> { self.note("bloquear") }
        fn modern_standby(&self) -> bool { self.modern }
        fn suspend(&self) -> Result<()> { self.note("suspender") }
        fn screen_off(&self) -> Result<()> { self.note("pantalla") }
        fn allow_shutdown(&self) -> Result<()> { self.note("permiso") }
        fn shut_down(&self, flags: SHUTDOWN_FLAGS) -> WIN32_ERROR {
            assert_eq!(flags.0 & (SHUTDOWN_FORCE_SELF | SHUTDOWN_FORCE_OTHERS).0, 0, "nunca a la fuerza");
            let _ = self.note(if flags.contains(SHUTDOWN_RESTART) { "reiniciar" } else { "apagar" });
            self.answer
        }
    }
    fn calls(order: PowerOrder, modern: bool) -> Vec<String> {
        let pc = Fake::new(modern, ERROR_SUCCESS);
        run(order, &pc).unwrap();
        pc.calls.into_inner()
    }

    #[test]
    fn cada_orden_hace_lo_suyo() {
        assert_eq!(calls(PowerOrder::Lock, true), ["bloquear"]);
        assert_eq!(calls(PowerOrder::Sleep, true), ["pantalla"]);
        assert_eq!(calls(PowerOrder::Sleep, false), ["permiso", "suspender"]);
        assert_eq!(calls(PowerOrder::Restart, false), ["permiso", "reiniciar"]);
        assert_eq!(calls(PowerOrder::ShutDown, false), ["permiso", "apagar"]);
    }
    #[test]
    fn explica_por_que_no() {
        let e = run(PowerOrder::ShutDown, &Fake::new(false, ERROR_SHUTDOWN_USERS_LOGGED_ON)).unwrap_err();
        assert!(e.contains("Otra persona"));
        assert!(run(PowerOrder::Restart, &Fake::new(false, ERROR_NOT_ALL_ASSIGNED)).unwrap_err().contains("reiniciar"));
    }
    /// Solo lee capacidades y activa el privilegio en este proceso de prueba; no apaga nada.
    #[test]
    fn el_usuario_puede_apagar() {
        let _ = Windows.modern_standby();
        Windows.allow_shutdown().unwrap();
    }
}
