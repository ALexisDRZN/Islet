//! `cargo run -p islet-web --example live -- carpeta [caso...]`: comprobación real con ventanas que se cierran solas.
//! Usa datos temporales dentro de `carpeta`, example.com y un servidor propio en 127.0.0.1.
use islet_core::Pixels;
use islet_web::{Browser, Options, Probe, ScreenRect, WebEvent};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    Graphics::{Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS}, Gdi::*},
    UI::{HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2}, Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC, VK_ESCAPE}, WindowsAndMessaging::*},
};

// Declarada aquí para no activar otra parte de `windows` en todo el proyecto solo por una prueba.
#[link(name = "user32")]
extern "system" {
    fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> windows::core::BOOL;
}
#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> windows::Win32::Foundation::HANDLE;
    fn Process32FirstW(snap: windows::Win32::Foundation::HANDLE, e: *mut ProcessEntry) -> windows::core::BOOL;
    fn Process32NextW(snap: windows::Win32::Foundation::HANDLE, e: *mut ProcessEntry) -> windows::core::BOOL;
}

type Log = Arc<Mutex<Vec<WebEvent>>>;
const ISLAND: ScreenRect = ScreenRect::new(865, 8, 1055, 44);

struct Case {
    web: Browser,
    log: Log,
}
impl Case {
    fn new(dir: &Path, edit: impl FnOnce(&mut Options)) -> Self {
        let mut o = Options { data_dir: dir.join("datos"), ..Options::default() };
        edit(&mut o);
        let log = Log::default();
        let l = log.clone();
        let web = Browser::start(o, Arc::new(move |e| l.lock().unwrap().push(e))).expect("arrancar");
        Self { web, log }
    }
    fn probe(&self) -> Probe {
        self.web.probe().expect("el hilo no contesta")
    }
    fn wait(&self, what: &str, limit: f32, ok: impl Fn(&Probe) -> bool) -> Probe {
        let t = Instant::now();
        loop {
            let p = self.probe();
            if ok(&p) {
                println!("  ok   {what} ({:.2} s)", t.elapsed().as_secs_f32());
                return p;
            }
            if t.elapsed().as_secs_f32() > limit {
                println!("  FALLA {what}: {p:?}");
                return p;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    fn saw(&self, e: WebEvent) {
        let ok = self.log.lock().unwrap().contains(&e);
        println!("  {} aviso {e:?}", if ok { "ok  " } else { "FALLA" });
    }
    /// Clic simulado con mensajes a nuestra propia ventana; no mueve el ratón. Coordenadas lógicas.
    fn click(&self, x: f32, y: f32) {
        let top = HWND(self.probe().hwnd as _);
        unsafe {
            let bar = FindWindowExW(Some(top), None, windows::core::w!("IsletWebBar"), None).expect("barra");
            let s = GetDpiForWindow(top) as f32 / 96.0;
            let l = LPARAM((((y * s) as isize) << 16) | (x * s) as isize);
            for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                let _ = PostMessageW(Some(bar), m, WPARAM(0), l);
            }
        }
    }
    fn child(&self, class: &str) -> HWND {
        struct Find(Vec<u16>, HWND);
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
            let f = &mut *(l.0 as *mut Find);
            let mut b = [0u16; 64];
            let n = GetClassNameW(h, &mut b).max(0) as usize;
            if b[..n] == f.0[..] {
                f.1 = h;
            }
            f.1.is_invalid().into()
        }
        let mut f = Find(class.encode_utf16().collect(), HWND::default());
        let _ = unsafe { EnumChildWindows(Some(HWND(self.probe().hwnd as _)), Some(each), LPARAM(&raw mut f as isize)) };
        f.1
    }
    fn type_address(&self, text: &str) {
        let e = self.child("Edit");
        unsafe {
            SendMessageW(e, WM_SETTEXT, None, Some(LPARAM(windows::core::HSTRING::from(text).as_ptr() as isize)));
            let _ = PostMessageW(Some(e), WM_KEYDOWN, WPARAM(0x0D), LPARAM(1));
        }
    }
    /// Clic y tecla dentro de la página, con mensajes a su ventana.
    fn click_page(&self, x: isize, y: isize) {
        let h = self.child("Chrome_RenderWidgetHostHWND");
        for (m, w) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
            let _ = unsafe { PostMessageW(Some(h), m, WPARAM(w), LPARAM(y << 16 | x)) };
        }
    }
    /// A la ventana que tiene el foco, como una tecla real.
    fn key_page(&self, vk: usize) {
        unsafe {
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            let _ = GetGUIThreadInfo(GetWindowThreadProcessId(HWND(self.probe().hwnd as _), None), &mut g);
            let mut b = [0u16; 64];
            let n = GetClassNameW(g.hwndFocus, &mut b).max(0) as usize;
            let class = String::from_utf16_lossy(&b[..n]);
            // Si el usuario pasó a otra ventana mientras corre la prueba, el fallo no es nuestro.
            let front = GetForegroundWindow() == HWND(self.probe().hwnd as _);
            check(&format!("el foco está en la página (ventana al frente: {front}, foco en {class:?})"), class.starts_with("Chrome_"));
            let scan = (MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as isize) << 16;
            let _ = PostMessageW(Some(g.hwndFocus), WM_KEYDOWN, WPARAM(vk), LPARAM(1 | scan));
            let _ = PostMessageW(Some(g.hwndFocus), WM_KEYUP, WPARAM(vk), LPARAM(0xC000_0001 | scan));
        }
    }
    fn key(&self, vk: u16) {
        let _ = unsafe { PostMessageW(Some(HWND(self.probe().hwnd as _)), WM_KEYDOWN, WPARAM(vk as usize), LPARAM(1)) };
    }
}
fn check(what: &str, ok: bool) {
    println!("  {} {what}", if ok { "ok  " } else { "FALLA" });
}

