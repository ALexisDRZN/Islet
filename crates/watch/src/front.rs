//! Programa al frente, listas de programas del usuario y monitores.
use crate::programs::{Names, Program};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Front {
    pub program: Program,
    pub pid: u32,
    /// HWND.
    pub window: isize,
    pub monitor: Monitor,
}
/// Píxeles físicos del escritorio completo, si el proceso declara Per-Monitor V2 (Islet lo hace).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    /// HMONITOR.
    pub id: isize,
    pub x: i32, pub y: i32, pub w: i32, pub h: i32,
    pub primary: bool,
}

pub(crate) fn hwnd(window: isize) -> HWND { HWND(window as _) }

fn monitor(id: HMONITOR) -> Monitor {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(id, &mut info); }
    let RECT { left, top, right, bottom } = info.rcMonitor;
    Monitor { id: id.0 as isize, x: left, y: top, w: right - left, h: bottom - top, primary: info.dwFlags & MONITORINFOF_PRIMARY != 0 }
}
pub fn monitor_of(window: isize) -> Monitor { monitor(unsafe { MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST) }) }
/// Dónde está el ratón ahora. Solo cuando haga falta (al mostrar la isla): no hay aviso barato de que cambió.
pub fn monitor_under_mouse() -> Option<Monitor> {
    let mut at = POINT::default();
    unsafe {
        GetCursorPos(&mut at).ok()?;
        Some(monitor(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)))
    }
}

pub(crate) fn class(window: HWND) -> String {
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..len])
}
/// Las apps de la Tienda viven dentro de un marco que es de otro proceso: devuelve la ventana de la app.
pub(crate) fn content(window: HWND) -> HWND {
    unsafe extern "system" fn visit(child: HWND, found: LPARAM) -> BOOL {
        let core = class(child) == "Windows.UI.Core.CoreWindow";
        if core { unsafe { *(found.0 as *mut HWND) = child; } }
        (!core).into()
    }
    if class(window) != FRAME { return window; }
    let mut found = window;
    unsafe { let _ = EnumChildWindows(Some(window), Some(visit), LPARAM(&raw mut found as isize)); }
    found
}
const FRAME: &str = "ApplicationFrameWindow";
/// Escritorio, barra de tareas y las vistas pasajeras de Windows: ahí no hay ningún programa al frente.
const SHELL: [&str; 7] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "XamlExplorerHostIslandWindow", "MultitaskingViewFrame", "ForegroundStaging"];

pub(crate) enum Look {
    Nothing,
    /// Una ventana de Islet: sigue valiendo el programa de antes.
    Own,
    /// El marco de la Tienda ya está, pero su app todavía no: mirar otra vez en un momento.
    Early,
    Program(Front),
}
pub(crate) fn look(names: &mut Names) -> Look {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() || IsIconic(window).as_bool() || SHELL.contains(&class(window).as_str()) { return Look::Nothing; }
        let inner = content(window);
        if inner == window && class(window) == FRAME { return Look::Early; }
        let mut pid = 0;
        GetWindowThreadProcessId(inner, Some(&mut pid));
        if pid == std::process::id() { return Look::Own; }
        match names.program(pid) {
            Some(program) => Look::Program(Front { program, pid, window: window.0 as isize, monitor: monitor_of(window.0 as isize) }),
            None => Look::Nothing,
        }
    }
}

/// Deja una entrada escrita por el usuario lista para guardar: sin comillas, y sin ".exe" si es solo un nombre.
pub fn clean_entry(entry: &str) -> Option<String> {
    let e = entry.trim().trim_matches('"').trim().replace('/', "\\");
    let e = if e.contains('\\') { e.trim_end_matches('\\') } else { crate::programs::stem(&e) };
    (!e.is_empty()).then(|| e.to_string())
}
/// ¿Está en la lista? Cada entrada es un nombre ("Zoom"), un programa ("C:\Juegos\juego.exe") o una carpeta entera.
pub fn in_list(list: &[String], program: &Program) -> bool {
    if list.is_empty() { return false; }
    let (exe, path) = (program.exe.to_lowercase(), program.path.to_lowercase());
    list.iter().filter_map(|e| clean_entry(e)).any(|e| {
        let e = e.to_lowercase();
        if e.contains('\\') || e.ends_with(':') { path.strip_prefix(&e).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\')) } else { e == exe }
    })
}

/// Trae una ventana al frente. Solo tras un clic del usuario: Windows no lo permite de otro modo.
pub fn bring(window: isize) -> bool {
    let window = hwnd(window);
    unsafe {
        // Sin esperar: la otra app puede estar colgada.
        if IsIconic(window).as_bool() { let _ = ShowWindowAsync(window, SW_RESTORE); }
        SetForegroundWindow(window).as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program(path: &str) -> Program { Program { name: String::new(), exe: crate::programs::stem(path).into(), path: path.into() } }
    fn hit(entry: &str, path: &str) -> bool { in_list(&[entry.into()], &program(path)) }

    #[test]
    fn listas_por_nombre_ruta_y_carpeta() {
        let zoom = r"C:\Users\a\AppData\Zoom\bin\Zoom.exe";
        assert!(hit("zoom", zoom) && hit("ZOOM.EXE", zoom) && hit("  Zoom ", zoom));
        assert!(!hit("zoo", zoom) && !hit("bin", zoom));
        assert!(hit(zoom, zoom) && hit("\"c:/users/A/appdata/zoom/BIN/zoom.exe\"", zoom));
        assert!(hit(r"C:\Users\a\AppData\Zoom", zoom) && hit(r"C:\Users\a\AppData\Zoom\", zoom));
        assert!(!hit(r"C:\Users\a\AppData\Zo", zoom), "media carpeta no es la carpeta");
        assert!(hit(r"C:\", zoom) && hit("c:", zoom) && !hit(r"D:\", zoom));
        assert!(hit(r"D:\Juegos\Ñandú", r"d:\juegos\ñandú\x.exe"));
    }
    #[test]
    fn entradas_vacias_no_ocultan_todo() {
        for e in ["", "  ", "\"\"", ".exe", "\\", "/"] {
            assert!(!hit(e, r"C:\a\b.exe"), "{e:?}");
            assert_eq!(clean_entry(e), None, "{e:?}");
        }
        assert!(!in_list(&[], &program("a.exe")));
        // Sin permiso para leer la ruta, solo vale el nombre.
        let hidden = Program { name: "Juego".into(), exe: "juego".into(), path: String::new() };
        assert!(in_list(&["juego".into()], &hidden) && !in_list(&[r"C:\juegos".into()], &hidden));
    }
    #[test]
    fn hay_un_monitor_bajo_el_raton() {
        let m = monitor_under_mouse().unwrap();
        assert!(m.w > 0 && m.h > 0 && m.id != 0);
    }
}
