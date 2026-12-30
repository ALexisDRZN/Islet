//! Prueba real del portapapeles sin tocar el del usuario: el portapapeles pertenece a la "estación de ventanas",
//! así que el proceso se lanza a sí mismo dentro de la estación no interactiva de la sesión, que tiene el suyo propio.
//! Windows la conserva mientras alguien la use, por eso puede traer restos de una corrida anterior.
use islet_core::*;
use islet_system::System;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*, StationsAndDesktops::*, Threading::*},
        UI::WindowsAndMessaging::*,
    },
};

const TEXT: u32 = 13;
const DIB: u32 = 8;
const HDROP: u32 = 15;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn station_name() -> String {
    let mut buf = [0u16; 256];
    unsafe {
        let s = GetProcessWindowStation().unwrap();
        GetUserObjectInformationW(HANDLE(s.0), UOI_NAME, Some(buf.as_mut_ptr() as _), 512, None).unwrap();
    }
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap()])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--dentro") {
        // Candado: si no estamos en la estación privada, no se hace nada.
        let name = station_name();
        assert!(name == args[2] && !name.eq_ignore_ascii_case("WinSta0"));
        let log = PathBuf::from(&args[3]);
        let log2 = log.clone();
        std::panic::set_hook(Box::new(move |p| drop(std::fs::write(&log2, p.to_string()))));
        inside();
        std::fs::write(log, "ok").unwrap();
        return;
    }
    if args.iter().any(|a| a == "--list") {
        return;
    }
    outside();
}