/// Imagen de nuestra ventana (nunca de la pantalla).
fn window_png(hwnd: isize, path: &Path) {
    let h = HWND(hwnd as _);
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).expect("rect");
        let (w, hh) = (r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -hh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib");
        let old = SelectObject(dc, bmp.into());
        let ok = PrintWindow(h, dc, 2).as_bool();
        let mut data = std::slice::from_raw_parts(bits as *const u8, (w * hh * 4) as usize).to_vec();
        data.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        islet_gfx::save_png(&Pixels { width: w as u32, height: hh as u32, data }, path).expect("png");
        check("imagen de la ventana", ok);
    }
}
/// Como se ve de verdad en pantalla. Detrás se pone un fondo propio para no capturar nada del usuario.
fn screen_png(hwnd: isize, path: &Path) {
    let h = HWND(hwnd as _);
    unsafe {
        let (mut r, mut seen) = (RECT::default(), RECT::default());
        GetWindowRect(h, &mut r).expect("rect");
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut seen).cast(), size_of::<RECT>() as u32).expect("marco");
        println!("  ventana {r:?}\n  visible {seen:?}");
        let m = 12;
        let (x, y, w, hh) = (r.left - m, r.top - m, r.right - r.left + 2 * m, r.bottom - r.top + 2 * m);
        let back = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, windows::core::w!("STATIC"), None, WS_POPUP, x, y, w, hh, None, None, None, None).expect("fondo");
        let _ = SetWindowPos(back, Some(h), x, y, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let dc = GetDC(Some(back));
        let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00C040C0));
        FillRect(dc, &RECT { left: 0, top: 0, right: w, bottom: hh }, brush);
        let _ = GdiFlush();
        std::thread::sleep(Duration::from_millis(120));
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -hh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib");
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w, hh, Some(screen), x, y, SRCCOPY).is_ok();
        let mut data = std::slice::from_raw_parts(bits as *const u8, (w * hh * 4) as usize).to_vec();
        data.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        SelectObject(mem, old);
        let _ = (DeleteObject(bmp.into()), DeleteDC(mem), DeleteObject(brush.into()));
        ReleaseDC(None, screen);
        ReleaseDC(Some(back), dc);
        let _ = DestroyWindow(back);
        islet_gfx::save_png(&Pixels { width: w as u32, height: hh as u32, data }, path).expect("png");
        check("imagen en pantalla", ok);
    }
}
fn gone(p: &Option<std::path::PathBuf>, limit: f32) -> bool {
    let t = Instant::now();
    while p.as_ref().is_some_and(|p| p.exists()) && t.elapsed().as_secs_f32() < limit {
        std::thread::sleep(Duration::from_millis(50));
    }
    p.as_ref().is_some_and(|p| !p.exists())
}

fn page(dir: &Path) {
    let c = Case::new(dir, |_| {});
    let idle = c.probe();
    check("sin WebView2 ni gráficos antes de usarla", !idle.has_page && !idle.drawing && idle.session.is_none());
    c.web.open(ISLAND, "example.com");
    let p = c.wait("example.com cargada", 5.0, |p| p.has_page && !p.loading && p.url == "https://example.com/");
    std::thread::sleep(Duration::from_millis(300));
    check("captura de la página", c.web.capture(&dir.join("pagina.png")));
    window_png(p.hwnd, &dir.join("ventana.png"));
    c.web.hide();
    c.wait("oculta y suspendida", 3.0, |p| !p.visible && p.suspended);
    c.web.show(ISLAND);
    c.wait("vuelve con la misma página", 2.0, |p| p.visible && !p.suspended && p.url == "https://example.com/");
    c.web.close();
    c.wait("cerrada", 2.0, |p| !p.visible && !p.has_page && !p.drawing);
    check("carpeta de sesión borrada", gone(&p.session, 15.0));
    for e in [WebEvent::Shown, WebEvent::Hidden, WebEvent::Closed] {
        c.saw(e);
    }
}
fn unload(dir: &Path) {
    let (port, _) = serve("<!doctype html><title>x</title>hola");
    let url = format!("http://127.0.0.1:{port}/");
    let c = Case::new(dir, |o| o.destroy_after = Duration::from_millis(900));
    c.web.open(ISLAND, url.clone());
    let p = c.wait("cargada", 5.0, |p| p.has_page && !p.loading);
    c.web.hide();
    c.wait("liberada al pasar el plazo", 3.0, |p| !p.has_page && !p.drawing && p.session.is_none());
    check("carpeta borrada", gone(&p.session, 15.0));
    c.saw(WebEvent::Unloaded);
    c.web.toggle(ISLAND);
    c.wait("al volver reabre la dirección", 5.0, |p| p.visible && p.has_page && !p.loading && p.url == url);
    c.web.set_offline(true);
    c.wait("sin internet la cierra", 2.0, |p| !p.visible && !p.has_page);
    c.web.open(ISLAND, "example.com");
    std::thread::sleep(Duration::from_millis(300));
    check("sin internet no abre", !c.probe().visible);
    c.saw(WebEvent::Offline);
}
fn missing(dir: &Path) {
    let c = Case::new(dir, |o| o.runtime_folder = Some(dir.join("no-existe")));
    c.web.open(ISLAND, "example.com");
    let p = c.wait("avisa que falta el Runtime", 3.0, |p| p.visible && !p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(300));
    window_png(p.hwnd, &dir.join("sin-runtime.png"));
    c.saw(WebEvent::Failed(islet_web::WebError::RuntimeMissing));
    c.key(VK_ESCAPE.0);
    c.wait("Esc la cierra", 1.0, |p| !p.visible);
}
fn empty(dir: &Path) {
    let c = Case::new(dir, |o| o.theme = islet_core::Theme::Paper);
    c.web.show(ISLAND);
    let p = c.wait("vacía, con el campo listo y sin iniciar WebView2", 2.0, |p| p.visible && p.editing && !p.has_page && p.session.is_none());
    std::thread::sleep(Duration::from_millis(300));
    window_png(p.hwnd, &dir.join("vacia.png"));
    screen_png(p.hwnd, &dir.join("pantalla.png"));
    c.web.open(ISLAND, "C:\\Windows\\win.ini");
    std::thread::sleep(Duration::from_millis(300));
    check("una ruta local no inicia nada", !c.probe().has_page && c.probe().session.is_none());
}

