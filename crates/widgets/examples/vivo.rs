//! Prueba en vivo con seis widgets y datos inventados: `ISLET_DATA=<temporal> vivo [segundos]`.
//! No toma el foco, no mueve el ratón y deja todo como estaba. Imprime medidas, nunca contenido.
use islet_widgets::{demo, Action, Data, Kind, Probe, Seen, Widgets};
use std::{sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, thread::sleep, time::{Duration, Instant}};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, GetStockObject, ReleaseDC, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, ProcessStatus::*, Threading::*};
use windows::Win32::UI::{HiDpi::*, WindowsAndMessaging::*};

static STOLEN: AtomicBool = AtomicBool::new(false);
const KINDS: [(&str, &str, i32, i32); 6] = [("clock", "S", 14, 0), ("weather", "M", 16, 0), ("music", "M", 16, 2), ("system", "L", 16, 4), ("todo", "S", 14, 2), ("calculator", "S", 14, 4)];

fn cpu() -> f64 {
    let (mut a, mut b, mut k, mut u) = Default::default();
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u).unwrap() };
    let s = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    s(k) + s(u)
}
fn memory() -> (f64, f64) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb).unwrap() };
    (m.PrivateUsage as f64 / 1048576.0, m.WorkingSetSize as f64 / 1048576.0)
}
fn measure(name: &str, w: &Widgets, s: f64, mut each: impl FnMut()) {
    let (t, c, d) = (Instant::now(), cpu(), w.probe().unwrap().drawn);
    while t.elapsed().as_secs_f64() < s {
        sleep(Duration::from_secs(1));
        each();
    }
    let n = w.probe().unwrap().drawn - d;
    let (private, ws) = memory();
    println!("{name}: {:.3} % de un núcleo, {n} cuadros en {s} s, {private:.0} MB privados, {ws:.0} MB en uso", (cpu() - c) / t.elapsed().as_secs_f64() * 100.0);
}
fn click(s: &Seen, x: f32, y: f32) {
    let k = (s.rect[3] - s.rect[1]) as f32 / s.size.px().1;
    let l = LPARAM((((y * k) as i32) << 16 | (x * k) as i32) as isize);
    unsafe {
        let h = Some(HWND(s.hwnd as _));
        let _ = PostMessageW(h, WM_LBUTTONDOWN, WPARAM(1), l);
        let _ = PostMessageW(h, WM_LBUTTONUP, WPARAM(0), l);
    }
    sleep(Duration::from_millis(150));
}
fn find(p: &Probe, k: Kind) -> &Seen {
    p.cards.iter().find(|c| c.kind == k).unwrap()
}
/// Ventanas visibles entre la tarjeta y la siguiente ventana del Explorador, hacia abajo.
fn below(h: HWND, mine: &[isize]) -> (usize, String) {
    let (mut h, mut n) = (h, 0);
    while let Ok(b) = unsafe { GetWindow(h, GW_HWNDNEXT) } {
        h = b;
        let mut c = [0u16; 64];
        let len = unsafe { GetClassNameW(h, &mut c) } as usize;
        let c = String::from_utf16_lossy(&c[..len]);
        if c == "Progman" || c == "WorkerW" {
            return (n, c);
        }
        n += usize::from(unsafe { IsWindowVisible(h) }.as_bool() && !mine.contains(&(h.0 as isize)));
    }
    (n, "nada".into())
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::var_os("ISLET_DATA").expect("falta ISLET_DATA temporal"));
    let long: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    std::fs::create_dir_all(&dir).unwrap();
    let list: Vec<String> = KINDS.iter().enumerate().map(|(i, (k, z, col, row))| format!(r#"{{"id":{},"kind":"{k}","size":"{z}","home":{{"screen":"prueba","col":{col},"row":{row},"cols":20,"rows":11}}}}"#, i + 1)).collect();
    std::fs::write(dir.join("widgets.json"), format!(r#"{{"version":1,"widgets":[{}]}}"#, list.join(","))).unwrap();
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    // El usuario puede cambiar de ventana durante la prueba: lo que importa es que el foco nunca sea nuestro.
    std::thread::spawn(|| loop {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        STOLEN.fetch_or(pid == std::process::id(), Ordering::Relaxed);
        sleep(Duration::from_millis(4));
    });
    let got: Arc<Mutex<Vec<Action>>> = Arc::default();
    let sink = got.clone();
    let t = Instant::now();
    let w = Widgets::start(islet_core::Theme::Ink, move |a| sink.lock().unwrap().push(a));
    let now = demo::now();
    let mut data = Data { stopwatch: Default::default(), ..demo::data(&now) };
    data.media.as_mut().unwrap().playing = false;
    w.set_data(data.clone());
    w.probe();
    println!("hilo listo en {} ms", t.elapsed().as_millis());
    sleep(Duration::from_secs(2));
    let p = w.probe().unwrap();
    let mine: Vec<isize> = p.cards.iter().map(|c| c.hwnd).collect();
    println!("tarjetas {}, a la vista {}, con fondo {}, cuadros {}, escritorio subido {}", p.cards.len(), p.cards.iter().filter(|c| c.seen).count(), p.cards.iter().filter(|c| c.glass).count(), p.drawn, p.raised);
    for c in &p.cards {
        let ex = unsafe { GetWindowLongPtrW(HWND(c.hwnd as _), GWL_EXSTYLE) } as u32;
        let (n, class) = below(HWND(c.hwnd as _), &mine);
        println!("  {:?} {:?} {:?}: {n} ajenas visibles entre ella y {class}; fuera de Alt+Tab {}, sin activar {}", c.kind, c.size, c.rect, ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0, ex & WS_EX_NOACTIVATE.0 != 0);
    }
    println!("alguna ventana nuestra tuvo el foco: {}", STOLEN.load(Ordering::Relaxed));
    println!("sesión y pantalla activas: {}", p.active);
    w.pretend(true);
    sleep(Duration::from_millis(1500));
    println!("como si nada las tapara: a la vista {}, cuadros {}", w.probe().unwrap().cards.iter().filter(|c| c.seen).count(), w.probe().unwrap().drawn);
    measure("quietos", &w, long, || {});
    measure("sistema cada segundo", &w, long, || {
        data.stats.rotate_left(1);
        w.set_data(data.clone());
    });

    // Lo que cuesta el visualizador, con o sin sonido real: el mismo dibujo a 30 cuadros por segundo.
    data.media.as_mut().unwrap().playing = true;
    w.set_data(data.clone());
    measure("con música en marcha", &w, 5.0, || {});
    println!("escuchando los altavoces: {}", w.probe().unwrap().listening);
    let (t, c, d) = (Instant::now(), cpu(), w.probe().unwrap().drawn);
    for i in 0..150 {
        data.media.as_mut().unwrap().position = Duration::from_millis(84_000 + i * 33);
        w.set_data(data.clone());
        sleep(Duration::from_millis(33));
    }
    println!("música a 30 cuadros/s: {:.2} % de un núcleo, {} cuadros", (cpu() - c) / t.elapsed().as_secs_f64() * 100.0, w.probe().unwrap().drawn - d);
    data.media.as_mut().unwrap().playing = false;
    w.set_data(data.clone());
    w.pretend(false);
    // Tapadas por una ventana propia justo encima de ellas: nadie la ve si hay otras ventanas abiertas.
    let all = p.cards.iter().fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |a, c| [a[0].min(c.rect[0]), a[1].min(c.rect[1]), a[2].max(c.rect[2]), a[3].max(c.rect[3])]);
    let cover = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: inst, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: w!("IsletPruebaTapa"), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("IsletPruebaTapa"), None, WS_POPUP, all[0], all[1], all[2] - all[0], all[3] - all[1], None, None, Some(inst), None).unwrap();
        let mut top = HWND(mine[0] as _);
        while let Ok(a) = GetWindow(top, GW_HWNDPREV) {
            if !mine.contains(&(a.0 as isize)) {
                let _ = SetWindowPos(h, Some(a), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                break;
            }
            top = a;
        }
        h
    };
    let pump = || unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    };
    let mut tapped = data.clone();
    for _ in 0..3 {
        tapped.stats.rotate_left(1);
        w.set_data(tapped.clone());
        pump();
        sleep(Duration::from_millis(1100));
    }
    println!("tapadas: a la vista {}", w.probe().unwrap().cards.iter().filter(|c| c.seen).count());
    measure("tapadas, con datos cada segundo", &w, 6.0, || {
        pump();
        tapped.stats.rotate_left(1);
        w.set_data(tapped.clone());
    });
    unsafe { DestroyWindow(cover).unwrap() };
    sleep(Duration::from_secs(6));
    println!("destapadas: a la vista {}", w.probe().unwrap().cards.iter().filter(|c| c.seen).count());

    w.pretend(true);
    // Clics como mensajes a las ventanas propias.
    got.lock().unwrap().clear();
    let p = w.probe().unwrap();
    click(find(&p, Kind::Todo), 60.0, 56.0);
    click(find(&p, Kind::Music), 238.0, 125.0);
    println!("clics: {:?}", got.lock().unwrap());
    println!("alguna ventana nuestra tuvo el foco: {}", STOLEN.load(Ordering::Relaxed));

    // Edición: agregar, mover y salir. Dura poco más de un segundo.
    got.lock().unwrap().clear();
    w.edit(true);
    sleep(Duration::from_millis(500));
    let p = w.probe().unwrap();
    println!("edición {}, panel {}, sobre todo lo demás {}", p.editing, p.panel.is_some(), unsafe { GetWindowLongPtrW(HWND(p.cards[0].hwnd as _), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0);
    // El centro del reloj es un anillo del acento: si se lee ahí, la tarjeta está en pantalla de verdad.
    let r = find(&p, Kind::Clock).rect;
    let color = unsafe {
        let dc = GetDC(None);
        let k = (r[2] - r[0]) as f32 / 156.0;
        let c = GetPixel(dc, (r[0] + r[2]) / 2 + (2.9 * k) as i32, (r[1] + r[3]) / 2).0;
        ReleaseDC(None, dc);
        c
    };
    println!("en el centro del reloj hay {color:06x} (acento bc e4 74)");
    let c = find(&p, Kind::Calculator).clone();
    let at = |x: i32, y: i32| LPARAM((y << 16 | (x & 0xFFFF)) as isize);
    unsafe {
        let h = Some(HWND(c.hwnd as _));
        let _ = PostMessageW(h, WM_LBUTTONDOWN, WPARAM(1), at(60, 90));
        for i in 1..=8 {
            sleep(Duration::from_millis(16));
            let _ = PostMessageW(h, WM_MOUSEMOVE, WPARAM(1), at(60 - 20, 90 + i % 2));
        }
        sleep(Duration::from_millis(30));
        let _ = PostMessageW(h, WM_LBUTTONUP, WPARAM(0), at(60, 90));
    }
    sleep(Duration::from_millis(600));
    let q = w.probe().unwrap();
    println!("arrastrada de {:?} a {:?}", c.rect, find(&q, Kind::Calculator).rect);
    w.edit(false);
    sleep(Duration::from_millis(400));
    let q = w.probe().unwrap();
    println!("al salir: edición {}, sobre todo {}, avisos {:?}", q.editing, unsafe { GetWindowLongPtrW(HWND(q.cards[0].hwnd as _), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0, got.lock().unwrap().iter().filter(|a| matches!(a, Action::Editing(_))).collect::<Vec<_>>());
    println!("alguna ventana nuestra tuvo el foco: {}", STOLEN.load(Ordering::Relaxed));
    let t = Instant::now();
    drop(w);
    println!("cerrado en {} ms", t.elapsed().as_millis());
    let w = Widgets::start(islet_core::Theme::Paper, |_| {});
    let r = w.probe().unwrap();
    println!("al volver, cada una en su sitio: {}", q.cards.iter().zip(&r.cards).all(|(a, b)| a.rect == b.rect));
    drop(w);

    // Fotos: la carpeta que se pase, cambiando cada 5 s.
    let Some(photos) = std::env::args().nth(2) else { return };
    let one = format!(r#"{{"version":1,"widgets":[{{"id":1,"kind":"photos","size":"L","home":{{"screen":"prueba","col":16,"row":0,"cols":20,"rows":11}},"opts":{{"path":"{}","every":5}}}}]}}"#, photos.replace('\\', "/"));
    std::fs::write(dir.join("widgets.json"), one).unwrap();
    let w = Widgets::start(islet_core::Theme::Ink, |_| {});
    w.pretend(true);
    let mut last = 0;
    for _ in 0..4 {
        sleep(Duration::from_secs(3));
        let n = w.probe().unwrap().drawn;
        println!("fotos: {} cuadros más", n - last);
        last = n;
    }
    println!("memoria con fotos: {:.0} MB privados", memory().0);

}
unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
