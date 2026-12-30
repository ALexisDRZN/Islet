//! Pedazos sueltos de Windows: consola, inicio automático, bandeja, pantalla completa, portapapeles de texto.
use std::cell::Cell;
use crate::{front, place::Area};
use islet_core::{Chord, Pixels};
use std::{os::windows::ffi::{OsStrExt, OsStringExt}, path::{Path, PathBuf}, sync::Arc};
use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, DISPLAY_DEVICEW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::{Console::*, DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Ole::CF_UNICODETEXT, Registry::*, Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION}};
use windows::Win32::UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*};

/// Programa sin consola propia: usa la de quien lo llamó para que los errores se vean.
pub fn attach_console() {
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // Si ya estaba redirigido a un archivo o tubería, se respeta.
            if GetStdHandle(id).is_ok_and(|h| !h.is_invalid() && !h.0.is_null()) {
                continue;
            }
            if let Ok(h) = CreateFileW(w!("CONOUT$"), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) {
                let _ = SetStdHandle(id, h);
            }
        }
    }
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Donde el Administrador de tareas y Configuración anotan lo que el usuario deshabilitó, sin quitarlo de `RUN`.
const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Islet");

/// ¿Arrancará de verdad con Windows?
pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok() && !vetoed()
}
fn vetoed() -> bool {
    let (mut b, mut n) = ([0u8; 32], 32u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, APPROVED, NAME, RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    r.is_ok() && disabled(&b[..(n as usize).min(b.len())])
}
/// Primer byte par: habilitado; impar: deshabilitado.
fn disabled(mark: &[u8]) -> bool {
    mark.first().is_some_and(|b| b & 1 == 1)
}
/// Solo toca el valor propio en HKCU. Se llama únicamente cuando el usuario mueve el interruptor.
pub fn set_autostart(on: bool) -> Result<()> {
    unsafe {
        if !on {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME).ok();
        }
        let exe = std::env::current_exe().map_err(|_| Error::from(E_FAIL))?;
        let mut v = vec![b'"' as u16];
        v.extend(exe.as_os_str().encode_wide());
        v.extend([b'"' as u16, 0]);
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32).ok()?;
        // Lo está encendiendo el propio usuario: la marca de deshabilitado que haya quedado ya no vale.
        if vetoed() {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME).ok();
        }
        Ok(())
    }
}

/// Animaciones apagadas en Accesibilidad.
pub fn reduce_motion() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    !on.as_bool()
}

/// Un monitor, en píxeles físicos.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// El mismo aunque cambien la resolución, el orden o el número que le da Windows.
    pub id: String,
    pub handle: isize,
    pub full: RECT,
    /// Sin la barra de tareas: si está arriba, la isla va debajo de ella.
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
}
impl Screen {
    /// `scale`: píxeles físicos por cada uno lógico.
    pub fn area(&self, scale: f32) -> Area {
        let n = |v: i32| v as f32 / scale;
        Area { w: n(self.work.right - self.work.left), h: n(self.work.bottom - self.work.top), mid: n((self.full.left + self.full.right) / 2 - self.work.left) }
    }
}
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> windows::core::BOOL {
        (*(list.0 as *mut Vec<HMONITOR>)).push(m);
        true.into()
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut list as isize));
    }
    list.into_iter().filter_map(describe).collect()
}
fn describe(m: HMONITOR) -> Option<Screen> {
    const INTERFACE_NAME: u32 = 1;
    const PRIMARY: u32 = 1;
    let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
    unsafe {
        let mut i = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
        if !GetMonitorInfoW(m, (&raw mut i).cast()).as_bool() {
            return None;
        }
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        let named = EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, INTERFACE_NAME).as_bool();
        let id = Some(text(&d.DeviceID)).filter(|s| named && !s.is_empty()).unwrap_or_else(|| text(&i.szDevice));
        Some(Screen { id, handle: m.0 as isize, full: i.monitorInfo.rcMonitor, work: i.monitorInfo.rcWork, dpi: x.max(48), primary: i.monitorInfo.dwFlags & PRIMARY != 0 })
    }
}
/// El monitor donde está ese punto, o el más cercano.
pub fn monitor_at(x: i32, y: i32) -> isize {
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }.0 as isize
}

thread_local! {
    static PRETEND: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}
