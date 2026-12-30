//! Bloq Mayús y distribución del teclado.
//!
//! Windows no avisa a otros programas de ninguno de los dos cambios. Los caminos que sí avisan (gancho global de
//! teclado, Raw Input en segundo plano, reservar la tecla) recibirían todo lo que se escribe o se la quitarían a los
//! demás, así que aquí solo se pregunta el estado una vez por segundo: tres llamadas, unos microsegundos. Nunca se
//! consulta ninguna otra tecla. Sin tocar la PC un minuto, cada 5 s.
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, GetLastInputInfo, LASTINPUTINFO, VK_CAPITAL};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// "ES"
    pub code: String,
    /// "Español (México)"
    pub name: String,
}

/// Estado actual, por si la interfaz quiere enseñarlo sin esperar a un cambio.
pub fn caps_lock() -> bool { unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0 } }

/// Distribución de la ventana donde se escribe; cada ventana puede tener la suya. 0 si no se sabe.
pub(crate) fn current_layout() -> usize {
    unsafe {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // La que tiene el foco: en las apps de la Tienda no es del mismo proceso que el marco de fuera.
        let focused = GetGUIThreadInfo(0, &mut info).is_ok() && !info.hwndFocus.is_invalid();
        let window = if focused { info.hwndFocus } else { GetForegroundWindow() };
        if window.is_invalid() { return 0; }
        GetKeyboardLayout(GetWindowThreadProcessId(window, None)).0 as usize
    }
}
pub(crate) fn describe(layout: usize) -> Layout {
    let language = (layout & 0xFFFF) as u32;
    let mut locale = [0u16; 85];
    let known = unsafe { LCIDToLocaleName(language, Some(&mut locale), 0) } > 0;
    let read = |what: u32| {
        let mut text = [0u16; 128];
        let len = if known { unsafe { GetLocaleInfoEx(PCWSTR(locale.as_ptr()), what, Some(&mut text)) } } else { 0 };
        String::from_utf16_lossy(&text[..(len.max(1) - 1) as usize])
    };
    let (code, name) = (read(LOCALE_SISO639LANGNAME).to_uppercase(), read(LOCALE_SLOCALIZEDDISPLAYNAME));
    if code.is_empty() || name.is_empty() { return Layout { code: format!("{language:04X}"), name: "Otro teclado".into() }; }
    let mut c = name.chars();
    let name = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    Layout { code, name }
}

/// Tiempo sin tocar teclado ni ratón. Solo da la hora del último toque, no cuál fue.
fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() { return Duration::ZERO; }
        Duration::from_millis(u64::from(GetTickCount().wrapping_sub(last.dwTime)))
    }
}
pub(crate) fn pause() -> Duration { Duration::from_secs(if idle() < Duration::from_secs(60) { 1 } else { 5 }) }

/// Avisa solo de los cambios: la primera lectura y las que fallan no cuentan.
#[derive(Default)]
pub(crate) struct Last<T>(Option<T>);
impl<T: PartialEq + Copy> Last<T> {
    pub fn changed(&mut self, value: T) -> bool { self.0.replace(value).is_some_and(|old| old != value) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn describe_idiomas() {
        assert_eq!(describe(0x080A_080A).code, "ES");
        assert_eq!(describe(0x0409_0409).code, "EN");
        assert_eq!(describe(0xF002_0411).code, "JA");
        assert!(describe(0x080A).name.chars().next().unwrap().is_uppercase());
        assert_eq!(describe(0x0000_FFFE).name, "Otro teclado");
    }
    #[test]
    fn solo_cambios() {
        let mut l = Last::default();
        assert_eq!([true, true, false, false, true].map(|v| l.changed(v)), [false, false, true, false, true]);
    }
    #[test]
    fn leer_no_falla() {
        caps_lock();
        current_layout();
        assert!([1, 5].contains(&pause().as_secs()));
    }
}
