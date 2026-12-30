//! Descargas de los navegadores, por los archivos parciales que dejan en la carpeta Descargas.
//!
//! Windows avisa al crear, renombrar o borrar un archivo; el tamaño, en cambio, no lo anuncia mientras el navegador lo
//! tiene abierto, así que se mide cada segundo solo durante una descarga. El tamaño total no se puede saber desde fuera.
use crate::util::{event, is_set, reset, take, Handle};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

#[derive(Clone, PartialEq)]
pub struct Download {
    pub id: u64,
    /// `None` mientras el navegador no le pone nombre ("Sin confirmar 1234").
    pub name: Option<String>,
    pub bytes: u64,
    /// Bytes por segundo, suavizado.
    pub speed: f64,
    /// Unos segundos sin crecer: en pausa o sin conexión.
    pub stalled: bool,
    pub since: Instant,
}
impl std::fmt::Debug for Download {
    /// Sin nombre, para que no acabe en un registro por descuido.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Download({}, {} B, {:.0} B/s)", self.id, self.bytes, self.speed) }
}
#[derive(Clone, PartialEq)]
pub struct Finished { pub name: String, pub path: PathBuf, pub bytes: u64 }
impl std::fmt::Debug for Finished {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Finished({} B)", self.bytes) }
}

/// La carpeta Descargas de verdad, aunque el usuario la haya movido.
pub fn folder() -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }.ok().map(take).filter(|p| !p.is_empty()).map(PathBuf::from)
}

const PARTIAL: [&str; 5] = [".crdownload", ".part", ".partial", ".opdownload", ".download"];
/// Nombre sin la extensión de parcial, si la tiene.
fn bare(file: &str) -> Option<&str> {
    PARTIAL.iter().find_map(|ext| {
        let cut = file.len().checked_sub(ext.len())?;
        (cut > 0 && file.is_char_boundary(cut) && file[cut..].eq_ignore_ascii_case(ext)).then(|| &file[..cut])
    })
}
/// Nombre para enseñar.
fn shown(folder: &Path, file: &str) -> Option<String> {
    let name = bare(file)?;
    // Chrome, Edge y Opera: "Sin confirmar 123456", en el idioma de cada quien y sin extensión.
    if !name.contains('.') && name.rsplit_once(' ').is_some_and(|(_, n)| n.len() >= 3 && n.bytes().all(|b| b.is_ascii_digit())) { return None; }
    Some(salted(name).filter(|clean| folder.join(clean).exists()).unwrap_or_else(|| name.to_string()))
}
/// Firefox: "libro.Xk3_9aQz.pdf.part", y al lado un "libro.pdf" vacío que reserva el nombre.
fn salted(name: &str) -> Option<String> {
    let (rest, ext) = name.rsplit_once('.')?;
    let (base, salt) = rest.rsplit_once('.')?;
    (salt.len() == 8 && salt.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))).then(|| format!("{base}.{ext}"))
}

#[derive(Debug, PartialEq)]
pub(crate) enum Change { Added(String), Removed(String), From(String), To(String) }
#[derive(Debug, PartialEq)]
pub(crate) enum News { Done(Finished), Cancelled }

/// Sin crecer: se dice que está detenida.
const STALLED: Duration = Duration::from_secs(5);
/// Sin crecer: deja de medirse cada segundo y sale de la lista.
const ASLEEP: Duration = Duration::from_secs(60);
const NAP: Duration = Duration::from_secs(15);
/// Una descarga abandonada ya no se mide. Si se reanuda, igual se avisa al terminar.
const FORGOTTEN: Duration = Duration::from_secs(3600);
const TICK: Duration = Duration::from_secs(1);
/// La hora que se anota en los archivos va un poco atrasada.
const CLOCK: Duration = Duration::from_millis(50);

struct Item { d: Download, file: String, born: SystemTime, measured: Instant, grew: Instant, asleep: bool, next: Instant }
pub(crate) struct Board {
    folder: PathBuf,
    items: Vec<Item>,
    last_id: u64,
    /// Primera mitad de un cambio de nombre: el parcial que está dejando de llamarse así.
    renaming: Option<String>,
}
impl Board {
    pub fn new(folder: PathBuf) -> Self { Self { folder, items: Vec::new(), last_id: 0, renaming: None } }