/// Para las pruebas en vivo: un puntero inventado, sin mover el de verdad.
pub fn pretend_cursor(p: Option<(i32, i32)>) {
    PRETEND.set(p);
}
/// None con el escritorio seguro delante.
pub fn cursor() -> Option<(i32, i32)> {
    if let Some(p) = PRETEND.get() {
        return Some(p);
    }
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
}
/// A qué velocidad venía el puntero, en píxeles por segundo. Windows guarda sus últimos movimientos: no hace falta espiarlo.
pub fn pointer_speed() -> f32 {
    let Some((x, y)) = cursor() else { return 0.0 };
    let mut b = [MOUSEMOVEPOINT::default(); 32];
    let now = MOUSEMOVEPOINT { x: x & 0xFFFF, y: y & 0xFFFF, ..Default::default() };
    let n = unsafe { GetMouseMovePointsEx(size_of::<MOUSEMOVEPOINT>() as u32, &now, &mut b, GMMP_USE_DISPLAY_POINTS) };
    // Las coordenadas de un monitor a la izquierda llegan como números de 16 bits sin signo.
    let signed = |v: i32| if v >= 0x8000 { v - 0x10000 } else { v };
    let points: Vec<_> = b[..n.clamp(0, 32) as usize].iter().map(|p| (signed(p.x), signed(p.y), p.time)).collect();
    front::speed(&points)
}
/// ¿Hay debajo una ventana de otro programa a la que pueda ir ese clic?
pub fn app_under(own: HWND, x: i32, y: i32) -> bool {
    let (h, mut r) = (unsafe { GetForegroundWindow() }, RECT::default());
    is_app(h, own) && unsafe { GetWindowRect(h, &mut r) }.is_ok() && (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut name) } as usize;
    String::from_utf16_lossy(&name[..n.min(64)])
}
/// Piezas del propio Windows que pasan al frente sin que el usuario haya cambiado de programa.
fn shell_piece(class: &str) -> bool {
    // Barra de tareas (también la de otros monitores) y los iconos ocultos de la bandeja.
    const BAR: [&str; 5] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "NotifyIconOverflowWindow", "TopLevelWindowForOverflowXamlIsland", "SystemTray_Main"];
    BAR.contains(&class) || overlay(class)
}
/// Escritorio, vista de tareas y cambio de ventanas cubren todo sin ser "pantalla completa".
fn overlay(class: &str) -> bool {
    ["WorkerW", "Progman", "XamlExplorerHostIslandWindow", "MultitaskingViewFrame", "ForegroundStaging"].contains(&class)
}
/// ¿Es la ventana de un programa a la que tiene sentido devolverle el teclado?
pub fn is_app(h: HWND, own: HWND) -> bool {
    !h.is_invalid() && h != own && unsafe { IsWindowVisible(h) }.as_bool() && !shell_piece(&class(h))
}
/// Le da el teclado a `h`, o al escritorio si ya no está a la vista.
pub fn give_focus(h: Option<HWND>) {
    unsafe {
        let ready = |h: &HWND| IsWindow(Some(*h)).as_bool() && IsWindowVisible(*h).as_bool() && !IsIconic(*h).as_bool();
        let _ = SetForegroundWindow(h.filter(ready).unwrap_or_else(|| GetShellWindow()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Front {
    /// Tapa el monitor de la isla.
    Covers,
    /// Está en él sin taparlo.
    Window,
    /// Otro monitor, el escritorio o nada: no dice qué hay en el de la isla.
    Elsewhere,
}
fn hides(front: Front, last_still_covers: bool) -> bool {
    match front {
        Front::Covers => true,
        Front::Window => false,
        Front::Elsewhere => last_still_covers,
    }
}
/// ¿Hay algo a pantalla completa en el monitor `on`? `last`: la ventana que lo tapaba, que sigue contando mientras lo
/// tape aunque el usuario se haya ido a otro monitor.
pub fn fullscreen(own: HWND, on: &Screen, last: &mut Option<HWND>) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        let front = if h == own {
            Front::Window
        } else if h.is_invalid() || !IsWindowVisible(h).as_bool() || shell_piece(&class(h)) || MonitorFromWindow(h, MONITOR_DEFAULTTONULL).0 as isize != on.handle {
            Front::Elsewhere
        } else if fills(h, on) {
            Front::Covers
        } else {
            Front::Window
        };
        if front == Front::Covers {
            *last = Some(h);
        }
        let hide = hides(front, last.is_some_and(|h| IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && fills(h, on)));
        if !hide {
            *last = None;
        }
        hide
    }
}
/// ¿Tapa por completo el monitor? Una maximizada normal no: deja ver su barra de título.
fn fills(h: HWND, on: &Screen) -> bool {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let maximized = IsZoomed(h).as_bool() && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        covers(&r, &on.full) && !maximized
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ahead {
    /// Un programa en el monitor de la isla.
    App(HWND),
    /// La isla misma, la barra de tareas u otro monitor: lo de antes sigue valiendo.
    Same,
    /// El escritorio.
    Nothing,
}
pub fn ahead(own: HWND, on: &Screen) -> Ahead {
    let h = unsafe { GetForegroundWindow() };
    if h == own || h.is_invalid() {
        return Ahead::Same;
    }
    let c = class(h);
    if overlay(&c) {
        Ahead::Nothing
    } else if shell_piece(&c) || unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONULL) }.0 as isize != on.handle {
        Ahead::Same
    } else {
        Ahead::App(h)
    }
}
pub fn process(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
/// Ruta del programa. None si Windows no la da (algunos protegidos).
pub fn program(pid: u32) -> Option<PathBuf> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok().map(|_| std::ffi::OsString::from_wide(&b[..n as usize]).into())
    }
}