type Seen = Arc<Mutex<Vec<String>>>;
/// Servidor mínimo en 127.0.0.1; devuelve el puerto y la lista de rutas pedidas.
fn serve(html: &'static str) -> (u16, Seen) {
    let server = TcpListener::bind("127.0.0.1:0").expect("puerto");
    let port = server.local_addr().expect("puerto").port();
    let seen = Seen::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut s in server.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut b = [0; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let head = String::from_utf8_lossy(&b[..n]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let body = match &*path {
                    "/" => html,
                    "/entrar" => "<!doctype html><h1>Entrar</h1><script>opener.postMessage('dentro', '*'); setTimeout(close, 1200)</script>",
                    _ => "",
                };
                log.lock().unwrap().push(path.clone());
                if path == "/lento" {
                    return std::thread::sleep(Duration::from_secs(8));
                }
                if let Some(to) = path.strip_prefix("/salto?") {
                    let _ = write!(s, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                }
                if path.starts_with("/corto") {
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename={}.bin\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc", &path[1..]);
                    return;
                }
                if path == "/programa" {
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=prueba.exe\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc");
                    return;
                }
                if path == "/pdf" {
                    let pdf = pdf();
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{pdf}", pdf.len());
                    return;
                }
                if path == "/goteo" {
                    // Descarga que termina bien, en unos 2 s.
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=goteo.bin\r\nContent-Length: 200000\r\n\r\n");
                    for _ in 0..20 {
                        let _ = s.write_all(&[7; 10_000]);
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    return;
                }
                if path == "/archivo" {
                    // Promete más de lo que manda: la descarga queda en curso.
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=prueba.bin\r\nContent-Length: 1000000\r\n\r\n");
                    let _ = s.write_all(&[7; 5000]);
                    return std::thread::sleep(Duration::from_secs(8));
                }
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    (port, seen)
}

fn controls(dir: &Path) {
    let (port, seen) = serve(r#"<!doctype html><style>a{position:fixed;left:0;width:100%;height:40px;background:#cde}</style>
<a style="top:0" target=_blank href="/nueva">ventana nueva</a><a style="top:50px" href="mailto:a@example.com">correo</a>"#);
    let root = format!("http://127.0.0.1:{port}/");
    let count = |m: &str| seen.lock().unwrap().iter().filter(|p| *p == m).count();
    let c = Case::new(dir, |_| {});
    c.web.show(ISLAND);
    c.wait("campo listo", 2.0, |p| p.editing);
    c.type_address(&root);
    c.wait("escribir y Enter abre la dirección", 4.0, |p| p.url == root && !p.loading && p.has_page && !p.editing);
    std::thread::sleep(Duration::from_millis(250));
    c.click_page(60, 110);
    std::thread::sleep(Duration::from_millis(250));
    check("mailto: no cambia la página", c.probe().url == root);
    c.click_page(60, 20);
    let p = c.wait("target=_blank se abre en la misma vista", 2.0, |p| p.url.ends_with("/nueva") && p.can_go_back && !p.loading);
    c.click(21.0, 29.0);
    c.wait("botón atrás", 2.0, |p| p.url == root && !p.loading);
    let before = count("/");
    c.key_page(0x74);
    std::thread::sleep(Duration::from_millis(400));
    check("F5 dentro de la página recarga", count("/") > before);
    c.click(200.0, 29.0);
    c.wait("clic en la dirección la edita", 1.0, |p| p.editing);
    // Cambio de escala simulado a 200 %.
    unsafe {
        let r = RECT { left: 100, top: 40, right: 1000, bottom: 1000 };
        SendMessageW(HWND(p.hwnd as _), WM_DPICHANGED, Some(WPARAM(192 << 16 | 192)), Some(LPARAM(&raw const r as isize)));
    }
    std::thread::sleep(Duration::from_millis(250));
    window_png(p.hwnd, &dir.join("escala-200.png"));
    let cpu = cpu_ms();
    std::thread::sleep(Duration::from_millis(1000));
    println!("  procesador propio en 1 s de reposo: {} ms", cpu_ms() - cpu);
    let _ = unsafe { PostMessageW(Some(c.child("Edit")), WM_KEYDOWN, WPARAM(0x1B), LPARAM(1)) };
    c.wait("el primer Esc solo deja de escribir", 1.0, |p| p.visible && !p.editing);
    std::thread::sleep(Duration::from_millis(100));
    c.key_page(0x1B);
    c.wait("Esc dentro de la página cierra", 1.0, |p| !p.visible && !p.has_page);
}
fn media(dir: &Path) {
    let (port, _) = serve(r#"<!doctype html><style>*{position:fixed;left:0;width:100%;height:40px;margin:0}</style>
<button style="top:0" onclick="this.requestFullscreen()">completa</button><a style="top:50px" href="/archivo">archivo</a>"#);
    let down = dir.join("bajadas");
    std::fs::create_dir_all(&down).expect("carpeta");
    let c = Case::new(dir, |o| o.download_folder = Some(down.clone()));
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    hits(p.hwnd);
    std::thread::sleep(Duration::from_millis(250));
    c.click_page(60, 20);
    c.wait("pantalla completa dentro de la ventana", 1.5, |p| p.fullscreen);
    std::thread::sleep(Duration::from_millis(200));
    c.key_page(0x1B);
    c.wait("Esc sale de ella sin cerrar", 1.5, |p| !p.fullscreen && p.visible && p.has_page);
    std::thread::sleep(Duration::from_millis(200));
    c.click_page(60, 70);
    c.wait("descarga en curso", 1.5, |p| p.downloads == 1);
    c.web.close();
    c.wait("cerrar pregunta antes", 1.0, |p| p.prompt && p.visible);
    std::thread::sleep(Duration::from_millis(900));
    screen_png(p.hwnd, &dir.join("descarga.png"));
    c.web.set_offline(true);
    c.wait("sin internet cierra igual", 1.0, |p| !p.visible && !p.has_page);
    std::fs::remove_dir_all(&down).expect("limpiar");
}
/// Qué parte de la ventana arrastra o cambia el tamaño.
fn hits(hwnd: isize) {
    let h = HWND(hwnd as _);
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.expect("rect");
    let at = |x: i32, y: i32| unsafe { SendMessageW(h, WM_NCHITTEST, None, Some(LPARAM(((y as isize) << 16) | (x as u16 as isize)))) }.0 as u32;
    let mid = (r.left + r.right) / 2;
    check("arriba arrastra", at(mid, r.top + 9) == HTCAPTION);
    check("bordes cambian el tamaño", at(mid, r.top + 1) == HTTOP && at(r.left + 2, r.top + 300) == HTLEFT && at(r.right - 2, r.bottom - 2) == HTBOTTOMRIGHT && at(mid, r.bottom - 2) == HTBOTTOM);
}
fn cpu_ms() -> u64 {
    use windows::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.expect("tiempos");
    let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (n(&t[2]) + n(&t[3])) / 10_000
}
fn crash(dir: &Path) {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let (port, _) = serve("<!doctype html>hola");
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    // Es el proceso que abrió esta misma prueba para su carpeta temporal.
    unsafe { TerminateProcess(OpenProcess(PROCESS_TERMINATE, false, p.browser.expect("pid")).expect("abrir"), 1) }.expect("terminar");
    let q = c.wait("detecta el cierre inesperado", 2.0, |p| p.visible && !p.has_page && !p.loading);
    c.saw(WebEvent::Failed(islet_web::WebError::Crashed));
    std::thread::sleep(Duration::from_millis(200));
    window_png(q.hwnd, &dir.join("fallo.png"));
    let mut r = RECT::default();
    unsafe { GetClientRect(HWND(q.hwnd as _), &mut r) }.expect("rect");
    let s = unsafe { GetDpiForWindow(HWND(q.hwnd as _)) } as f32 / 96.0;
    let (w, h) = (r.right as f32 / s, r.bottom as f32 / s);
    c.click(w / 2.0, (h + 52.0) / 2.0 + 74.0);
    c.wait("Volver a abrir la recupera", 4.0, |p| p.has_page && !p.loading && p.url.contains("127.0.0.1"));
    check("carpeta anterior borrada", gone(&p.session, 15.0));
}
/// Cerrar mientras WebView2 todavía arranca, y abrir otra vez enseguida.
fn race(dir: &Path) {
    let (port, _) = serve("<!doctype html>hola");
    let c = Case::new(dir, |_| {});
    for _ in 0..3 {
        c.web.open(ISLAND, format!("127.0.0.1:{port}"));
        c.web.close();
    }
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("la última apertura gana", 5.0, |p| p.visible && p.has_page && !p.loading);
    let t = Instant::now();
    let only = || std::fs::read_dir(dir.join("datos").join("web")).map(|d| d.count()).unwrap_or(0) == 1;
    while !only() && t.elapsed().as_secs_f32() < 3.0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    check("solo queda la sesión viva", only() && p.session.is_some_and(|s| s.exists()));
    let t = Instant::now();
    drop(c);
    println!("  soltarlo con una página abierta tardó {:.2} s", t.elapsed().as_secs_f32());
}

/// Página de prueba en 127.0.0.1 que intenta lo prohibido y cuenta al servidor qué pasó.
fn rules(dir: &Path) {
    const HTML: &str = r#"<!doctype html><title>prueba</title><h1>Prueba</h1><script>
const tell = m => fetch('/log?' + encodeURIComponent(m));
(async () => {
  await tell('popup=' + (window.open('/popup') === null));
  try { location.href = 'file:///C:/Windows/win.ini' } catch (e) {}
  try { location.href = 'ms-settings:' } catch (e) {}
  await tell('notif=' + await Notification.requestPermission());
  document.cookie = 'a=1; max-age=99999';
  navigator.geolocation.getCurrentPosition(() => tell('geo=concedida'), e => tell('geo=negada' + e.code));
})();
</script>"#;
    let (port, seen) = serve(HTML);
    let has = |m: &str| seen.lock().unwrap().iter().any(|p| p.contains(m));
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    c.wait("página local por http", 5.0, |p| p.has_page && !p.loading);
    // Espera al aviso de ubicación (la ventana ya no acepta clics durante su primer medio segundo).
    let t = Instant::now();
    while !has("notif") && t.elapsed().as_secs_f32() < 2.0 {
        std::thread::sleep(Duration::from_millis(25));
    }
    std::thread::sleep(Duration::from_millis(250));
    c.click(255.0, 110.0);
    std::thread::sleep(Duration::from_millis(200));
    check("un clic inmediato no contesta el aviso", !has("geo="));
    let p = c.probe();
    window_png(p.hwnd, &dir.join("permiso.png"));
    std::thread::sleep(Duration::from_millis(300));
    c.click(255.0, 110.0);
    let t = Instant::now();
    while !has("geo=") && t.elapsed().as_secs_f32() < 1.5 {
        std::thread::sleep(Duration::from_millis(25));
    }
    check("Bloquear niega la ubicación", has("geo%3Dnegada1"));
    check("emergente sin clic bloqueada", !has("/popup"));
    check("notificaciones negadas sin preguntar", has("notif%3Ddenied"));
    check("no salió de la página", c.probe().url == format!("http://127.0.0.1:{port}/"));
    println!("  visto por el servidor: {:?}", seen.lock().unwrap());
}

/// Un sitio con sesión: emergente de inicio de sesión unida a su página, otros sitios y programas fuera, y la cookie sigue
/// ahí al reabrir hasta que se borra.
fn site(dir: &Path) {
    const HTML: &str = r#"<!doctype html><title>sitio</title><style>button,a{position:fixed;left:0;width:300px;height:50px}</style>
<button style="top:0" onclick="window.open('/entrar','e','width=300,height=300')">entrar</button>
<button style="top:60px" onclick="location.href='http://localhost:1/'">ajeno</button>
<button style="top:120px" onclick="location.href='/programa'">programa</button>
<button style="top:180px" onclick="location.href='ms-settings:'">externo</button>
<script>
const tell = m => fetch('/log?' + encodeURIComponent(m));
tell('cookie=' + document.cookie);
document.cookie = 'cuenta=yo; max-age=99999';
addEventListener('message', e => tell('mensaje=' + e.data));
addEventListener('keydown', e => tell('tecla=' + e.key));
</script>"#;
    let (port, seen) = serve(HTML);
    let has = |m: &str| seen.lock().unwrap().iter().any(|p| p.contains(m));
    let base = format!("http://127.0.0.1:{port}/");
    let down = dir.join("bajadas-sitio");
    std::fs::create_dir_all(&down).expect("carpeta");
    let open = || {
        let (u, d) = (base.clone(), down.clone());
        let c = Case::new(dir, |o| {
            o.site = Some(islet_web::Site { id: "prueba".into(), name: "Prueba".into(), url: u.clone(), allows: Arc::new(move |x| x.starts_with(&u)) });
            o.download_folder = Some(d);
        });
        c.web.show(ISLAND);
        c.wait("sitio cargado", 6.0, |p| p.has_page && !p.loading);
        std::thread::sleep(Duration::from_millis(400));
        c
    };
    let c = open();
    c.click_page(60, 20);
    let p = c.wait("emergente dentro de la misma ventana", 3.0, |p| p.popup && p.url.ends_with("/entrar"));
    std::thread::sleep(Duration::from_millis(400));
    window_png(p.hwnd, &dir.join("emergente.png"));
    c.wait("se cierra sola y vuelve el sitio", 4.0, |p| !p.popup && p.url == base);
    check("la página recibió la respuesta de la emergente", has("mensaje%3Ddentro"));
    std::thread::sleep(Duration::from_millis(300));
    c.click_page(60, 110);
    c.wait("otro sitio, bloqueado con aviso", 2.0, |p| p.notice.is_some_and(|n| n.contains("otro sitio")) && p.url == base);
    c.click_page(60, 185);
    c.wait("programa, bloqueado con aviso", 2.0, |p| p.notice.is_some_and(|n| n.contains("programas")) && p.downloads == 0);
    c.click_page(60, 260);
    std::thread::sleep(Duration::from_millis(400));
    check("nada se bajó", std::fs::read_dir(&down).expect("leer").count() == 0);
    c.click(150.0, 28.0);
    std::thread::sleep(Duration::from_millis(150));
    let p = c.probe();
    check("la dirección no se escribe", !p.editing);
    window_png(p.hwnd, &dir.join("sitio.png"));
    c.web.close();
    c.wait("cerrado", 3.0, |p| !p.visible && !p.has_page);
    check("la carpeta sigue", islet_web::has_site_data(&dir.join("datos"), "prueba"));
    // Reabrir enseguida, con el proceso anterior quizá aún cerrando.
    c.web.show(ISLAND);
    c.wait("reabre enseguida", 8.0, |p| p.has_page && !p.loading && p.url == base);
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    drop(c);
    println!("  salir tardó {:.2} s", t.elapsed().as_secs_f32());
    seen.lock().unwrap().clear();
    let c = open();
    check("la sesión sigue en otra ejecución", has("cookie%3Dcuenta%3Dyo"));
    drop(c);
    check("borrar", islet_web::erase_site(&dir.join("datos"), "prueba") && !islet_web::has_site_data(&dir.join("datos"), "prueba"));
    seen.lock().unwrap().clear();
    let c = open();
    check("y entonces empieza de cero", has("cookie%3D") && !has("cuenta"));
    drop(c);
    islet_web::erase_site(&dir.join("datos"), "prueba");
    let _ = std::fs::remove_dir_all(&down);
}

/// PDF mínimo, hecho aquí: un rectángulo azul.
fn pdf() -> String {
    let draw = "0 0 1 rg 20 20 160 160 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()),
    ];
    let (mut out, mut at) = (String::from("%PDF-1.4\n"), Vec::new());
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let xref = out.len();
    out += "xref\n0 5\n0000000000 65535 f \n";
    for a in at {
        out += &format!("{a:010} 00000 n \n");
    }
    out + &format!("trailer << /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF")
}
/// Procesos de WebView2 que abrió esta prueba y siguen vivos.
fn webviews() -> usize {
    let mut n = 0;
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0);
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut e).as_bool();
        while more {
            let len = e.exe.iter().position(|c| *c == 0).unwrap_or(0);
            if e.parent == std::process::id() && String::from_utf16_lossy(&e.exe[..len]).eq_ignore_ascii_case("msedgewebview2.exe") {
                n += 1;
            }
            more = Process32NextW(snap, &mut e).as_bool();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    n
}
/// Una página no puede hacer que la barra muestre otra dirección mientras sigue a la vista.
fn spoof(dir: &Path) {
    let (port, seen) = serve(r#"<!doctype html><style>a{position:fixed;left:0;top:0;width:100%;height:60px;background:#cde}</style><a target=_blank href="/lento">abrir</a>"#);
    let root = format!("http://127.0.0.1:{port}/");
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, root.clone());
    c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(300));
    c.click_page(60, 20);
    std::thread::sleep(Duration::from_millis(500));
    check("el servidor recibió la petición", seen.lock().unwrap().iter().any(|p| p == "/lento"));
    check("la barra sigue mostrando la página visible", c.probe().url == root);
}
/// Soltar el navegador mientras WebView2 todavía arranca.
fn quit(dir: &Path) {
    let (port, _) = serve("<!doctype html>hola");
    for ms in [0, 60, 150, 300] {
        let c = Case::new(dir, |_| {});
        c.web.open(ISLAND, format!("127.0.0.1:{port}"));
        std::thread::sleep(Duration::from_millis(ms));
        let t = Instant::now();
        drop(c);
        let took = t.elapsed().as_secs_f32();
        let left = std::fs::read_dir(dir.join("datos").join("web")).map(|d| d.count()).unwrap_or(0);
        println!("  a los {ms} ms: tardó {took:.2} s, {} procesos, {left} carpetas", webviews());
        check("sin procesos ni carpetas", webviews() == 0 && left == 0);
    }
}
fn pdfs(dir: &Path) {
    let (port, _) = serve(r#"<!doctype html><iframe src="/pdf" style="width:380px;height:400px"></iframe>"#);
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}/pdf"));
    let p = c.wait("pdf cargado", 4.0, |p| p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(1200));
    window_png(p.hwnd, &dir.join("pdf.png"));
    c.web.open(ISLAND, format!("127.0.0.1:{port}/"));
    std::thread::sleep(Duration::from_millis(1500));
    window_png(p.hwnd, &dir.join("pdf-marco.png"));
}
/// Un aviso con la página a pantalla completa tiene que verse.
fn covered(dir: &Path) {
    let (port, _) = serve(r#"<!doctype html><button style="position:fixed;left:0;top:0;width:100%;height:60px" onclick="this.requestFullscreen().then(() => setTimeout(() => navigator.geolocation.getCurrentPosition(() => 0), 300))">completa</button>"#);
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(300));
    c.click_page(60, 20);
    c.wait("pantalla completa", 1.5, |p| p.fullscreen);
    c.wait("pide permiso", 2.0, |p| p.prompt);
    std::thread::sleep(Duration::from_millis(150));
    screen_png(p.hwnd, &dir.join("aviso-completa.png"));
    let bar = unsafe { FindWindowExW(Some(HWND(p.hwnd as _)), None, windows::core::w!("IsletWebBar"), None) }.expect("barra");
    let shown = || unsafe { IsWindowVisible(bar) }.as_bool();
    check("el aviso se ve", shown());
    std::thread::sleep(Duration::from_millis(400));
    c.click(255.0, 110.0);
    c.wait("negado", 1.0, |p| !p.prompt && p.fullscreen);
    window_png(p.hwnd, &dir.join("completa-recien.png"));
    std::thread::sleep(Duration::from_millis(2400));
    check("la barra se retira sola", !shown() && c.probe().fullscreen);
}
/// Ventanas visibles que cuelgan de la nuestra (el panel de descargas de WebView2 es una).
fn owned(hwnd: isize) -> Vec<(String, RECT)> {
    struct Find(HWND, Vec<(String, RECT)>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let f = &mut *(l.0 as *mut Find);
        if GetAncestor(h, GA_ROOTOWNER) == f.0 && h != f.0 && IsWindowVisible(h).as_bool() {
            let (mut b, mut r) = ([0u16; 64], RECT::default());
            let n = GetClassNameW(h, &mut b).max(0) as usize;
            let _ = GetWindowRect(h, &mut r);
            f.1.push((String::from_utf16_lossy(&b[..n]), r));
        }
        true.into()
    }
    let mut f = Find(HWND(hwnd as _), Vec::new());
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut f as isize)) };
    f.1
}
/// Una descarga sigue y termina con la ventana oculta.
fn download(dir: &Path) {
    let (port, _) = serve(r#"<!doctype html><a style="position:fixed;left:0;top:0;width:100%;height:60px;background:#cde" href="/goteo">bajar</a>"#);
    let down = dir.join("bajadas");
    std::fs::create_dir_all(&down).expect("carpeta");
    let c = Case::new(dir, |o| {
        o.download_folder = Some(down.clone());
        o.destroy_after = Duration::from_millis(700);
    });
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(300));
    c.click_page(60, 20);
    c.wait("descarga en curso", 1.5, |p| p.downloads == 1);
    std::thread::sleep(Duration::from_millis(150));
    println!("  ventanas al instante: {:?}", owned(p.hwnd));
    std::thread::sleep(Duration::from_millis(700));
    println!("  ventanas después: {:?}", owned(p.hwnd));
    screen_png(p.hwnd, &dir.join("bajando.png"));
    c.web.hide();
    std::thread::sleep(Duration::from_millis(150));
    check("oculta no deja ventanas sueltas", owned(p.hwnd).is_empty());
    c.wait("termina oculta", 5.0, |p| p.downloads == 0);
    check("archivo completo", std::fs::metadata(down.join("goteo.bin")).is_ok_and(|m| m.len() == 200_000));
    c.wait("y después se libera", 3.0, |p| !p.has_page);
    std::fs::remove_dir_all(&down).expect("limpiar");
}
/// `close()` con la ventana oculta y una descarga: pregunta, no la cancela en silencio.
fn hidden_close(dir: &Path) {
    let (port, _) = serve(r#"<!doctype html><a style="position:fixed;left:0;top:0;width:100%;height:60px;background:#cde" href="/archivo">bajar</a>"#);
    let down = dir.join("bajadas");
    std::fs::create_dir_all(&down).expect("carpeta");
    let c = Case::new(dir, |o| o.download_folder = Some(down.clone()));
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    std::thread::sleep(Duration::from_millis(300));
    c.click_page(60, 20);
    c.wait("descarga en curso", 1.5, |p| p.downloads == 1);
    c.web.hide();
    c.wait("oculta", 1.0, |p| !p.visible);
    c.web.close();
    std::thread::sleep(Duration::from_millis(300));
    check("cerrar oculta pregunta", c.probe().prompt && c.probe().visible);
    std::thread::sleep(Duration::from_millis(400));
    c.click(355.0, 110.0);
    c.wait("al aceptar se cierra", 1.0, |p| !p.visible && !p.has_page);
    drop(c);
    std::fs::remove_dir_all(&down).expect("limpiar");
}
/// Ocultar y mostrar muy seguido no deja la página congelada.
fn flicker(dir: &Path) {
    let (port, seen) = serve("<!doctype html><script>setInterval(() => fetch('/latido'), 100)</script>hola");
    let beats = || seen.lock().unwrap().iter().filter(|p| *p == "/latido").count();
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    c.wait("cargada", 4.0, |p| p.has_page && !p.loading);
    for ms in [0, 1, 3, 8, 15, 30, 60, 120, 250] {
        c.web.hide();
        std::thread::sleep(Duration::from_millis(ms));
        c.web.show(ISLAND);
        std::thread::sleep(Duration::from_millis(60));
    }
    let n = beats();
    std::thread::sleep(Duration::from_millis(600));
    check("sigue viva al volver", beats() > n + 2);
    c.web.hide();
    c.wait("suspendida", 2.0, |p| p.suspended);
    let n = beats();
    std::thread::sleep(Duration::from_millis(600));
    println!("  peticiones suspendida en 0.6 s: {}", beats() - n);
}
/// Abrir y soltar varias veces no acumula hilos ni objetos.
fn leaks(dir: &Path) {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
    let (port, _) = serve("<!doctype html>hola");
    let count = || unsafe {
        let mut n = 0;
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut n);
        (n, GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS))
    };
    let ready = |c: &Case, limit: u64, ok: fn(&Probe) -> bool| {
        let t = Instant::now();
        while !c.web.probe().is_some_and(|p| ok(&p)) && t.elapsed().as_secs() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    for i in 0..6 {
        drop(Case::new(dir, |_| {}));
        println!("  solo arrancar {i}: {:?}", count());
    }
    for i in 0..6 {
        let c = Case::new(dir, |_| {});
        c.web.show(ISLAND);
        ready(&c, 2, |p| p.drawing);
        drop(c);
        println!("  mostrar vacía {i}: {:?}", count());
    }
    {
        let c = Case::new(dir, |_| {});
        for i in 0..6 {
            c.web.open(ISLAND, format!("127.0.0.1:{port}"));
            ready(&c, 4, |p| p.has_page && !p.loading);
            c.web.close();
            ready(&c, 2, |p| !p.has_page);
            std::thread::sleep(Duration::from_millis(500));
            println!("  abrir y cerrar {i}: {:?}, procesos {}", count(), webviews());
        }
    }
    for i in 0..4 {
        let c = Case::new(dir, |_| {});
        c.web.open(ISLAND, format!("127.0.0.1:{port}"));
        ready(&c, 4, |p| p.has_page && !p.loading);
        drop(c);
        println!("  abrir y soltar {i}: {:?}, procesos {}", count(), webviews());
    }
}
/// Una página que insiste en un permiso negado no llena la ventana de avisos.
fn nag(dir: &Path) {
    let (port, _) = serve("<!doctype html><script>const f = () => navigator.geolocation.getCurrentPosition(() => 0, () => setTimeout(f, 50)); f()</script>hola");
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    c.wait("pide permiso", 4.0, |p| p.prompt);
    std::thread::sleep(Duration::from_millis(600));
    c.click(255.0, 110.0);
    c.wait("negado", 1.0, |p| !p.prompt);
    std::thread::sleep(Duration::from_millis(600));
    check("no vuelve a preguntar", !c.probe().prompt);
    c.click(81.0, 29.0);
    c.wait("al recargar sí", 2.0, |p| p.prompt);
}
/// Una dirección de 1 MB no traba la ventana.
fn huge(dir: &Path) {
    let (port, _) = serve("<!doctype html><script>history.replaceState(0, '', '/?' + 'x'.repeat(1000000))</script>hola");
    let c = Case::new(dir, |_| {});
    c.web.open(ISLAND, format!("127.0.0.1:{port}"));
    let p = c.wait("dirección enorme", 4.0, |p| p.has_page && !p.loading && p.url.len() > 900_000);
    // Cada movimiento cambia de botón y obliga a redibujar.
    let bar = c.child("IsletWebBar");
    let cpu = cpu_ms();
    for i in 0..60 {
        unsafe {
            SendMessageW(bar, WM_MOUSEMOVE, None, Some(LPARAM(if i % 2 == 0 { 30 << 16 | 30 } else { 30 << 16 | 60 })));
            SendMessageW(bar, WM_PAINT, None, None);
        }
    }
    let ms = cpu_ms() - cpu;
    println!("  60 redibujos: {ms} ms de procesador");
    check("redibujar no depende del largo", ms < 600);
    let t = Instant::now();
    let cpu = cpu_ms();
    for i in 0..10 {
        c.click(200.0 + i as f32, 29.0);
        c.web.probe();
        let _ = unsafe { PostMessageW(Some(c.child("Edit")), WM_KEYDOWN, WPARAM(0x1B), LPARAM(1)) };
        c.web.probe();
    }
    println!("  10 ediciones: {:.2} s, {} ms de procesador", t.elapsed().as_secs_f32(), cpu_ms() - cpu);
    window_png(p.hwnd, &dir.join("enorme.png"));
}
/// Permitir, fijar y redirecciones a esquemas prohibidos.
fn allow(dir: &Path) {
    let (port, _) = serve("<!doctype html><script>let n = 0; setTimeout(function f() { if (n++ < 3) { const a = document.createElement('a'); a.href = '/corto' + n; a.download = ''; document.body.append(a); a.click(); setTimeout(f, 300) } }, 300)</script><body>hola");
    let down = dir.join("bajadas");
    std::fs::create_dir_all(&down).expect("carpeta");
    let c = Case::new(dir, |o| o.download_folder = Some(down.clone()));
    let root = format!("http://127.0.0.1:{port}/");
    c.web.open(ISLAND, root.clone());
    let p = c.wait("pide bajar varios", 5.0, |p| p.prompt);
    let before = std::fs::read_dir(&down).expect("leer").count();
    std::thread::sleep(Duration::from_millis(600));
    c.click(355.0, 110.0);
    c.wait("contestado", 1.0, |p| !p.prompt);
    std::thread::sleep(Duration::from_millis(1000));
    let after = std::fs::read_dir(&down).expect("leer").count();
    println!("  archivos: {before} antes de permitir, {after} después");
    check("Permitir deja bajar el resto", after > before);
    let top = || unsafe { GetWindowLongPtrW(HWND(p.hwnd as _), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
    let first = top();
    c.click(368.0, 29.0);
    c.probe();
    let second = top();
    c.click(368.0, 29.0);
    c.probe();
    check("el botón de fijar quita y pone", first && !second && top());
    for to in ["ms-settings:", "file:///C:/Windows/win.ini", "javascript:alert(1)", "data:text/html,x"] {
        c.web.open(ISLAND, format!("{root}salto?{to}"));
        std::thread::sleep(Duration::from_millis(150));
        let p = c.wait(to, 1.0, |p| !p.loading);
        check("no llega al destino", p.url.starts_with(&root));
    }
    drop(c);
    std::fs::remove_dir_all(&down).expect("limpiar");
}
/// Carpeta de datos con acentos, emoji y ruta larga.
fn paths(dir: &Path) {
    let (port, _) = serve("<!doctype html>hola");
    let base = dir.as_os_str().len();
    let long = |n: usize| "a".repeat(n.saturating_sub(base + 1).min(200));
    for (what, name) in [("unicode", "ñandú 島 🏝".to_string()), ("ruta de 180", long(180)), ("ruta de 215", long(215)), ("ruta de 230", long(230)), ("ruta de 245", long(245)), ("ruta de 400", format!("{}\\{}", "a".repeat(120), "b".repeat(400 - base - 122)))] {
        println!("  {what}");
        let data = dir.join(&name);
        let c = Case::new(dir, |o| o.data_dir = data.clone());
        c.web.open(ISLAND, format!("127.0.0.1:{port}"));
        let p = c.wait("contesta", 4.0, |p| !p.loading);
        println!("  página: {}, avisos: {:?}", p.has_page, c.log.lock().unwrap());
        drop(c);
        let left = std::fs::read_dir(data.join("web")).map(|d| d.count()).unwrap_or(0);
        check("no queda la sesión", left == 0);
    }
}

fn main() {
    // Para medir en píxeles reales, como hará la app.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("falta la carpeta"));
    std::fs::create_dir_all(&dir).expect("carpeta");
    let chosen: Vec<String> = args.collect();
    type Run = fn(&Path);
    let cases: [(&str, Run); 22] = [("site", site), ("page", page), ("unload", unload), ("missing", missing), ("empty", empty), ("rules", rules), ("controls", controls), ("crash", crash), ("race", race), ("media", media), ("spoof", spoof), ("quit", quit), ("pdfs", pdfs), ("covered", covered), ("download", download), ("hidden_close", hidden_close), ("flicker", flicker), ("leaks", leaks), ("paths", paths), ("nag", nag), ("huge", huge), ("allow", allow)];
    for (name, f) in cases {
        if chosen.is_empty() || chosen.iter().any(|c| c == name) {
            println!("{name}");
            let t = Instant::now();
            f(&dir);
            println!("  {:.1} s en total", t.elapsed().as_secs_f32());
        }
    }
    let left = std::fs::read_dir(dir.join("datos").join("web")).map(|d| d.count()).unwrap_or(0);
    check("no quedan sesiones en disco", left == 0);
}