    /// Lo que ya estaba (al empezar, o si Windows perdió avisos). Un parcial viejo no es una descarga hasta que crece.
    pub fn scan(&mut self, now: Instant) -> Vec<News> {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let Ok(file) = entry.file_name().into_string() else { continue };
            if bare(&file).is_none() || self.find(&file).is_some() { continue; }
            let recent = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age < Duration::from_secs(24 * 3600)));
            if recent { self.add(file, now, true); }
        }
        let missing: Vec<String> = self.items.iter().filter(|i| !self.folder.join(&i.file).exists()).map(|i| i.file.clone()).collect();
        missing.into_iter().filter_map(|f| self.lost(&f)).collect()
    }
    fn find(&self, file: &str) -> Option<usize> { self.items.iter().position(|i| i.file.eq_ignore_ascii_case(file)) }
    fn add(&mut self, file: String, now: Instant, asleep: bool) {
        let Ok(info) = fs::metadata(self.folder.join(&file)) else { return };
        // Safari usaba carpetas ".download".
        if info.is_dir() || self.find(&file).is_some() { return; }
        self.last_id += 1;
        let d = Download { id: self.last_id, name: shown(&self.folder, &file), bytes: info.len(), speed: 0.0, stalled: false, since: now };
        self.items.push(Item { d, file, born: SystemTime::now(), measured: now, grew: now, asleep, next: now + TICK });
    }

    pub fn change(&mut self, change: Change, now: Instant) -> Option<News> {
        match change {
            Change::Added(file) => { if bare(&file).is_some() { self.add(file, now, false); } None }
            Change::Removed(file) => self.lost(&file),
            Change::From(file) => { self.renaming = bare(&file).is_some().then_some(file); None }
            Change::To(file) => {
                let old = self.renaming.take();
                let index = old.as_deref().and_then(|o| self.find(o));
                match (bare(&file).is_some(), index) {
                    (true, Some(i)) => {
                        self.items[i].d.name = shown(&self.folder, &file);
                        self.items[i].file = file;
                        None
                    }
                    // Venía de un nombre temporal cualquiera.
                    (true, None) => { self.add(file, now, false); None }
                    // De parcial a definitivo: terminó, aunque no se le estuviera siguiendo.
                    (false, _) => {
                        old?;
                        if let Some(i) = index { self.items.remove(i); }
                        self.done(file)
                    }
                }
            }
        }
    }
    fn done(&self, name: String) -> Option<News> {
        let path = self.folder.join(&name);
        let bytes = fs::metadata(&path).ok()?.len();
        Some(News::Done(Finished { name, path, bytes }))
    }
    /// Un parcial que ya no está. Algunos programas no lo renombran: copian y borran.
    fn lost(&mut self, file: &str) -> Option<News> {
        let item = self.items.remove(self.find(file)?);
        let whole = bare(&item.file).map(|n| self.folder.join(n)).and_then(|p| fs::metadata(p).ok())
            .is_some_and(|m| m.is_file() && m.len() > 0 && m.len() >= item.d.bytes && [m.modified(), m.created()].into_iter().flatten().any(|t| t + CLOCK >= item.born));
        if whole { return self.done(bare(&item.file)?.to_string()); }
        Some(News::Cancelled)
    }

    /// Mide lo que toca. Devuelve (algo que enseñar cambió, noticias).
    pub fn tick(&mut self, now: Instant) -> (bool, Vec<News>) {
        let (mut changed, mut missing) = (false, Vec::new());
        for item in self.items.iter_mut().filter(|i| i.next <= now) {
            // `metadata` abre el archivo: el tamaño del listado de la carpeta va atrasado mientras se escribe.
            match fs::metadata(self.folder.join(&item.file)) {
                Ok(info) => changed |= item.measure(info.len(), now),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(item.file.clone()),
                Err(_) => item.next = now + TICK,
            }
        }
        self.items.retain(|i| !i.asleep || now - i.grew < FORGOTTEN);
        let news: Vec<News> = missing.into_iter().filter_map(|f| self.lost(&f)).collect();
        (changed || !news.is_empty(), news)
    }
    pub fn next(&self) -> Option<Instant> { self.items.iter().map(|i| i.next).min() }
    pub fn list(&self) -> Vec<Download> { self.items.iter().filter(|i| !i.asleep).map(|i| i.d.clone()).collect() }
}
impl Item {
    fn measure(&mut self, bytes: u64, now: Instant) -> bool {
        let before = (self.d.clone(), self.asleep);
        let secs = (now - self.measured).as_secs_f64().max(0.2);
        let speed = bytes.saturating_sub(self.d.bytes) as f64 / secs;
        if bytes > self.d.bytes {
            // La primera medida, y la primera tras una pausa, no tienen con qué suavizarse.
            self.d.speed = if self.d.speed == 0.0 { speed } else { self.d.speed * 0.6 + speed * 0.4 };
            if self.asleep { self.d.since = now; }
            (self.grew, self.asleep) = (now, false);
        } else { self.d.speed *= 0.6; }
        self.d.stalled = now - self.grew >= STALLED;
        if self.d.stalled { self.d.speed = 0.0; }
        self.asleep |= now - self.grew >= ASLEEP;
        (self.d.bytes, self.measured) = (bytes, now);
        self.next = now + if self.asleep { NAP } else { TICK };
        before != (self.d.clone(), self.asleep) && !(before.1 && self.asleep)
    }
}