fn covers(r: &RECT, m: &RECT) -> bool {
    r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}

/// Otro programa puede tenerlo abierto un instante.
fn open_clipboard(h: HWND) -> Result<()> {
    let mut tries = 0;
    loop {
        match unsafe { OpenClipboard(Some(h)) } {
            Err(_) if tries < 6 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}
pub fn clipboard_text(h: HWND) -> Option<String> {
    unsafe {
        open_clipboard(h).ok()?;
        let s = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|d| {
            let g = HGLOBAL(d.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let max = (GlobalSize(g) / 2).min(4000);
            let v = std::slice::from_raw_parts(p, max);
            let s = String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(max)]);
            let _ = GlobalUnlock(g);
            Some(s)
        });
        let _ = CloseClipboard();
        s
    }
}
pub fn set_clipboard_text(h: HWND, s: &str) -> Result<()> {
    unsafe {
        open_clipboard(h)?;
        let r = (|| {
            EmptyClipboard()?;
            let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
            let g = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2)?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
            let _ = GlobalUnlock(g);
            // Si se acepta, la memoria ya es de Windows.
            if let Err(e) = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))) {
                let _ = GlobalFree(Some(g));
                return Err(e);
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    }
}

pub fn launch(target: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
}
pub fn open_folder(p: &Path) {
    let _ = std::fs::create_dir_all(p);
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(p.as_os_str()), None, None, SW_SHOWNORMAL) };
}

/// Para qué se abre el diálogo de elegir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    Convert,
    /// Ocultarse ante un programa, o ante todos los de una carpeta.
    HideApp,
    HideFolder,
    Favorite,
    /// Dónde guardar capturas y videos.
    Images,
    Videos,
    /// La música propia.
    Music,
    /// Archivos .ics.
    Calendar,
}
/// Diálogo de Windows. Modal: vuelve al aceptar o cancelar.
pub fn pick_files(h: HWND, what: Choose) -> Vec<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    let (title, ok) = match what {
        Choose::Convert => (w!("Elige lo que quieres convertir"), w!("Convertir")),
        Choose::HideApp => (w!("Elige un programa ante el que ocultarse"), w!("Elegir")),
        Choose::HideFolder => (w!("Elige la carpeta de esos programas"), w!("Elegir")),
        Choose::Favorite => (w!("Elige un programa o acceso directo"), w!("Añadir")),
        Choose::Images => (w!("Elige dónde guardar las capturas"), w!("Elegir")),
        Choose::Videos => (w!("Elige dónde guardar los videos"), w!("Elegir")),
        Choose::Music => (w!("Elige la carpeta de tu música"), w!("Elegir")),
        Choose::Calendar => (w!("Elige un calendario guardado en un archivo"), w!("Añadir")),
    };
    let ask = || -> Result<Vec<PathBuf>> {
        unsafe {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let kind = match what {
                Choose::Convert | Choose::Calendar => FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST,
                Choose::HideApp => FOS_FILEMUSTEXIST,
                Choose::HideFolder | Choose::Images | Choose::Videos | Choose::Music => FOS_PICKFOLDERS,
                // El propio acceso directo: lleva su icono y sus opciones.
                Choose::Favorite => FOS_FILEMUSTEXIST | FOS_NODEREFERENCELINKS,
            };
            // Sin dejar rastro de lo elegido en "Recientes".
            d.SetOptions(d.GetOptions()? | kind | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT)?;
            let filter = if what == Choose::Favorite { w!("*.exe;*.lnk") } else { w!("*.exe") };
            if matches!(what, Choose::HideApp | Choose::Favorite) {
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Programas"), pszSpec: filter }, COMDLG_FILTERSPEC { pszName: w!("Todos los archivos"), pszSpec: w!("*.*") }])?;
            }
            if what == Choose::Calendar {
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Calendarios"), pszSpec: w!("*.ics") }])?;
            }
            d.SetTitle(title)?;
            d.SetOkButtonLabel(ok)?;
            d.Show(Some(h))?;
            let list = d.GetResults()?;
            let mut v = Vec::new();
            for i in 0..list.GetCount()? {
                let name = list.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                v.push(std::ffi::OsString::from_wide(name.as_wide()).into());
                CoTaskMemFree(Some(name.0.cast()));
            }
            Ok(v)
        }
    };
    ask().unwrap_or_default()
}
/// Iconos de los favoritos, leídos fuera del hilo de la interfaz: uno en una unidad de red puede tardar.
pub fn load_icons(paths: Vec<PathBuf>, done: impl FnOnce(Vec<(PathBuf, Option<Arc<Pixels>>)>) + Send + 'static) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let _ = std::thread::Builder::new().name("islet-iconos".into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        done(paths.into_iter().map(|p| (islet_system::shell_icon(&p, 64).map(Arc::new), p)).map(|(i, p)| (p, i)).collect());
        if com {
            CoUninitialize();
        }
    });
}

