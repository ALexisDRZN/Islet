//! Lo que se le pregunta a Windows sobre el escritorio: monitores, qué tapa a los widgets y a qué altura van.
//!
//! Las ventanas nunca se hacen hijas ni propiedad de las del Explorador: eso une las colas de mensajes de los dos programas y un
//! tropiezo de uno congela al otro. En su lugar van justo encima del escritorio y, si "Mostrar escritorio" lo sube, suben con él.
use crate::grid::{Px, Screen};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::{Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS}, Gdi::*};
use windows::Win32::UI::{HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI}, WindowsAndMessaging::*};

fn px(r: RECT) -> Px {
    Px::new(r.left, r.top, r.right, r.bottom)
}
fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

/// Los monitores encendidos, el principal primero.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        // SAFETY: `l` es el vector de quien llama, vivo durante la enumeración.
        let out = unsafe { &mut *(l.0 as *mut Vec<Screen>) };
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        unsafe {
            if !GetMonitorInfoW(m, (&raw mut i).cast()).as_bool() {
                return BOOL(1);
            }
            let (mut dpi, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            // La ruta del aparato sobrevive a reinicios y a cambiar de orden; "\\.\DISPLAY1", no.
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            const INTERFACE_NAME: u32 = 1;
            let named = EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, INTERFACE_NAME).as_bool() && d.DeviceID[0] != 0;
            let key = if named { text(&d.DeviceID) } else { text(&i.szDevice) };
            out.push(Screen { key, full: px(i.monitorInfo.rcMonitor), work: px(i.monitorInfo.rcWork), scale: dpi as f32 / 96.0, primary: i.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 });
        }
        BOOL(1)
    }
    let mut v: Vec<Screen> = Vec::new();
    // SAFETY: la enumeración termina antes de volver.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut v as isize)) };
    v.sort_by_key(|s| (!s.primary, s.full.l, s.full.t));
    v
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 32];
    // SAFETY: consulta simple.
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
/// La ventana que lleva los iconos: Progman o, según el fondo, un WorkerW.
pub fn host() -> Option<HWND> {
    // SAFETY: consultas; si Explorer se está reiniciando no encuentra nada.
    unsafe {
        let shell = GetShellWindow();
        if FindWindowExW(Some(shell), None, w!("SHELLDLL_DefView"), None).is_ok() {
            return Some(shell);
        }
        let mut last = None;
        for _ in 0..32 {
            let h = FindWindowExW(None, last, w!("WorkerW"), None).ok()?;
            if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok() {
                return Some(h);
            }
            last = Some(h);
        }
        None
    }
}
/// ¿El escritorio está por encima de `mark`? Pasa con Win+D: Windows lo sube sobre todas las ventanas normales.
pub fn raised(mark: HWND) -> bool {
    let Some(host) = host() else { return false };
    let mut h = host;
    for _ in 0..5000 {
        // SAFETY: recorrer el orden de ventanas; si una desaparece, se acaba el recorrido.
        match unsafe { GetWindow(h, GW_HWNDNEXT) } {
            Ok(n) if n == mark => return true,
            Ok(n) => h = n,
            Err(_) => return false,
        }
    }
    false
}
const STAY: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);
fn topmost(h: HWND) -> bool {
    // SAFETY: consulta simple.
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}
/// Justo encima del escritorio, debajo de todo lo demás.
pub fn sink(h: HWND) {
    // SAFETY: solo se mueve una ventana propia.
    unsafe {
        if topmost(h) {
            let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, STAY);
        }
        let above = host().and_then(|d| GetWindow(d, GW_HWNDPREV).ok());
        let after = match above {
            Some(a) if a == h => return,
            // Ponerse detrás de una ventana siempre visible la volvería siempre visible.
            Some(a) if topmost(a) => HWND_NOTOPMOST,
            Some(a) => a,
            None => HWND_BOTTOM,
        };
        let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, STAY);
    }
}
pub fn lift(h: HWND) {
    // SAFETY: igual que arriba.
    let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, STAY) };
}

struct Scan<'a> {
    mine: &'a [HWND],
    out: Vec<Px>,
}
/// Rectángulos opacos por encima de los widgets. No lee títulos ni contenido.
pub fn above(mine: &[HWND]) -> Vec<Px> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` es el `Scan` de quien llama; lo demás son consultas.
        let s = unsafe { &mut *(l.0 as *mut Scan) };
        if s.mine.contains(&h) {
            // El orden va de arriba a abajo: lo que sigue queda debajo.
            return BOOL(0);
        }
        if let Some(r) = unsafe { solid(h) } {
            s.out.push(r);
        }
        BOOL(1)
    }
    let mut s = Scan { mine, out: Vec::new() };
    // SAFETY: la enumeración termina antes de volver.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut s as isize)) };
    s.out
}
unsafe fn solid(h: HWND) -> Option<Px> {
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return None;
    }
    let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
    if ex.contains(WS_EX_TRANSPARENT) || ex.contains(WS_EX_NOREDIRECTIONBITMAP) && ex.contains(WS_EX_TOOLWINDOW) {
        return None;
    }
    if ex.contains(WS_EX_LAYERED) {
        let (mut key, mut alpha, mut how) = (COLORREF(0), 0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        GetLayeredWindowAttributes(h, Some(&mut key), Some(&mut alpha), Some(&mut how)).ok()?;
        if how.contains(LWA_COLORKEY) || how.contains(LWA_ALPHA) && alpha < 255 {
            return None;
        }
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
    if cloaked != 0 || ["Progman", "WorkerW"].contains(&class(h).as_str()) {
        return None;
    }
    let mut r = RECT::default();
    // Con una forma propia no se sabe qué tapa.
    if GetWindowRgnBox(h, &mut r) == COMPLEXREGION {
        return None;
    }
    // Sin los bordes invisibles de Windows.
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
        GetWindowRect(h, &mut r).ok()?;
    }
    Some(px(r)).filter(|r| r.w() > 0 && r.h() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hay_pantallas_y_escritorio() {
        let s = screens();
        assert!(!s.is_empty() && s[0].primary && s.iter().all(|s| !s.key.is_empty() && s.full.w() > 0 && s.scale >= 1.0));
        above(&[]);
        assert!(!raised(HWND::default()));
    }
}