/// Avisos de una carpeta. El búfer y `OVERLAPPED` son de Windows mientras haya una lectura pendiente.
pub(crate) struct Folder { dir: Handle, changed: Handle, state: Box<OVERLAPPED>, buffer: Box<[u32; 4096]>, pending: bool }
impl Folder {
    pub fn open(path: &Path) -> Result<Self> {
        // Compartida para todo: vigilarla no debe impedir moverla ni borrarla.
        let dir = unsafe {
            CreateFileW(&HSTRING::from(path), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None)
        }.map(Handle)?;
        let mut folder = Self { dir, changed: event()?, state: Box::default(), buffer: Box::new([0; 4096]), pending: false };
        folder.listen()?;
        Ok(folder)
    }
    pub fn event(&self) -> HANDLE { self.changed.0 }
    fn listen(&mut self) -> Result<()> {
        reset(&self.changed);
        *self.state = OVERLAPPED { hEvent: self.changed.0, ..Default::default() };
        unsafe { ReadDirectoryChangesW(self.dir.0, self.buffer.as_mut_ptr() as _, size_of_val(&*self.buffer) as u32, false, FILE_NOTIFY_CHANGE_FILE_NAME, None, Some(&mut *self.state), None) }?;
        self.pending = true;
        Ok(())
    }
    /// `Ok(None)`: hubo tantos cambios que Windows no pudo anotarlos; hay que mirar la carpeta entera.
    /// `Err`: la carpeta ya no está.
    pub fn read(&mut self) -> Result<Option<Vec<Change>>> {
        if !is_set(self.changed.0) { return Ok(Some(Vec::new())); }
        let mut bytes = 0;
        self.pending = false;
        unsafe { GetOverlappedResult(self.dir.0, &*self.state, &mut bytes, false) }?;
        let words = &self.buffer[..(bytes as usize).div_ceil(4).min(self.buffer.len())];
        let changes = (bytes > 0).then(|| parse(words));
        self.listen()?;
        Ok(changes)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        if !self.pending { return; }
        let mut bytes = 0;
        unsafe {
            let _ = CancelIoEx(self.dir.0, Some(&*self.state));
            // Hasta que Windows no suelta el búfer, no se puede liberar.
            let _ = GetOverlappedResult(self.dir.0, &*self.state, &mut bytes, true);
        }
    }
}
/// Lista de FILE_NOTIFY_INFORMATION: siguiente (bytes), acción, largo del nombre (bytes) y nombre en UTF-16.
fn parse(words: &[u32]) -> Vec<Change> {
    let (mut list, mut at) = (Vec::new(), 0);
    while let Some([next, action, len]) = words.get(at..at + 3) {
        let units = *len as usize / 2;
        let Some(raw) = words.get(at + 3..at + 3 + units.div_ceil(2)) else { break };
        let name = String::from_utf16_lossy(&raw.iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).take(units).collect::<Vec<_>>());
        list.extend(match FILE_ACTION(*action) {
            FILE_ACTION_ADDED => Some(Change::Added(name)),
            FILE_ACTION_REMOVED => Some(Change::Removed(name)),
            FILE_ACTION_RENAMED_OLD_NAME => Some(Change::From(name)),
            FILE_ACTION_RENAMED_NEW_NAME => Some(Change::To(name)),
            _ => None,
        });
        // La cabecera mide 12: un salto menor (0 = el último) no lleva a ninguna parte.
        if *next < 12 { break; }
        at += *next as usize / 4;
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    const S: Duration = Duration::from_secs(1);

    struct Bench { t: Temp, b: Board, now: Instant }
    impl Bench {
        fn new(name: &str) -> Self {
            let t = Temp::new(name);
            Self { b: Board::new(t.0.clone()), t, now: Instant::now() }
        }
        fn write(&self, file: &str, bytes: usize) { fs::write(self.t.0.join(file), vec![7; bytes]).unwrap(); }
        fn add(&mut self, file: &str, bytes: usize) {
            self.write(file, bytes);
            assert_eq!(self.b.change(Change::Added(file.into()), self.now), None);
        }
        fn rename(&mut self, from: &str, to: &str) -> Option<News> {
            fs::rename(self.t.0.join(from), self.t.0.join(to)).unwrap();
            assert_eq!(self.b.change(Change::From(from.into()), self.now), None);
            self.b.change(Change::To(to.into()), self.now)
        }
        fn delete(&mut self, file: &str) -> Option<News> {
            fs::remove_file(self.t.0.join(file)).unwrap();
            self.b.change(Change::Removed(file.into()), self.now)
        }
        fn tick(&mut self, secs: u32) -> (bool, Vec<News>) { self.now += S * secs; self.b.tick(self.now) }
        fn name(&self) -> Option<String> { self.b.list()[0].name.clone() }
    }
    fn done(news: Option<News>) -> (String, u64) { match news { Some(News::Done(f)) => (f.name, f.bytes), other => panic!("{other:?}") } }

    #[test]
    fn chrome_de_principio_a_fin() {
        let mut b = Bench::new("chrome");
        b.add("Sin confirmar 123456.crdownload", 0);
        assert_eq!(b.name(), None);
        assert_eq!(b.rename("Sin confirmar 123456.crdownload", "canción ñ.zip.crdownload"), None);
        assert_eq!((b.name().as_deref(), b.b.list().len()), (Some("canción ñ.zip"), 1));
        b.write("canción ñ.zip.crdownload", 5000);
        assert!(b.tick(1).0);
        assert_eq!((b.b.list()[0].bytes, b.b.list()[0].speed), (5000, 5000.0));
        assert_eq!(done(b.rename("canción ñ.zip.crdownload", "canción ñ.zip")), ("canción ñ.zip".into(), 5000));
        assert!(b.b.list().is_empty() && b.b.next().is_none(), "sin descargas no hay nada que medir");
    }
    #[test]
    fn firefox_reserva_el_nombre() {
        let mut b = Bench::new("firefox");
        b.add("libro.pdf", 0);
        b.add("libro.Xk3_9aQz.pdf.part", 10);
        assert_eq!(b.name().as_deref(), Some("libro.pdf"));
        assert_eq!(b.delete("libro.pdf"), None);
        assert_eq!(done(b.rename("libro.Xk3_9aQz.pdf.part", "libro.pdf")), ("libro.pdf".into(), 10));
        // Cancelar borra los dos; el reservado, vacío, no es una descarga terminada.
        b.write("otro.pdf", 0);
        b.add("otro.pdf.part", 10);
        assert_eq!(b.delete("otro.pdf.part"), Some(News::Cancelled));
    }
    #[test]
    fn copiar_y_borrar_tambien_es_terminar() {
        let mut b = Bench::new("copia");
        b.add("a.iso.partial", 40);
        b.write("a.iso", 40);
        assert_eq!(done(b.delete("a.iso.partial")), ("a.iso".into(), 40));
        b.add("b.iso.partial", 40);
        b.write("b.iso", 3);
        assert_eq!(b.delete("b.iso.partial"), Some(News::Cancelled), "una copia a medias no cuenta");
    }
    #[test]
    fn otros_archivos_no_importan() {
        let mut b = Bench::new("otros");
        b.add("foto.jpg", 10);
        assert_eq!(b.rename("foto.jpg", "foto 2.jpg"), None);
        assert_eq!(b.delete("foto 2.jpg"), None);
        fs::create_dir(b.t.0.join("pagina.download")).unwrap();
        assert_eq!(b.b.change(Change::Added("pagina.download".into()), b.now), None);
        assert_eq!(b.b.change(Change::Added("ya no existe.part".into()), b.now), None);
        assert!(b.b.list().is_empty() && b.b.next().is_none());
        for f in [".part", "x.PART", "x.CrDownload", "ñ.part"] { assert_eq!(bare(f).is_some(), f != ".part", "{f}"); }
    }
    #[test]
    fn velocidad_pausa_y_reanudar() {
        let mut b = Bench::new("pausa");
        b.add("a.zip.crdownload", 0);
        b.write("a.zip.crdownload", 1000);
        b.tick(1);
        b.write("a.zip.crdownload", 3000);
        b.tick(1);
        assert_eq!(b.b.list()[0].speed, 1000.0 * 0.6 + 2000.0 * 0.4);
        for _ in 0..5 { b.tick(1); }
        assert!(b.b.list()[0].stalled && b.b.list()[0].speed == 0.0);
        for _ in 0..55 { b.tick(1); }
        assert!(b.b.list().is_empty());
        assert!(b.b.next().unwrap() > b.now + 10 * S, "detenida se mira poco");
        b.write("a.zip.crdownload", 18_000);
        assert!(b.tick(15).0);
        let d = &b.b.list()[0];
        assert!(!d.stalled && d.speed == 1000.0 && d.since == b.now, "{d:?}");
        b.now += FORGOTTEN;
        b.tick(0);
        b.now += FORGOTTEN;
        b.tick(0);
        assert!(b.b.next().is_none(), "abandonada: ya no se mide");
        assert_eq!(done(b.rename("a.zip.crdownload", "a.zip")).0, "a.zip", "pero si termina, se avisa");
    }
    #[test]
    fn lo_que_ya_estaba_solo_cuenta_si_crece() {
        let mut b = Bench::new("previo");
        b.write("vieja.zip.crdownload", 100);
        b.write("viva.zip.crdownload", 100);
        assert!(b.b.scan(b.now).is_empty() && b.b.list().is_empty());
        b.write("viva.zip.crdownload", 200);
        b.tick(1);
        assert_eq!(b.b.list().len(), 1);
        assert_eq!(b.name().as_deref(), Some("viva.zip"));
        // Se perdieron avisos: una terminó y otra se borró.
        fs::rename(b.t.0.join("viva.zip.crdownload"), b.t.0.join("viva.zip")).unwrap();
        fs::remove_file(b.t.0.join("vieja.zip.crdownload")).unwrap();
        assert_eq!(b.b.scan(b.now).len(), 2);
        assert!(b.b.next().is_none());
    }
    #[test]
    fn varias_a_la_vez() {
        let mut b = Bench::new("varias");
        for f in ["a.part", "b.crdownload", "c.opdownload"] { b.add(f, 1); }
        b.add("a.part", 1);
        assert_eq!(b.b.list().len(), 3);
        fs::remove_file(b.t.0.join("b.crdownload")).unwrap();
        assert_eq!(b.tick(1).1, [News::Cancelled], "se nota aunque no llegue el aviso");
        assert_eq!(b.b.list().len(), 2);
    }
    #[test]
    fn avisos_de_una_carpeta_real() {
        let t = Temp::new("avisos");
        let mut f = Folder::open(&t.0).unwrap();
        assert_eq!(f.read().unwrap(), Some(vec![]));
        fs::write(t.0.join("año 😀.part"), "x").unwrap();
        fs::rename(t.0.join("año 😀.part"), t.0.join("año")).unwrap();
        fs::remove_file(t.0.join("año")).unwrap();
        let (mut seen, until) = (Vec::new(), Instant::now() + 3 * S);
        while seen.len() < 4 && Instant::now() < until {
            crate::util::sleep_on(&[f.event()], Some(until), false);
            seen.extend(f.read().unwrap().unwrap());
        }
        assert_eq!(seen, [Change::Added("año 😀.part".into()), Change::From("año 😀.part".into()), Change::To("año".into()), Change::Removed("año".into())]);
        // Más cambios de los que caben: hay que mirar todo.
        for i in 0..600 { fs::write(t.0.join(format!("{i:0>40}")), "").unwrap(); }
        // La primera lectura ya estaba pedida y trae solo el primer cambio; los demás desbordaron la reserva de Windows.
        assert_eq!(f.read().unwrap().unwrap().len(), 1);
        assert_eq!(f.read().unwrap(), None);
    }
    #[test]
    fn avisos_danados_sin_panico() {
        for words in [&[][..], &[0], &[0, 1, 2], &[8, 1, 400, 0], &[u32::MAX, 1, 0, 0], &[4, 1, 0, 0, 0, 0]] { parse(words); }
        assert!(folder().is_some());
    }
}