// --- Atajos ---

/// false: otro programa ya tiene esa combinación.
pub fn register_key(h: HWND, id: i32, c: Chord) -> bool {
    let mut m = MOD_NOREPEAT;
    for (on, k) in [(c.ctrl, MOD_CONTROL), (c.alt, MOD_ALT), (c.shift, MOD_SHIFT)] {
        if on {
            m |= k;
        }
    }
    unsafe { RegisterHotKey(Some(h), id, m, c.key as u32) }.is_ok()
}
pub fn unregister_key(h: HWND, id: i32) {
    unsafe {
        let _ = UnregisterHotKey(Some(h), id);
    }
}
/// Lo que Ctrl + Alt + esa tecla (o sea, AltGr) escribe en el teclado de ahora.
pub fn altgr_char(c: Chord) -> Option<char> {
    if !(c.ctrl && c.alt) {
        return None;
    }
    let mut state = [0u8; 256];
    for (on, k) in [(true, VK_CONTROL), (true, VK_MENU), (c.shift, VK_SHIFT)] {
        state[k.0 as usize] = if on { 0x80 } else { 0 };
    }
    const LEAVE_STATE: u32 = 4;
    let mut b = [0u16; 8];
    let n = unsafe { ToUnicodeEx(c.key as u32, MapVirtualKeyW(c.key as u32, MAPVK_VK_TO_VSC), &state, &mut b, LEAVE_STATE, Some(GetKeyboardLayout(0))) };
    // Negativo: una tecla muerta, como un acento.
    let first = char::decode_utf16(b[..n.unsigned_abs().min(8) as usize].iter().copied()).next()?.ok()?;
    (!first.is_control() && first != ' ').then_some(first)
}

