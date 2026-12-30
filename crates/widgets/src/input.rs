//! Lo que llega de Windows a las ventanas de este hilo. El procedimiento solo encola: Windows puede volver a entrar en medio de
//! casi cualquier llamada, y así nadie encuentra el estado a medio cambiar.
use std::{cell::{Cell, RefCell}, collections::VecDeque};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ValidateRect};
use windows::Win32::System::{Power::{POWERBROADCAST_SETTING}, SystemServices::GUID_CONSOLE_DISPLAY_STATE};
use windows::Win32::UI::{Accessibility::HWINEVENTHOOK, Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
/// Hay correo de otros hilos.
pub const WM_WAKE: u32 = WM_APP + 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Posición en la ventana y en la pantalla, en píxeles.
    Move((i32, i32), (i32, i32)),
    Leave,
    /// `true`: ampliar la selección (mayúsculas).
    Down((i32, i32), (i32, i32), bool),
    Up((i32, i32)),
    Cancel,
    Right,
    Wheel(f32),
    /// Tecla, mayúsculas, control.
    Key(u16, bool, bool),
    Text(String),
    /// Otra ventana tomó el foco.
    Blur,
    Paint,
    Locked(bool),
    Asleep(bool),
    /// Cambió la hora del equipo o volvió de la suspensión.
    Clock,
    /// Monitores, escala o área de trabajo.
    Screens,
    Wallpaper,
    /// Explorer se reinició.
    Taskbar,
    /// Otra ventana pasó al frente, se movió o se minimizó.
    Front,
}
thread_local! {
    static QUEUE: RefCell<VecDeque<(HWND, Event)>> = const { RefCell::new(VecDeque::new()) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static HIGH: Cell<u16> = const { Cell::new(0) };
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
    /// El puntero está sobre un texto que se puede escribir.
    pub static IBEAM: Cell<bool> = const { Cell::new(false) };
    /// Este hilo está cambiando el orden de sus ventanas. Fuera de eso, nadie las sube: ni un clic ni el foco.
    pub static ORDERING: Cell<bool> = const { Cell::new(false) };
}
fn post(h: HWND, e: Event) {
    QUEUE.with(|q| q.borrow_mut().push_back((h, e)));
}
pub fn next() -> Option<(HWND, Event)> {
    QUEUE.with(|q| q.borrow_mut().pop_front())
}
pub fn watch_taskbar() {
    // SAFETY: registro de un mensaje con nombre.
    TASKBAR.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
}
pub unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, _: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        post(HWND::default(), Event::Front);
    }
}
/// Los caracteres fuera del plano básico llegan en dos mensajes.
fn typed(c: u16) -> Option<String> {
    let high = HIGH.replace(0);
    if (0xD800..0xDC00).contains(&c) {
        HIGH.set(c);
        return None;
    }
    let s = if (0xDC00..0xE000).contains(&c) { String::from_utf16(&[high, c]).ok()? } else { String::from_utf16(&[c]).ok()? };
    (!s.chars().any(char::is_control)).then_some(s)
}
fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: consulta simple.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let screen = || {
        let mut p = POINT { x: at.0, y: at.1 };
        let _ = ClientToScreen(h, &mut p);
        (p.x, p.y)
    };
    match m {
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            post(h, Event::Move(at, screen()));
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            post(h, Event::Leave);
        }
        WM_LBUTTONDOWN => {
            SetCapture(h);
            post(h, Event::Down(at, screen(), held(VK_SHIFT)));
        }
        WM_LBUTTONUP => {
            post(h, Event::Up(at));
            let _ = ReleaseCapture();
        }
        // Llega también tras cada `ReleaseCapture`: para entonces ya no hay nada que cancelar.
        WM_CAPTURECHANGED => post(h, Event::Cancel),
        WM_RBUTTONUP => post(h, Event::Right),
        WM_MOUSEWHEEL => post(h, Event::Wheel((w.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32)),
        WM_KEYDOWN => post(h, Event::Key(w.0 as u16, held(VK_SHIFT), held(VK_CONTROL))),
        WM_CHAR => {
            if let Some(s) = typed(w.0 as u16) {
                post(h, Event::Text(s));
            }
        }
        WM_ACTIVATE => {
            if w.0 as u32 & 0xFFFF == WA_INACTIVE {
                post(h, Event::Blur);
            }
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if let Ok(c) = LoadCursorW(None, if IBEAM.get() { IDC_IBEAM } else { IDC_ARROW }) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        WM_WINDOWPOSCHANGING => {
            if !ORDERING.get() {
                // SAFETY: Windows entrega aquí un WINDOWPOS que se puede modificar.
                let p = &mut *(l.0 as *mut WINDOWPOS);
                p.flags |= SWP_NOZORDER;
            }
        }
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            post(h, Event::Paint);
        }
        WM_ERASEBKGND => return LRESULT(1),
        // Nadie de fuera cierra un widget; el hilo destruye sus ventanas al terminar.
        WM_CLOSE => {}
        WM_DISPLAYCHANGE => post(h, Event::Screens),
        WM_SETTINGCHANGE => {
            post(h, Event::Screens);
            if w.0 as u32 == SPI_SETDESKWALLPAPER.0 {
                post(h, Event::Wallpaper);
            }
        }
        WM_TIMECHANGE => post(h, Event::Clock),
        WM_POWERBROADCAST => {
            match w.0 as u32 {
                PBT_POWERSETTINGCHANGE if l.0 != 0 => {
                    let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                    if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                        post(h, Event::Asleep(s.Data[0] == 0));
                    }
                }
                PBT_APMRESUMEAUTOMATIC => post(h, Event::Clock),
                _ => {}
            }
            return LRESULT(1);
        }
        WM_WTSSESSION_CHANGE => match w.0 as u32 {
            WTS_SESSION_LOCK => post(h, Event::Locked(true)),
            WTS_SESSION_UNLOCK => post(h, Event::Locked(false)),
            _ => {}
        },
        WM_WAKE => {}
        m if m == TASKBAR.get() && m != 0 => post(h, Event::Taskbar),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letras_en_dos_partes() {
        let v: Vec<u16> = "ñ😀".encode_utf16().collect();
        assert_eq!(v.iter().filter_map(|c| typed(*c)).collect::<Vec<_>>(), ["ñ", "😀"]);
        assert_eq!((typed(8), typed(13), typed(0xDC00)), (None, None, None));
    }
}