fn outside() {
    let log = std::env::temp_dir().join(format!("islet-portapapeles-{}.txt", std::process::id()));
    unsafe {
        let before = GetClipboardSequenceNumber();
        let original = GetProcessWindowStation().unwrap();
        let all = 0x000F_037F;
        let private = match CreateWindowStationW(None, 0, all, None) {
            Ok(s) => s,
            Err(e) => return println!("omitida: no se pudo crear la estación privada ({e})"),
        };
        SetProcessWindowStation(private).unwrap();
        let name = station_name();
        let desktop = CreateDesktopW(w!("IsletTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x000F_01FF, None);
        SetProcessWindowStation(original).unwrap();
        let desktop = desktop.unwrap();
        assert!(!name.eq_ignore_ascii_case("WinSta0"));

        let exe = std::env::current_exe().unwrap();
        let mut line = wide(&format!("\"{}\" --dentro {name} \"{}\"", exe.display(), log.display()));
        let mut place = wide(&format!("{name}\\IsletTest"));
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(place.as_mut_ptr()), ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, PCWSTR::null(), &si, &mut pi).unwrap();
        let done = WaitForSingleObject(pi.hProcess, 40_000);
        if done != WAIT_OBJECT_0 {
            let _ = TerminateProcess(pi.hProcess, 1);
        }
        let mut code = 0;
        let _ = GetExitCodeProcess(pi.hProcess, &mut code);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        let _ = CloseDesktop(desktop);
        let _ = CloseWindowStation(private);
        let result = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        assert!(done == WAIT_OBJECT_0 && code == 0 && result == "ok", "en {name}: código {code:#x}, {result}");
        println!("portapapeles en {name}: ok; número de secuencia del real: {before} -> {}", GetClipboardSequenceNumber());
    }
}

struct User {
    hwnd: HWND,
    rx: Receiver<Event>,
}
impl User {
    fn pump(&self) {
        let mut m = MSG::default();
        unsafe { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {} }
    }
    fn open(&self) {
        let end = Instant::now() + Duration::from_secs(2);
        while unsafe { OpenClipboard(Some(self.hwnd)) }.is_err() {
            assert!(Instant::now() < end, "portapapeles siempre ocupado");
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn copy(&self, blocks: &[(u32, &[u8])]) {
        self.open();
        unsafe {
            EmptyClipboard().unwrap();
            for (f, d) in blocks {
                let g = GlobalAlloc(GMEM_MOVEABLE, d.len()).unwrap();
                std::ptr::copy_nonoverlapping(d.as_ptr(), GlobalLock(g) as *mut u8, d.len());
                let _ = GlobalUnlock(g);
                SetClipboardData(*f, Some(HANDLE(g.0))).unwrap();
            }
            CloseClipboard().unwrap();
        }
    }
    fn copy_text(&self, s: &str) {
        self.copy(&[(TEXT, &text(s))]);
    }
    fn paste(&self, format: u32) -> Option<Vec<u8>> {
        self.open();
        unsafe {
            let r = GetClipboardData(format).ok().map(|h| {
                let g = HGLOBAL(h.0);
                let v = std::slice::from_raw_parts(GlobalLock(g) as *const u8, GlobalSize(g)).to_vec();
                let _ = GlobalUnlock(g);
                v
            });
            CloseClipboard().unwrap();
            r
        }
    }
    /// Siguiente historial publicado, o None si no hay cambios en `ms`.
    fn next(&self, ms: u64) -> Option<Vec<ClipItem>> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.pump();
            while let Ok(e) = self.rx.try_recv() {
                if let Event::Clipboard(v) = e {
                    return Some(v);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}
fn text(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn inside() {
    let dir = std::env::temp_dir().join(format!("islet-clip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ISLET_DATA", &dir);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
    let u = User { hwnd, rx };
    u.copy_text("previo");
    let s = System::start(Arc::new(move |e| drop(tx.lock().unwrap().send(e))), &Config::default());
    assert!(u.next(400).is_none(), "no se lee lo copiado antes de arrancar");

    // Captura, repetidos y enlaces.
    u.copy_text("uno");
    let v = u.next(2000).expect("texto");
    assert_eq!(v[0].content, ClipContent::Text("uno".into()));
    let uno = v[0].id;
    u.copy_text("uno");
    assert!(u.next(400).is_none(), "repetido");
    u.copy_text("https://ejemplo.mx/");
    assert_eq!(u.next(2000).expect("enlace")[0].content, ClipContent::Link("https://ejemplo.mx/".into()));

    // Privacidad.
    let private = |name: PCWSTR, data: &[u8]| {
        let f = unsafe { RegisterClipboardFormatW(name) };
        u.copy(&[(TEXT, &text("secreto")), (f, data)]);
        assert!(u.next(400).is_none(), "contenido privado");
    };
    private(w!("ExcludeClipboardContentFromMonitorProcessing"), &[0]);
    private(w!("Clipboard Viewer Ignore"), &[0]);
    private(w!("CanIncludeInClipboardHistory"), &0u32.to_le_bytes());

    // Volver a copiar: queda en el portapapeles y no se agrega otra vez.
    s.handle(&Action::CopyClip(uno));
    assert!(u.next(500).is_none(), "CopyClip no se registra");
    assert!(u.paste(TEXT).unwrap().starts_with(&text("uno")));

    // Imagen de 2x1 con texto ausente, ida y vuelta.
    let mut dib = Vec::new();
    for n in [40u32, 2, 1, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
        dib.extend(n.to_le_bytes());
    }
    dib.extend([1, 2, 3, 4, 5, 6, 0, 0]);
    u.copy(&[(DIB, &dib)]);
    let v = u.next(2000).expect("imagen");
    let pixels = Pixels { width: 2, height: 1, data: vec![1, 2, 3, 255, 4, 5, 6, 255] };
    assert_eq!(v[0].content, ClipContent::Image(Arc::new(pixels)));
    let image = v[0].id;
    u.copy_text("dos");
    u.next(2000).expect("dos");
    s.handle(&Action::CopyClip(image));
    assert!(u.next(500).is_none());
    assert_eq!(&u.paste(DIB).unwrap()[40..48], [1, 2, 3, 255, 4, 5, 6, 255]);
    assert!(u.paste(TEXT).is_none());

    // Archivos.
    let mut drop_files = Vec::new();
    for n in [20u32, 0, 0, 0, 1] {
        drop_files.extend(n.to_le_bytes());
    }
    drop_files.extend(text("C:\\ñ uno.txt"));
    drop_files.extend(text("C:\\dos.txt"));
    drop_files.extend([0, 0]);
    u.copy(&[(HDROP, &drop_files)]);
    let v = u.next(2000).expect("archivos");
    assert_eq!(v[0].content, ClipContent::Files(vec!["C:\\ñ uno.txt".into(), "C:\\dos.txt".into()]));
    let files = v[0].id;
    u.copy_text("tres");
    u.next(2000).expect("tres");
    s.handle(&Action::CopyClip(files));
    assert!(u.next(500).is_none());
    assert!(u.paste(HDROP).unwrap().starts_with(&drop_files));
    let effect = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    assert_eq!(u.paste(effect).unwrap()[..4], [1, 0, 0, 0]);

    // Portapapeles ocupado: se reintenta al leer y al escribir.
    u.copy_text("ocupado");
    u.open();
    std::thread::sleep(Duration::from_millis(200));
    unsafe { CloseClipboard().unwrap() };
    let v = u.next(2000).expect("tras estar ocupado");
    assert_eq!(v[0].content, ClipContent::Text("ocupado".into()));
    u.open();
    s.handle(&Action::CopyClip(uno));
    std::thread::sleep(Duration::from_millis(200));
    unsafe { CloseClipboard().unwrap() };
    assert!(u.next(800).is_none());
    assert!(u.paste(TEXT).unwrap().starts_with(&text("uno")));

    // Fijar, quitar, limpiar y apagar.
    s.handle(&Action::PinClip(uno));
    assert!(u.next(1000).unwrap().iter().any(|i| i.id == uno && i.pinned));
    s.handle(&Action::RemoveClip(image));
    assert!(u.next(1000).unwrap().iter().all(|i| i.id != image));
    s.handle(&Action::ClearClips);
    assert_eq!(u.next(1000).unwrap().iter().map(|i| i.id).collect::<Vec<_>>(), [uno]);
    s.handle(&Action::SetClipboardHistory(false));
    assert!(u.next(1000).unwrap().is_empty());
    u.copy_text("apagado");
    assert!(u.next(400).is_none());
    s.handle(&Action::SetClipboardHistory(true));
    assert!(u.next(1000).unwrap().is_empty());
    u.copy_text("encendido");
    assert_eq!(u.next(2000).unwrap().len(), 1);

    // Al cerrar, lo que se puso sigue disponible para pegar.
    let id = {
        u.copy_text("cuatro");
        u.next(2000).unwrap()[1].id
    };
    s.handle(&Action::CopyClip(id));
    u.next(300);
    let at = Instant::now();
    drop(s);
    assert!(at.elapsed() < Duration::from_millis(800), "cierre lento");
    assert!(u.paste(TEXT).unwrap().starts_with(&text("encendido")));
    u.copy(&[]);
    let _ = unsafe { DestroyWindow(hwnd) };
    std::fs::remove_dir_all(&dir).unwrap();
}