/// Que las capturas y grabaciones no la vean. false: Windows no quiso.
pub fn hide_from_capture(h: HWND, on: bool) -> bool {
    unsafe { SetWindowDisplayAffinity(h, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.is_ok()
}
pub fn hidden_from_capture(h: HWND) -> bool {
    let mut a = 0;
    unsafe { GetWindowDisplayAffinity(h, &mut a) }.is_ok() && a == WDA_EXCLUDEFROMCAPTURE.0
}

// --- Bandeja ---

pub const WM_TRAY: u32 = WM_APP + 2;
pub struct Tray {
    data: NOTIFYICONDATAW,
}
impl Tray {
    pub fn new(h: HWND, dpi: u32, tip: &str) -> Self {
        let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP, uCallbackMessage: WM_TRAY, ..Default::default() };
        unsafe {
            let n = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
            let own = GetModuleHandleW(None).ok().and_then(|m| LoadImageW(Some(m.into()), PCWSTR(1 as _), IMAGE_ICON, n, n, IMAGE_FLAGS(0)).ok());
            data.hIcon = own.map(|i| HICON(i.0)).or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default();
        }
        let mut t = Self { data };
        t.set_tip(tip);
        t.add();
        t
    }
    fn set_tip(&mut self, tip: &str) {
        let mut b = [0u16; 128];
        for (d, s) in b.iter_mut().zip(tip.encode_utf16().take(127)) {
            *d = s;
        }
        self.data.szTip = b;
    }
    pub fn tell(&mut self, tip: &str) {
        self.set_tip(tip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }
    /// También cuando el Explorador se reinicia y olvida los iconos.
    pub fn add(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.data);
            self.data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &self.data);
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Open,
    Tuck,
    Center,
    Lock,
    Autostart,
    Folder,
    Quit,
}
/// Lo que el menú enseña marcado o apagado.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    pub tucked: bool,
    pub moved: bool,
    pub locked: bool,
    pub autostart: bool,
}
/// Menú contextual. Modal: vuelve cuando se elige o se cierra. Se queda con el teclado; devolverlo toca a quien llama.
pub fn menu(h: HWND, k: Marks) -> Option<Pick> {
    let mark = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let line = (None, MF_SEPARATOR, w!(""));
    let items = [
        (Some(Pick::Open), MF_STRING, w!("Abrir")),
        (Some(Pick::Tuck), MF_STRING, if k.tucked { w!("Mostrar la isla") } else { w!("Esconder arriba") }),
        line,
        (Some(Pick::Center), if k.moved { MF_STRING } else { MF_GRAYED }, w!("Volver al centro")),
        (Some(Pick::Lock), mark(k.locked), w!("Fijar en su sitio")),
        line,
        (Some(Pick::Autostart), mark(k.autostart), w!("Iniciar con Windows")),
        (Some(Pick::Folder), MF_STRING, w!("Carpeta de datos")),
        line,
        (Some(Pick::Quit), MF_STRING, w!("Salir")),
    ];
    unsafe {
        let m = CreatePopupMenu().ok()?;
        for (i, (_, flags, text)) in items.iter().enumerate() {
            let _ = AppendMenuW(m, *flags, i + 1, *text);
        }
        let _ = SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Sin esto el menú no se cierra al hacer clic fuera.
        let _ = SetForegroundWindow(h);
        let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, None, h, None);
        let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        items.get((r.0 as usize).wrapping_sub(1)).and_then(|i| i.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cubrir_el_monitor() {
        let m = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(covers(&m, &m) && covers(&RECT { left: -8, top: -8, right: 1928, bottom: 1088 }, &m));
        assert!(!covers(&RECT { bottom: 1032, ..m }, &m));
    }
    #[test]
    fn pantalla_completa_en_otro_monitor() {
        assert!(hides(Front::Covers, false) && hides(Front::Elsewhere, true));
        assert!(!hides(Front::Elsewhere, false) && !hides(Front::Window, true));
        assert!(shell_piece("Shell_TrayWnd") && shell_piece("Progman") && !shell_piece("Notepad"));
    }
    #[test]
    fn inicio_deshabilitado_desde_windows() {
        assert!(disabled(&[3, 0, 0, 0]) && disabled(&[1]));
        assert!(!disabled(&[2, 0, 0, 0]) && !disabled(&[6]) && !disabled(&[]));
    }
    #[test]
    fn monitores() {
        let v = screens();
        assert_eq!(v.iter().filter(|s| s.primary).count(), 1);
        for s in &v {
            let a = s.area(s.dpi as f32 / 96.0);
            assert!(!s.id.is_empty() && s.dpi >= 96 && a.w > 0.0 && a.h > 0.0 && (0.0..=a.w).contains(&a.mid), "{a:?}");
            assert_eq!(monitor_at((s.full.left + s.full.right) / 2, (s.full.top + s.full.bottom) / 2), s.handle);
        }
    }
    #[test]
    fn ruta_de_un_programa() {
        assert_eq!(program(std::process::id()), std::env::current_exe().ok());
        assert_eq!(program(3), None);
    }
    #[test]
    fn altgr_solo_con_ctrl_y_alt() {
        let c = |s| Chord::parse(s).unwrap();
        assert_eq!((altgr_char(c("Alt+Q")), altgr_char(c("Ctrl+Alt+Space")), altgr_char(c("Ctrl+Alt+F9"))), (None, None, None));
    }
}
