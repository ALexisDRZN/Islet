//! Ventana de prueba propia, sin foco y en una esquina: lo único que las pruebas capturan.
use crate::{record::now, Zone};
use std::{sync::{atomic::{AtomicBool, AtomicI64, Ordering::Relaxed}, mpsc::channel}, thread::JoinHandle};
use windows::{core::w, Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::*, WindowsAndMessaging::*}}};

pub const COLORS: [u32; 5] = [0xE03020, 0x20C040, 0x3050E0, 0xFFFFFF, 0x808080];
/// Cada segundo del reloj de Windows, los primeros 200 ms hay destello.
pub fn flash() -> bool {
    now() % 10_000_000 < 2_000_000
}
// Empieza encendido: si la ventana se abre a medio destello, ese no cuenta.
static LIT: AtomicBool = AtomicBool::new(true);
static LATEST: AtomicI64 = AtomicI64::new(0);
/// Lo más que tardó la ventana en pintar un destello, en segundos: con la PC cargada, el reloj de Windows la atrasa.
pub fn paint_delay() -> f64 {
    LATEST.load(Relaxed) as f64 / 1e7
}
fn lit() -> bool {
    let on = flash();
    if on && !LIT.swap(on, Relaxed) {
        LATEST.fetch_max(now() % 10_000_000, Relaxed);
    } else {
        LIT.store(on, Relaxed);
    }
    on
}

pub struct TestWindow {
    pub hwnd: isize,
    thread: Option<JoinHandle<()>>,
}
unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_TIMER => {
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            let fill = |x: i32, y: i32, w: i32, h: i32, c: u32| {
                let b = CreateSolidBrush(COLORREF((c & 0xFF) << 16 | c & 0xFF00 | c >> 16));
                FillRect(dc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, b);
                let _ = DeleteObject(b.into());
            };
            // Arriba, colores fijos de 60 px; en medio, el destello; abajo, una barra que avanza.
            for (i, c) in COLORS.iter().enumerate() {
                fill(i as i32 * 60, 0, 60, 60, *c);
            }
            fill(COLORS.len() as i32 * 60, 0, r.right, 60, 0x101010);
            fill(0, 60, r.right, 100, if lit() { 0xFFFFFF } else { 0 });
            let at = (now() / 50_000 % r.right as i64) as i32;
            fill(0, 160, at, r.bottom, 0x203040);
            fill(at, 160, 40, r.bottom, 0xF0A020);
            fill(at + 40, 160, r.right, r.bottom, 0x203040);
            let _ = EndPaint(h, &ps);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, wp, l),
    }
    LRESULT(0)
}
impl TestWindow {
    pub fn open(w: i32, h: i32) -> Self {
        let (tx, rx) = channel();
        let thread = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(None).unwrap().into();
            RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: module, lpszClassName: w!("IsletCapturaPrueba"), ..Default::default() });
            let area = corner(w, h);
            let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("IsletCapturaPrueba"), w!("Prueba"), WS_POPUP, area.x, area.y, w, h, None, None, Some(module), None).unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(Some(hwnd), 1, 15, None);
            tx.send(hwnd.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        });
        let hwnd = rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        Self { hwnd, thread: Some(thread) }
    }
    pub fn close(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl Drop for TestWindow {
    fn drop(&mut self) {
        self.close();
    }
}
/// Esquina inferior derecha del monitor principal.
pub fn corner(w: i32, h: i32) -> Zone {
    let s = crate::os::screens();
    let work = s.iter().find(|s| s.zone.contains((0, 0))).unwrap_or(&s[0]).work;
    Zone::new(work.right() - w - 8, work.bottom() - h - 8, w, h)
}

pub fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("islet-capture-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
