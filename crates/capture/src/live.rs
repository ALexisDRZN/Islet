//! El selector y el editor de verdad, con imágenes inventadas, en una esquina y sin tomar el foco. Con `--ignored` y en un
//! solo hilo. Los mensajes van directo a las ventanas: el ratón y el portapapeles del usuario no se tocan.
use crate::{
    editor::paint::{Btn, Tool},
    os::{self, Frozen, Hide, Screen, Shot},
    testkit::{corner, temp, TestWindow, COLORS},
    ui::Ui, veil::Purpose, Capture, CaptureEvent, Clipboard, ColorFormat, Options, Rgb, Target, Then, Zone,
};
use islet_core::Pixels;
use islet_gfx::{Color, Gfx, Rect, Text};
use std::{path::PathBuf, rc::Rc, sync::{mpsc::{channel, Receiver}, Arc, Mutex}, time::{Duration, Instant}};
use windows::Win32::{Foundation::*, System::Threading::*, UI::{HiDpi::*, WindowsAndMessaging::*}};

#[derive(Default)]
struct Fake {
    texts: Mutex<Vec<String>>,
    images: Mutex<Vec<Pixels>>,
}
impl Clipboard for Fake {
    fn set_text(&self, t: &str) -> Result<(), String> {
        self.texts.lock().unwrap().push(t.into());
        Ok(())
    }
    fn set_image(&self, p: &Pixels) -> Result<(), String> {
        self.images.lock().unwrap().push(p.clone());
        Ok(())
    }
}
struct Bench {
    capture: Option<Capture>,
    events: Receiver<CaptureEvent>,
    clip: Arc<Fake>,
    dir: PathBuf,
}
impl Bench {
    fn new(name: &str) -> Self {
        // Si no, Windows reescala las coordenadas de los mensajes que salen de este hilo.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let dir = temp(name);
        let options = Options { data_dir: dir.join("datos"), images: dir.join("Imágenes\\Islet"), videos: dir.join("Vídeos"), ..Options::default() };
        let (tx, events) = channel();
        let tx = Mutex::new(tx);
        let clip = Arc::new(Fake::default());
        let capture = Capture::launch(options, clip.clone(), Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }), true).unwrap();
        Self { capture: Some(capture), events, clip, dir }
    }
    fn c(&self) -> &Capture {
        self.capture.as_ref().unwrap()
    }
    /// Corre `f` en el hilo de las ventanas, después de lo que ya esté en su cola.
    fn ask<T: Send + 'static>(&self, f: impl FnOnce(&Rc<Ui>) -> T + Send + 'static) -> T {
        let (tx, rx) = channel();
        self.c().mailbox.send(move |ui| tx.send(f(ui)).unwrap());
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    }
    fn event(&self) -> CaptureEvent {
        self.events.recv_timeout(Duration::from_secs(10)).expect("no llegó ningún aviso")
    }
    fn editor(&self) -> HWND {
        HWND(self.ask(|ui| ui.first_editor()) as _)
    }
    /// Lo que se elige con el ratón se atiende una vuelta después.
    fn until(&self, ok: impl Fn(&Rc<Ui>) -> bool + Send + Copy + 'static) {
        let start = Instant::now();
        while !self.ask(ok) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn click(&self, b: Btn) {
        let h = self.editor();
        let id = h.0 as isize;
        let at = self.ask(move |ui| ui.editor(id).unwrap().spot(b));
        drag(h, &[at]);
    }
}
impl Drop for Bench {
    fn drop(&mut self) {
        drop(self.capture.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn post(h: HWND, m: u32, w: usize, (x, y): (i32, i32)) {
    unsafe { PostMessageW(Some(h), m, WPARAM(w), LPARAM((y as isize) << 16 | (x as isize & 0xFFFF))) }.unwrap()
}
fn drag(h: HWND, path: &[(i32, i32)]) {
    post(h, WM_LBUTTONDOWN, 1, path[0]);
    path[1..].iter().for_each(|p| post(h, WM_MOUSEMOVE, 1, *p));
    post(h, WM_LBUTTONUP, 0, *path.last().unwrap());
}
fn sheet(w: f32, h: f32) -> Pixels {
    Gfx::new_warp().unwrap().render_to_pixels(w as u32, h as u32, 1.0, |c| {
        c.fill_round(c.bounds(), 0.0, Color::WHITE);
        c.text("Regar cada tercer día", Rect::new(20.0, 20.0, w - 40.0, 40.0), &Text::new(24.0, Color::BLACK));
        c.fill_round(Rect::new(20.0, 100.0, 60.0, 60.0), 0.0, Color::hex(0x20C040));
    }).unwrap()
}
fn near(p: &Pixels, x: usize, y: usize) -> [u8; 3] {
    let i = (y * p.width as usize + x) * 4;
    [p.data[i + 2], p.data[i + 1], p.data[i]]
}
fn cpu() -> Duration {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.unwrap();
    Duration::from_nanos((k.dwLowDateTime as u64 + u.dwLowDateTime as u64) * 100)
}

#[test]
#[ignore = "abre una ventana unos segundos"]
fn editor_completo() {
    let b = Bench::new("editor");
    b.c().edit(Arc::new(sheet(600.0, 300.0)));
    let h = b.editor();
    let id = h.0 as isize;
    assert_ne!(unsafe { GetForegroundWindow() }, h, "no toma el foco en las pruebas");

    // Una línea roja a través del cuadro verde.
    let to = |x: f32, y: f32| b.ask(move |ui| ui.editor(id).unwrap().screen_of((x, y)));
    drag(h, &[to(10.0, 130.0), to(60.0, 130.0), to(200.0, 130.0)]);
    b.click(Btn::Copy);
    assert!(matches!(b.event(), CaptureEvent::CopiedImage(_)));
    let p = b.clip.images.lock().unwrap().pop().unwrap();
    assert_eq!((p.width, p.height), (600, 300));
    assert_eq!(near(&p, 50, 130), [0xFF, 0x4B, 0x45]);
    assert_eq!(near(&p, 50, 110), [0x20, 0xC0, 0x40]);

    // Deshacer, rehacer y borrar el trazo.
    b.click(Btn::Undo);
    b.click(Btn::Copy);
    b.event();
    assert_eq!(near(&b.clip.images.lock().unwrap().pop().unwrap(), 50, 130), [0x20, 0xC0, 0x40]);
    b.click(Btn::Redo);
    b.click(Btn::Tool(Tool::Eraser));
    drag(h, &[to(120.0, 130.0)]);
    b.click(Btn::Copy);
    b.event();
    assert_eq!(near(&b.clip.images.lock().unwrap().pop().unwrap(), 50, 130), [0x20, 0xC0, 0x40]);

    // Texto escrito con el teclado, y leído de vuelta por el reconocedor.
    b.click(Btn::Tool(Tool::Text));
    drag(h, &[to(220.0, 200.0)]);
    for c in "Mesa cuatro".encode_utf16() {
        post(h, WM_CHAR, c as usize, (0, 0));
    }
    b.click(Btn::ReadText);
    b.until(move |ui| ui.editor(id).unwrap().reading());
    b.click(Btn::Translate);
    assert!(matches!(b.event(), CaptureEvent::Translate(t) if t.contains("Regar")));
    b.click(Btn::CopyAll);
    assert_eq!(b.event(), CaptureEvent::CopiedText);
    let t = b.clip.texts.lock().unwrap().pop().unwrap().to_lowercase();
    assert!(t.contains("regar cada tercer") && t.contains("mesa cuatro"), "{t}");
    b.click(Btn::Done);

    // Recortar al cuadro verde y guardar.
    b.click(Btn::Tool(Tool::Crop));
    drag(h, &[to(20.0, 100.0), to(50.0, 130.0), to(80.0, 160.0)]);
    b.click(Btn::Save);
    let CaptureEvent::Saved { path, .. } = b.event() else { panic!() };
    assert!(path.starts_with(b.dir.join("Imágenes\\Islet")) && path.extension().is_some_and(|e| e == "png"));
    let head = std::fs::read(&path).unwrap();
    let size = |i: usize| u32::from_be_bytes(head[i..i + 4].try_into().unwrap());
    assert!(size(16).abs_diff(60) <= 2 && size(20).abs_diff(60) <= 2, "{}×{}", size(16), size(20));

    // Con el editor abierto y quieto (ya sin el aviso), nada de procesador.
    std::thread::sleep(Duration::from_millis(2600));
    let from = cpu();
    std::thread::sleep(Duration::from_secs(2));
    let used = cpu() - from;
    println!("procesador en 2 s de reposo: {used:?}");
    assert!(used <= Duration::from_millis(16), "{used:?}");

    // Con un cambio nuevo, cerrar pide confirmarlo.
    b.click(Btn::Tool(Tool::Pen));
    drag(h, &[to(30.0, 110.0), to(60.0, 140.0)]);
    b.click(Btn::Close);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(b.editor(), h);
    b.click(Btn::Close);
    b.until(|ui| ui.first_editor() == 0);
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
}

/// Salir de Islet no pregunta: lo dibujado sin guardar, también un texto a medio escribir, queda en la carpeta de capturas.
#[test]
#[ignore = "abre una ventana unos segundos"]
fn salir_guarda_los_dibujos() {
    let mut b = Bench::new("salir");
    let editors = |b: &Bench| b.ask(|ui| ui.editors());
    // Tres del mismo segundo: uno con un trazo, otro con un texto sin terminar y otro sin tocar.
    for n in 0..3 {
        let old = editors(&b);
        b.c().edit(Arc::new(sheet(600.0, 300.0)));
        let id = editors(&b).into_iter().find(|h| !old.contains(h)).unwrap();
        let (h, to) = (HWND(id as _), |x: f32, y: f32| b.ask(move |ui| ui.editor(id).unwrap().screen_of((x, y))));
        if n == 0 {
            drag(h, &[to(10.0, 130.0), to(60.0, 130.0), to(200.0, 130.0)]);
        } else if n == 1 {
            let at = b.ask(move |ui| ui.editor(id).unwrap().spot(Btn::Tool(Tool::Text)));
            drag(h, &[at]);
            drag(h, &[to(220.0, 200.0)]);
            "Mesa".encode_utf16().for_each(|c| post(h, WM_CHAR, c as usize, (0, 0)));
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    drop(b.capture.take());
    assert!(start.elapsed() < Duration::from_secs(5));
    let saved: Vec<_> = std::fs::read_dir(b.dir.join("Imágenes\\Islet")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(saved.len(), 2, "el que no se tocó no se guarda");
    assert!(saved.iter().all(|p| p.extension().is_some_and(|e| e == "png")) && b.clip.images.lock().unwrap().is_empty());
}

/// Un «monitor» inventado en la esquina.
fn fake(scale: f32) -> Shot {
    let zone = corner(600, 300);
    let zone = Zone::new(zone.x, zone.y, 600, 300);
    Shot {
        parts: vec![Frozen { screen: Screen { handle: 0, zone, work: zone, scale }, image: Arc::new(sheet(600.0, 300.0)) }],
        windows: vec![Zone::new(zone.x + 20, zone.y + 100, 60, 60)],
    }
}
impl Bench {
    fn veil(&self, p: Purpose) -> HWND {
        HWND(self.ask(move |ui| {
            ui.show_veil(fake(1.25), p);
            ui.first_pane()
        }) as _)
    }
}
#[test]
#[ignore = "abre una ventana unos segundos"]
fn selector_completo() {
    let b = Bench::new("velo");
    // Clic: la ventana de abajo del puntero.
    drag(b.veil(Purpose::Zone(Then::Copy)), &[(50, 130)]);
    assert!(matches!(b.event(), CaptureEvent::CopiedImage(_)));
    let p = b.clip.images.lock().unwrap().pop().unwrap();
    assert_eq!((p.width, p.height, near(&p, 0, 0), near(&p, 59, 59)), (60, 60, [0x20, 0xC0, 0x40], [0x20, 0xC0, 0x40]));
    // Arrastre hacia atrás: la misma zona, con ambos extremos incluidos.
    drag(b.veil(Purpose::Zone(Then::Save)), &[(119, 189), (90, 150), (10, 90)]);
    assert!(matches!(b.event(), CaptureEvent::Saved { path, copied: false, .. } if path.exists()));
    // Guardar y copiar de una vez.
    drag(b.veil(Purpose::Zone(Then::Keep)), &[(50, 130)]);
    let CaptureEvent::Saved { path, thumb, copied: true } = b.event() else { panic!() };
    assert!(path.exists() && (thumb.width, b.clip.images.lock().unwrap().pop().unwrap().width) == (60, 60));
    // Esc.
    post(b.veil(Purpose::Zone(Then::Edit)), WM_KEYDOWN, 0x1B, (0, 0));
    assert_eq!(b.event(), CaptureEvent::Cancelled);
    assert_eq!(b.ask(|ui| ui.first_pane()), 0);
    // Color, en el segundo formato.
    let h = b.veil(Purpose::Color);
    post(h, WM_KEYDOWN, 0x09, (0, 0));
    drag(h, &[(50, 130)]);
    let green = Rgb(0x20, 0xC0, 0x40);
    let text = green.write(ColorFormat::ALL[1]);
    assert_eq!(b.event(), CaptureEvent::Color { color: green, text: text.clone(), copied: true, recent: vec![green] });
    assert_eq!(b.clip.texts.lock().unwrap().pop(), Some(text));
    assert_eq!(Capture::recent_colors(&b.dir.join("datos")), [green]);
    // Códigos: aquí no hay ninguno.
    drag(b.veil(Purpose::Zone(Then::Code)), &[(5, 5), (300, 200)]);
    assert_eq!(b.event(), CaptureEvent::Codes(vec![]));
    // Zona hacia el editor.
    drag(b.veil(Purpose::Zone(Then::Edit)), &[(5, 5), (300, 200)]);
    b.until(|ui| ui.first_editor() != 0);
}

/// Graba el selector y luego el editor por su HWND, para verlos como los compone Windows. Deja los videos en `ISLET_VER`.
#[test]
#[ignore = "abre una ventana unos segundos"]
fn como_se_ven() {
    let Ok(out) = std::env::var("ISLET_VER") else { return };
    let b = Bench::new("ver");
    let film = |h: HWND, name: &str, act: &dyn Fn()| {
        b.c().record(Target::Window(h.0 as isize));
        assert!(matches!(b.event(), CaptureEvent::Starting));
        assert!(matches!(b.event(), CaptureEvent::Recording(_)));
        act();
        std::thread::sleep(Duration::from_millis(700));
        b.c().stop_recording();
        loop {
            match b.event() {
                CaptureEvent::Recording(_) => {}
                CaptureEvent::Recorded(r) => {
                    std::fs::copy(r.path, format!("{out}\\{name}.mp4")).unwrap();
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
    };
    let h = b.veil(Purpose::Zone(Then::Edit));
    film(h, "velo", &|| {
        post(h, WM_LBUTTONDOWN, 1, (100, 40));
        post(h, WM_MOUSEMOVE, 1, (320, 180));
    });
    post(h, WM_LBUTTONUP, 0, (320, 180));
    b.until(|ui| ui.first_editor() != 0);
    let h = b.editor();
    film(h, "editor", &|| drag(h, &[(200, 200), (300, 220), (400, 190)]));
}

#[test]
#[ignore = "abre una ventana unos segundos"]
fn foto_de_una_ventana_y_ocultarla() {
    let w = TestWindow::open(480, 270);
    let h = HWND(w.hwnd as _);
    let p = os::grab(Some(h), Zone::new(0, 0, 480, 270)).unwrap();
    for (i, c) in COLORS.iter().enumerate() {
        assert_eq!(near(&p, i * 60 + 30, 30), [(c >> 16) as u8, (c >> 8) as u8, *c as u8]);
    }
    let affinity = || {
        let mut a = 9;
        unsafe { GetWindowDisplayAffinity(h, &mut a) }.unwrap();
        a
    };
    let hidden = Hide::new(&[w.hwnd, 0]);
    assert_eq!(affinity(), WDA_EXCLUDEFROMCAPTURE.0);
    drop(hidden);
    assert_eq!(affinity(), WDA_NONE.0);
}
