//! Estante: rutas guardadas en shelf.json. Nunca mueve ni borra los archivos originales.
use crate::util::{load_json, wide, write_atomic, Worker};
use islet_core::{Event, Pixels, ShelfItem, Sink};
use serde::{Deserialize, Serialize};
use std::{
    path::{Component, Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::*,
        Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW},
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

const MAX_ITEMS: usize = 200;
/// Lado del icono en píxeles: 48 lógicos a escala 200 %.
const ICON_SIZE: i32 = 96;
const RECHECK: Duration = Duration::from_secs(30);

pub enum Cmd {
    Add(Vec<PathBuf>),
    Open(u64),
    Reveal(u64),
    Remove(u64),
    Clear,
    Stop,
}

pub struct Shelf {
    tx: Sender<Cmd>,
    worker: Worker,
}
impl Shelf {
    pub fn start(sink: Sink, file: PathBuf) -> Self {
        let (tx, rx) = channel();
        Self { tx, worker: Worker::spawn("shelf", move || run(sink, file, rx)) }
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn stop(&self) {
        self.send(Cmd::Stop);
    }
    pub fn finish(&mut self, deadline: Instant) {
        self.worker.finish(deadline);
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    paths: Vec<String>,
    /// Número de serie del volumen de cada ruta, en el mismo orden: la letra E: puede ser hoy otra memoria.
    #[serde(default)]
    volumes: Vec<Option<u32>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Presence {
    Here,
    Gone,
    /// La memoria USB o la red no está: se conserva guardado, pero no se muestra.
    Offline,
}
fn volume(p: &Path) -> Option<u32> {
    let file = wide(p);
    let mut root = [0u16; 512];
    let mut serial = 0;
    unsafe {
        GetVolumePathNameW(PCWSTR(file.as_ptr()), &mut root).ok()?;
        GetVolumeInformationW(PCWSTR(root.as_ptr()), None, Some(&mut serial), None, None, None).ok()?;
    }
    Some(serial)
}
/// `serial`: el volumen donde estaba cuando se agregó, si se supo.
fn presence(p: &Path, serial: Option<u32>) -> Presence {
    if let (Some(then), Some(now)) = (serial, volume(p)) {
        if then != now {
            return Presence::Offline;
        }
    }
    match p.try_exists() {
        Ok(true) => Presence::Here,
        Err(_) => Presence::Offline,
        Ok(false) => {
            let root: PathBuf = p.components().take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).collect();
            if root.exists() {
                Presence::Gone
            } else {
                Presence::Offline
            }
        }
    }
}

struct Entry {
    item: ShelfItem,
    volume: Option<u32>,
    here: bool,
}
/// Lo último agregado va primero.
struct Store {
    entries: Vec<Entry>,
    last_id: u64,
    /// false: el archivo existe pero no se dejó leer, así que no se escribe encima.
    writable: bool,
    /// Se averiguó el volumen de algo que no lo traía.
    learned: bool,
}
impl Store {
    fn load(file: &Path) -> Self {
        let (saved, writable) = load_json::<Saved>(file);
        let mut s = Self { entries: Vec::new(), last_id: 0, writable, learned: false };
        let volumes = saved.volumes.into_iter().chain(std::iter::repeat(None));
        let list: Vec<_> = saved.paths.into_iter().zip(volumes).collect();
        for (p, v) in list.into_iter().rev() {
            s.add(PathBuf::from(p), true, v);
        }
        s
    }
    /// `saved`: viene del archivo, así que se acepta aunque su unidad no esté conectada.
    fn add(&mut self, path: PathBuf, saved: bool, serial: Option<u32>) -> bool {
        if !path.is_absolute() {
            return false;
        }
        let Ok(path) = std::path::absolute(path) else { return false };
        let state = presence(&path, serial);
        if state == Presence::Gone || (state == Presence::Offline && !saved) {
            return false;
        }
        let key = path.as_os_str().to_string_lossy().to_lowercase();
        if self.entries.len() >= MAX_ITEMS || self.entries.iter().any(|e| e.item.path.as_os_str().to_string_lossy().to_lowercase() == key) {
            return false;
        }
        self.last_id += 1;
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let item = ShelfItem { id: self.last_id, is_dir: path.is_dir(), name, path, icon: None };
        let here = state == Presence::Here;
        let volume = serial.or_else(|| volume(&item.path).filter(|_| here));
        self.learned |= volume != serial;
        self.entries.insert(0, Entry { item, volume, here });
        true
    }
    /// Quita lo borrado y actualiza lo desconectado. true si algo cambió.
    fn refresh(&mut self) -> bool {
        let mut changed = false;
        self.entries.retain_mut(|e| {
            let p = presence(&e.item.path, e.volume);
            if p == Presence::Gone {
                changed = true;
                return false;
            }
            let here = p == Presence::Here;
            changed |= here != e.here;
            e.here = here;
            if here && e.volume.is_none() {
                e.volume = volume(&e.item.path);
                changed |= e.volume.is_some();
            }
            true
        });
        changed
    }
    fn remove(&mut self, id: u64) -> bool {
        let n = self.entries.len();
        self.entries.retain(|e| e.item.id != id);
        n != self.entries.len()
    }
    fn visible(&self) -> Vec<ShelfItem> {
        self.entries.iter().filter(|e| e.here).map(|e| e.item.clone()).collect()
    }
    /// false: no se pudo; conviene reintentar.
    fn save(&self, file: &Path) -> bool {
        let (paths, volumes) = self.entries.iter().filter_map(|e| Some((e.item.path.to_str()?.to_owned(), e.volume))).unzip();
        !self.writable || serde_json::to_vec_pretty(&Saved { paths, volumes }).is_ok_and(|b| write_atomic(file, &b).is_ok())
    }
    fn path(&self, id: u64) -> Option<PathBuf> {
        self.entries.iter().find(|e| e.item.id == id).map(|e| e.item.path.clone())
    }
    fn load_icons(&mut self) -> bool {
        let missing: Vec<_> = self.entries.iter_mut().filter(|e| e.here && e.item.icon.is_none()).collect();
        if missing.is_empty() {
            return false;
        }
        let _com = Com::new();
        let mut any = false;
        for e in missing {
            e.item.icon = shell_icon(&e.item.path, ICON_SIZE).map(Arc::new);
            any |= e.item.icon.is_some();
        }
        any
    }
}

fn run(sink: Sink, file: PathBuf, rx: Receiver<Cmd>) {
    let mut store = Store::load(&file);
    let publish = |store: &mut Store| {
        // Primero los nombres; los iconos pueden tardar.
        sink(Event::Shelf(store.visible()));
        if store.load_icons() {
            sink(Event::Shelf(store.visible()));
        }
    };
    publish(&mut store);
    // Lo guardado por una versión anterior aún no trae su volumen.
    let mut unsaved = store.learned;
    loop {
        let wait = if unsaved { Duration::from_secs(3) } else if store.entries.is_empty() { Duration::from_secs(3600) } else { RECHECK };
        let changed = match rx.recv_timeout(wait) {
            Ok(Cmd::Add(paths)) => {
                let mut any = store.refresh();
                // Al revés para conservar el orden en que se soltaron.
                for p in paths.into_iter().rev() {
                    any |= store.add(p, false, None);
                }
                any
            }
            Ok(Cmd::Remove(id)) => store.remove(id),
            Ok(Cmd::Clear) => {
                store.entries.clear();
                true
            }
            Ok(Cmd::Open(id)) => {
                if let Some(p) = store.path(id) {
                    launch(move || open(&p));
                }
                store.refresh()
            }
            Ok(Cmd::Reveal(id)) => {
                if let Some(p) = store.path(id) {
                    launch(move || reveal(&p));
                }
                store.refresh()
            }
            Err(RecvTimeoutError::Timeout) => store.refresh(),
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
        };
        if changed || unsaved {
            unsaved = !store.save(&file);
        }
        if changed {
            publish(&mut store);
        }
    }
}

/// En un hilo suelto: Windows puede mostrar un diálogo ("¿con qué abrirlo?") y quedarse esperando.
fn launch(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("islet-open".into()).spawn(move || {
        let _com = Com::new();
        f();
    });
}

struct Com(bool);
impl Com {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Lo abre con su programa. No bloquea.
pub fn open_file(path: PathBuf) {
    launch(move || open(&path));
}
/// Muestra el archivo o la carpeta en el Explorador. No bloquea.
pub fn reveal_file(path: PathBuf) {
    launch(move || reveal(&path));
}

fn open(path: &Path) {
    let file = wide(path);
    let dir = path.parent().map(wide);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // El hilo termina enseguida: que la orden acabe antes de volver.
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // Si falla, el propio Windows avisa al usuario.
    let _ = unsafe { ShellExecuteExW(&mut info) };
}

fn reveal(path: &Path) {
    let file = wide(path);
    unsafe {
        let mut pidl = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(file.as_ptr()), None, &mut pidl, 0, None).is_ok() {
            let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
            CoTaskMemFree(Some(pidl as _));
        }
    }
}

/// Icono del Explorador. Solo el icono, no la miniatura: no abre ni descarga el archivo.
pub fn shell_icon(path: &Path, size: i32) -> Option<Pixels> {
    let file = wide(path);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(file.as_ptr()), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY).ok()?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

fn bitmap_pixels(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&raw mut b as _)) == 0 {
            return None;
        }
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
            return None;
        }
        // Alto negativo: filas de arriba abajo.
        let bmi = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut info = BITMAPINFO { bmiHeader: bmi, ..Default::default() };
        let mut data = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(data.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines != h {
            return None;
        }
        // Los iconos llegan con alfa sin premultiplicar, y algunas extensiones lo entregan ya premultiplicado.
        // Un color mayor que su alfa delata lo primero (con margen por redondeo).
        let any = data.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        let straight = data.as_chunks::<4>().0.iter().any(|p| p[..3].iter().any(|c| *c > p[3].saturating_add(2)));
        crate::formats::fix_alpha(&mut data, any, straight);
        Some(Pixels { width: w as u32, height: h as u32, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;

    #[test]
    fn guarda_y_recupera_sin_repetir() {
        let t = Temp::new("estante");
        let (a, b, json) = (t.0.join("a.txt"), t.0.join("b ñ.txt"), t.0.join("shelf.json"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        let mut s = Store::load(&json);
        assert!(s.add(a.clone(), false, None));
        assert!(s.add(b.clone(), false, None));
        assert!(!s.add(PathBuf::from(a.to_str().unwrap().to_uppercase()), false, None), "misma ruta en mayúsculas");
        assert!(!s.add(t.0.join("no-existe"), false, None));
        assert!(!s.add(PathBuf::from("relativa.txt"), false, None));
        assert!(s.add(t.0.clone(), false, None));
        s.save(&json);

        std::fs::remove_file(&a).unwrap();
        let s = Store::load(&json);
        let v = s.visible();
        assert_eq!(v.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), [t.0.clone(), b]);
        assert!(v[0].is_dir && !v[1].is_dir);
        assert_eq!(v[1].name, "b ñ.txt");
    }
    #[test]
    fn quitar_no_toca_el_archivo_y_refrescar_nota_borrados() {
        let t = Temp::new("estante2");
        let (a, b) = (t.0.join("a.txt"), t.0.join("b.txt"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "1").unwrap();
        let mut s = Store::load(&t.0.join("shelf.json"));
        s.add(a.clone(), false, None);
        s.add(b.clone(), false, None);
        assert!(!s.refresh());
        assert!(s.remove(1) && !s.remove(1));
        assert!(a.exists());
        std::fs::remove_file(&b).unwrap();
        assert!(s.refresh());
        assert!(s.visible().is_empty());
    }
    #[test]
    fn unidad_desconectada_se_conserva_oculta() {
        let Some(letter) = ('D'..='Z').rev().find(|c| !Path::new(&format!("{c}:\\")).exists()) else { return };
        let mut s = Store { entries: Vec::new(), last_id: 0, writable: true, learned: false };
        let p = PathBuf::from(format!("{letter}:\\x.txt"));
        assert!(!s.add(p.clone(), false, None));
        assert!(s.add(p, true, None));
        assert!(!s.refresh());
        assert_eq!((s.entries.len(), s.visible().len()), (1, 0));
    }
    /// Otra memoria tomó la letra: lo de la primera se conserva oculto y vuelve con ella.
    #[test]
    fn otra_memoria_en_la_misma_letra() {
        let t = Temp::new("volumen");
        let (a, b, json) = (t.0.join("a.txt"), t.0.join("b.txt"), t.0.join("shelf.json"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "1").unwrap();
        let mut s = Store::load(&json);
        assert!(s.add(a, false, None) && s.add(b.clone(), false, None));
        let real = s.entries[0].volume;
        assert!(real.is_some());
        s.entries[0].volume = real.map(|v| v ^ 1);
        std::fs::remove_file(&b).unwrap();
        assert!(s.refresh());
        assert!(s.save(&json));
        let mut s = Store::load(&json);
        assert_eq!((s.entries.len(), s.visible().len()), (2, 1));
        std::fs::write(&b, "1").unwrap();
        assert!(!s.refresh(), "un archivo igual en otro volumen no es el mismo");
        s.entries[0].volume = real;
        assert!(s.refresh() && s.visible().len() == 2);
        // El formato anterior, sin volúmenes, se sigue leyendo.
        std::fs::write(&json, serde_json::to_vec(&serde_json::json!({ "paths": [b] })).unwrap()).unwrap();
        assert!(Store::load(&json).entries[0].volume.is_some());
    }
    #[test]
    fn icono_del_shell() {
        let t = Temp::new("icono");
        let f = t.0.join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let _com = Com::new();
        for p in [&f, &t.0, &std::env::current_exe().unwrap()] {
            let i = shell_icon(p, ICON_SIZE).unwrap();
            assert_eq!((i.width, i.height, i.data.len()), (96, 96, 96 * 96 * 4));
            assert!(i.data.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
            assert!(i.data.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|c| *c <= p[3].saturating_add(2))), "alfa premultiplicado");
        }
    }
}
