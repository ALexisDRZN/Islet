//! Conversión con el Office instalado, por COM tardío. Siempre una instancia nueva y oculta; nunca se cierra
//! ni se modifica una ventana del usuario. PowerPoint solo admite una instancia: si ya corre, se comparte.
use crate::{err::{Ctx, Fail, Res}, offline, out, targets::{ext, Kind}};
use std::{
    collections::{hash_map::Entry, HashMap}, fs::File, io::Read, mem::ManuallyDrop, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU32, Ordering}, mpsc, Arc, Mutex, OnceLock}, time::{Duration, Instant},
};
use windows::{core::{w, BOOL, BSTR, GUID, HSTRING, PCWSTR, PWSTR}, Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0},
    System::{
        Com::*, ProcessStatus::K32EnumProcesses, Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ},
        Threading::{GetCurrentThreadId, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE},
        Variant::VARIANT,
    },
    UI::WindowsAndMessaging::{EnumWindows, FindWindowW, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, ShowWindowAsync, SW_HIDE, WM_NULL},
}};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum App { Word, Excel, PowerPoint }
static INSTALLED: OnceLock<[bool; 3]> = OnceLock::new();
impl App {
    pub fn known() -> bool { INSTALLED.get().is_some() }
    pub const ALL: [App; 3] = [App::Word, App::Excel, App::PowerPoint];
    fn prog_id(self) -> &'static str { match self { App::Word => "Word.Application", App::Excel => "Excel.Application", App::PowerPoint => "PowerPoint.Application" } }
    fn exe(self) -> &'static str { match self { App::Word => "winword.exe", App::Excel => "excel.exe", App::PowerPoint => "powerpnt.exe" } }
    fn name(self) -> &'static str { match self { App::Word => "Word", App::Excel => "Excel", App::PowerPoint => "PowerPoint" } }
    fn docs(self) -> &'static str { match self { App::Word => "Documents", App::Excel => "Workbooks", App::PowerPoint => "Presentations" } }
    pub fn for_kind(k: Kind) -> Option<App> { match k { Kind::Word | Kind::Pdf => Some(App::Word), Kind::Excel => Some(App::Excel), Kind::PowerPoint => Some(App::PowerPoint), _ => None } }
    /// Está registrado y su ejecutable existe. No lo arranca.
    pub fn installed(self) -> bool {
        INSTALLED.get_or_init(|| App::ALL.map(|a| a.server().is_some()))[self as usize]
    }
    fn clsid(self) -> Option<GUID> {
        let id = HSTRING::from(self.prog_id());
        // SAFETY: cadena válida terminada en cero.
        unsafe { CLSIDFromProgID(&id) }.ok()
    }
    fn server(self) -> Option<PathBuf> {
        let key = HSTRING::from(format!("CLSID\\{{{:?}}}\\LocalServer32", self.clsid()?));
        let mut buf = [0u16; 1024];
        let mut n = size_of_val(&buf) as u32;
        // SAFETY: `n` es el tamaño en bytes del búfer.
        let r = unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &key, PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) };
        if r.0 != 0 { return None; }
        let text = String::from_utf16_lossy(&buf).trim_end_matches('\0').to_owned();
        let end = text.to_lowercase().find(".exe")? + 4;
        Some(PathBuf::from(text[..end].trim_start_matches('"'))).filter(|p| p.is_file())
    }
}

// ---------- IDispatch ----------

/// Un argumento que se omite a propósito no se envía; todos van con nombre o en orden.
struct Obj(IDispatch);
type Deadline = Arc<Shared>;
const EN_US: u32 = 0x409; // Excel falla con otros idiomas si no tiene su paquete.
const BUSY: [u32; 3] = [0x80010001, 0x8001010A, 0x800AC472];

impl Obj {
    fn id(&self, name: &str, args: &[&str]) -> Res<Vec<i32>> {
        let names: Vec<HSTRING> = std::iter::once(&name).chain(args).map(|n| HSTRING::from(*n)).collect();
        let ptrs: Vec<PCWSTR> = names.iter().map(|n| PCWSTR(n.as_ptr())).collect();
        let mut ids = vec![0; ptrs.len()];
        retry(|| {
            // SAFETY: `ptrs` e `ids` tienen la misma longitud y `names` sigue vivo.
            unsafe { self.0.GetIDsOfNames(&GUID::zeroed(), ptrs.as_ptr(), ptrs.len() as u32, EN_US, ids.as_mut_ptr()) }
        })?;
        Ok(ids)
    }
    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: &[(&str, VARIANT)]) -> Res<VARIANT> {
        let named: Vec<&str> = args.iter().map(|a| a.0).filter(|n| !n.is_empty()).collect();
        let mut ids = self.id(name, &named)?;
        let method = ids.remove(0);
        // COM los quiere al revés, con los que llevan nombre delante.
        let (with, without): (Vec<_>, Vec<_>) = args.iter().partition(|a| !a.0.is_empty());
        let mut values: Vec<VARIANT> = with.iter().map(|a| a.1.clone()).chain(without.iter().rev().map(|a| a.1.clone())).collect();
        if flags == DISPATCH_PROPERTYPUT { ids = vec![-3]; } // DISPID_PROPERTYPUT
        let p = DISPPARAMS { rgvarg: values.as_mut_ptr(), rgdispidNamedArgs: if ids.is_empty() { std::ptr::null_mut() } else { ids.as_mut_ptr() }, cArgs: values.len() as u32, cNamedArgs: ids.len() as u32 };
        let mut result = VARIANT::default();
        let mut info = EXCEPINFO::default();
        let r = retry(|| {
            // SAFETY: `values` e `ids` viven durante la llamada; las salidas son locales.
            unsafe { self.0.Invoke(method, &GUID::zeroed(), EN_US, flags, &p, Some(&mut result), Some(&mut info), None) }
        });
        // SAFETY: las cadenas las asignó el servidor y pasan a ser nuestras; se sueltan una sola vez.
        let scode = unsafe {
            ManuallyDrop::drop(&mut info.bstrSource);
            ManuallyDrop::drop(&mut info.bstrDescription);
            ManuallyDrop::drop(&mut info.bstrHelpFile);
            info.scode as u32
        };
        match r { Ok(()) => Ok(result), Err(e) => Err(explain(if e.code().0 as u32 == 0x80020009 { scode } else { e.code().0 as u32 })) }
    }
    fn get(&self, name: &str) -> Res<VARIANT> { self.invoke(name, DISPATCH_PROPERTYGET, &[]) }
    fn child(&self, name: &str) -> Res<Obj> { object(self.get(name)?) }
    fn number(&self, name: &str) -> Res<i32> { Ok(i32::try_from(&self.get(name)?)?) }
    fn set(&self, name: &str, v: impl Into<VARIANT>) -> Res<()> { self.invoke(name, DISPATCH_PROPERTYPUT, &[("", v.into())]).map(drop) }
    fn call(&self, name: &str, args: &[(&str, VARIANT)]) -> Res<VARIANT> { self.invoke(name, DISPATCH_FLAGS(DISPATCH_METHOD.0 | DISPATCH_PROPERTYGET.0), args) }
}
fn object(v: VARIANT) -> Res<Obj> { IDispatch::try_from(&v).map(Obj).map_err(|_| "Office no pudo abrir el documento. Puede estar dañado o protegido.".into()) }
/// Office rechaza llamadas mientras está ocupado; hay que insistir.
fn retry(mut f: impl FnMut() -> windows::core::Result<()>) -> windows::core::Result<()> {
    let start = Instant::now();
    loop {
        match f() {
            Err(e) if BUSY.contains(&(e.code().0 as u32)) && start.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(100)),
            r => return r,
        }
    }
}
/// Sin el texto original del error: puede citar el nombre o el contenido del documento.
fn explain(code: u32) -> Fail {
    match code {
        0x800A1520 | 0x800A1522 | 0x800A1066 => "El documento está protegido con contraseña o no se puede abrir.".into(),
        0x800706BA | 0x800706BE | 0x80010108 | 0x80010007 | 0x80010012 => "Office se cerró durante la conversión.".into(),
        0x80010002 => "Office tardó demasiado.".into(),
        _ => format!("Office no pudo convertir el documento (0x{code:08X}). Puede estar dañado o protegido con contraseña.").into(),
    }
}

// ---------- Procesos y ventanas ----------

struct Process(HANDLE);
// SAFETY: un identificador de proceso se puede usar desde cualquier hilo.
unsafe impl Send for Process {}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: identificador propio, se cierra una vez.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn running(exe: &str) -> Vec<u32> {
    let mut ids = vec![0u32; 8192];
    let mut n = 0;
    // SAFETY: tamaños en bytes de búferes propios.
    unsafe {
        if !K32EnumProcesses(ids.as_mut_ptr(), size_of_val(ids.as_slice()) as u32, &mut n).as_bool() { return Vec::new(); }
        ids.truncate(n as usize / 4);
        ids.retain(|&id| {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return false };
            let p = Process(h);
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok()
                && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase().ends_with(&format!("\\{exe}"))
        });
    }
    ids
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Look { Main, Dialog, Progress }
/// Ventanas principales de un proceso: (identificador, visible, tipo).
fn windows_of(pid: u32) -> Vec<(HWND, bool, Look)> {
    struct Find { pid: u32, found: Vec<(HWND, bool, Look)> }
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> BOOL {
        // SAFETY: `p` apunta al `Find` de la llamada, vivo durante EnumWindows.
        let f = unsafe { &mut *(p.0 as *mut Find) };
        let (mut pid, mut class) = (0, [0u16; 64]);
        // SAFETY: consultas sobre una ventana enumerada.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == f.pid {
                let n = GetClassNameW(h, &mut class).max(0) as usize;
                f.found.push((h, IsWindowVisible(h).as_bool(), look(&String::from_utf16_lossy(&class[..n]))));
            }
        }
        true.into()
    }
    let mut f = Find { pid, found: Vec::new() };
    // SAFETY: `f` vive hasta que EnumWindows termina.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut f as *mut _ as isize)) };
    f.found
}
fn look(class: &str) -> Look {
    if class == "NUIDialog" || class == "#32770" || class.starts_with("bosa_sdm") { Look::Dialog } else if class == "CMsoProgressBarWindow" { Look::Progress } else { Look::Main }
}
/// Una ventana visible que no sea un diálogo significa que el usuario la está usando: ese proceso no se toca.
fn has_windows(pid: u32) -> bool { windows_of(pid).iter().any(|w| w.1 && w.2 == Look::Main) }

#[derive(Default)]
struct Shared { process: Mutex<Option<(u32, Process)>>, thread: AtomicU32, stop: AtomicBool, killed: AtomicBool, /** Instancia del usuario ya en uso. */ foreign: AtomicBool }
impl Shared {
    /// Interrumpe ya lo que esté haciendo Office: termina el proceso que creamos o, si es compartido, cancela la llamada.
    fn abort(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if !self.kill() { self.cancel_call(); }
    }
    /// Solo con una instancia compartida ya lista: cancelar mientras Office arranca dejaría un proceso suelto sin dueño.
    fn cancel_call(&self) {
        if !self.foreign.load(Ordering::Relaxed) { return; }
        // SAFETY: cancela la llamada COM pendiente de un hilo que la habilitó; si ya terminó, falla sin efecto.
        let _ = unsafe { CoCancelCall(self.thread.load(Ordering::Relaxed), 0) };
    }
    fn stopped(&self) -> bool { self.stop.load(Ordering::Relaxed) }
    fn owned(&self) -> Option<u32> { self.process.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.0) }
    /// Word oculto se queda esperando un mensaje que nunca llega al abrir un PDF; WM_NULL no hace nada más que despertarlo.
    fn nudge(&self) {
        // SAFETY: mensaje sin efecto, solo al proceso que creamos.
        if let Some(pid) = self.owned() { for w in windows_of(pid) { let _ = unsafe { PostMessageW(Some(w.0), WM_NULL, Default::default(), Default::default()) }; } }
    }
    /// ¿Nuestra instancia oculta tiene abierto un cuadro de diálogo? Se esconde en cuanto aparece; `seen` recuerda cuáles.
    fn dialog(&self, seen: &mut Vec<isize>) -> bool {
        let Some(pid) = self.owned() else { return false };
        let all = windows_of(pid);
        if all.iter().any(|w| w.1 && w.2 == Look::Main) { return false; }
        for w in all.iter().filter(|w| w.1) {
            // SAFETY: ventana del proceso que creamos.
            let _ = unsafe { ShowWindowAsync(w.0, SW_HIDE) };
            if w.2 == Look::Dialog && !seen.contains(&(w.0.0 as isize)) { seen.push(w.0.0 as isize); }
        }
        all.iter().any(|w| seen.contains(&(w.0.0 as isize)))
    }
    /// Tiempo de CPU consumido, para distinguir un documento pesado de un Office colgado.
    fn cpu(&self) -> Option<Duration> {
        let p = self.process.lock().unwrap_or_else(|e| e.into_inner());
        let mut t = [FILETIME::default(); 4];
        let [a, b, k, u] = &mut t;
        // SAFETY: identificador propio y salidas locales.
        unsafe { GetProcessTimes(p.as_ref()?.1.0, a, b, k, u) }.ok()?;
        let ticks = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        Some(Duration::from_nanos((ticks(&t[2]) + ticks(&t[3])) * 100))
    }
    fn kill(&self) -> bool {
        let p = self.process.lock().unwrap_or_else(|e| e.into_inner());
        let Some((pid, h)) = &*p else { return false };
        // SAFETY: identificador abierto por nosotros sobre el proceso que creamos.
        let done = !has_windows(*pid) && unsafe { TerminateProcess(h.0, 1) }.is_ok();
        if done { self.killed.store(true, Ordering::Relaxed); }
        done
    }
}

// ---------- Sesión ----------

struct Session { app: App, root: Obj, pid: u32, owned: bool, restore: Vec<(&'static str, i32)>, shared: Deadline }
impl Session {
    fn start(app: App, shared: Deadline) -> Res<Self> {
        let missing = || Fail::from(format!("Para esta conversión hace falta {} instalado.", app.name()));
        let clsid = app.clsid().ok_or_else(missing)?;
        let before = running(app.exe());
        // SAFETY: COM está iniciado en este hilo.
        let root = Obj(retry_create(|| unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }).map_err(|_| Fail::from(format!("{} no se pudo iniciar.", app.name())))?);
        let mut s = Self { app, pid: 0, owned: false, restore: Vec::new(), shared, root };
        s.pid = s.find_pid().unwrap_or_else(|| {
            let new: Vec<u32> = running(app.exe()).into_iter().filter(|p| !before.contains(p)).collect();
            if new.len() == 1 { new[0] } else { 0 }
        });
        s.owned = if s.pid != 0 { !before.contains(&s.pid) } else { before.is_empty() };
        if s.owned && s.pid != 0 {
            // SAFETY: solo se pide poder esperar y terminar el proceso que acabamos de crear.
            if let Ok(h) = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, s.pid) } { *s.shared.process.lock().unwrap_or_else(|e| e.into_inner()) = Some((s.pid, Process(h))); }
        }
        s.shared.foreign.store(!s.owned, Ordering::Relaxed);
        // En una instancia compartida se devuelven los valores del usuario al terminar.
        // Macros desactivadas (3) y sin avisos (PowerPoint: ppAlertsNone = 1).
        for (name, value) in [("AutomationSecurity", 3), ("DisplayAlerts", if app == App::PowerPoint { 1 } else { 0 })] {
            if !s.owned { s.restore.push((name, s.root.number(name)?)); }
            s.root.set(name, value)?;
        }
        if s.root.number("AutomationSecurity")? != 3 { return Err("No se pudieron desactivar las macros de Office.".into()); }
        if app == App::Excel { let _ = s.root.set("EnableEvents", false); }
        Ok(s)
    }
    fn find_pid(&self) -> Option<u32> {
        let hwnd = match self.app {
            App::Word => {
                // Word no informa su ventana sin un documento: se le pone un título único y se busca.
                let old = String::from_utf16_lossy(&BSTR::try_from(&self.root.get("Caption").ok()?).ok()?);
                let title = format!("Islet {:?}", GUID::new().ok()?);
                self.root.set("Caption", title.as_str()).ok()?;
                // SAFETY: cadenas constantes o vivas durante la llamada.
                let h = unsafe { FindWindowW(w!("OpusApp"), &HSTRING::from(&title)) }.ok();
                let _ = self.root.set("Caption", old.as_str());
                h?
            }
            App::Excel => HWND(self.root.number("Hwnd").ok()? as isize as *mut _),
            App::PowerPoint => HWND(self.root.number("HWND").ok()? as isize as *mut _),
        };
        let mut pid = 0;
        // SAFETY: si la ventana ya no existe devuelve 0.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (pid != 0).then_some(pid)
    }
    fn convert(&self, src: &Path, to: &Path, docx: bool, stage: &dyn Fn(f32)) -> Res<()> {
        let path = |p: &Path| VARIANT::from(BSTR::from_wide(&p.as_os_str().encode_wide_vec()));
        let docs = self.root.child(self.app.docs())?;
        // Una contraseña cualquiera: si el documento no tiene, se ignora; si tiene, falla en vez de preguntar.
        let bogus = || VARIANT::from("\u{1}islet");
        let yes = || VARIANT::from(true);
        let no = || VARIANT::from(false);
        match self.app {
            App::Word => {
                let mut a = vec![
                    ("FileName", path(src)), ("ConfirmConversions", no()), ("ReadOnly", yes()), ("AddToRecentFiles", no()), ("PasswordDocument", bogus()), ("PasswordTemplate", bogus()),
                    ("Revert", no()), ("Visible", no()), ("OpenAndRepair", no()), ("NoEncodingDialog", yes()),
                ];
                if ext(src) == "txt" { a.push(("Format", 5.into())); a.push(("Encoding", (text_encoding(src)? as i32).into())); }
                let doc = object(docs.call("Open", &a)?)?;
                stage(0.6);
                let r = if self.shared.stopped() { Err(Fail::Cancelled) } else if docx { doc.call("SaveAs2", &[("FileName", path(to)), ("FileFormat", 12.into()), ("AddToRecentFiles", no())]) }
                    else { doc.call("ExportAsFixedFormat", &[("OutputFileName", path(to)), ("ExportFormat", 17.into()), ("OpenAfterExport", no()), ("OptimizeFor", 0.into()), ("CreateBookmarks", 1.into())]) };
                let _ = doc.call("Close", &[("SaveChanges", 0.into())]);
                r.map(drop)
            }
            App::Excel => {
                let book = object(docs.call("Open", &[("Filename", path(src)), ("UpdateLinks", 0.into()), ("ReadOnly", yes()), ("Password", bogus()), ("WriteResPassword", bogus()), ("IgnoreReadOnlyRecommended", yes()), ("Notify", no()), ("AddToMru", no())])?)?;
                stage(0.6);
                let r = if self.shared.stopped() { Err(Fail::Cancelled) } else { book.call("ExportAsFixedFormat", &[("Type", 0.into()), ("Filename", path(to)), ("Quality", 0.into()), ("OpenAfterPublish", no())]) };
                let _ = book.call("Close", &[("SaveChanges", no())]);
                r.map(drop).map_err(|e| if e == explain(0x800A03EC) { "Excel no pudo crear el PDF: el libro puede estar vacío o la PC no tiene ninguna impresora instalada.".into() } else { e })
            }
            App::PowerPoint => {
                // ReadOnly = -1, Untitled = 0, WithWindow = 0.
                let deck = object(docs.call("Open", &[("FileName", path(src)), ("ReadOnly", (-1).into()), ("Untitled", 0.into()), ("WithWindow", 0.into())])?)?;
                stage(0.6);
                let r = if self.shared.stopped() { Err(Fail::Cancelled) } else { deck.call("SaveCopyAs", &[("FileName", path(to)), ("FileFormat", 32.into())]) };
                let _ = deck.set("Saved", -1);
                let _ = deck.call("Close", &[]);
                r.map(drop)
            }
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        for (n, v) in std::mem::take(&mut self.restore) { let _ = self.root.set(n, v); }
        if self.shared.killed.load(Ordering::Relaxed) || !self.owned { return; }
        // Si el usuario abrió algo que cayó en nuestra instancia, se le deja con sus opciones normales.
        let left = self.root.child(self.app.docs()).and_then(|d| d.number("Count")).unwrap_or(0);
        if left > 0 || (self.pid != 0 && has_windows(self.pid)) {
            let _ = self.root.set("AutomationSecurity", 1);
            let _ = self.root.set("DisplayAlerts", if self.app == App::PowerPoint { 2 } else { -1 });
            if self.app == App::Excel { let _ = self.root.set("EnableEvents", true); }
            let _ = self.root.set("Visible", if self.app == App::PowerPoint { VARIANT::from(-1) } else { true.into() });
            *self.shared.process.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        let args: &[(&str, VARIANT)] = if self.app == App::Word { &[("SaveChanges", VARIANT::from(0))] } else { &[] };
        let _ = self.root.call("Quit", args);
    }
}
trait Wide { fn encode_wide_vec(&self) -> Vec<u16>; }
impl Wide for std::ffi::OsStr { fn encode_wide_vec(&self) -> Vec<u16> { std::os::windows::ffi::OsStrExt::encode_wide(self).collect() } }
fn retry_create(mut f: impl FnMut() -> windows::core::Result<IDispatch>) -> windows::core::Result<IDispatch> {
    let mut last = None;
    for _ in 0..3 {
        match f() { Ok(v) => return Ok(v), Err(e) => last = Some(e) }
        std::thread::sleep(Duration::from_millis(700));
    }
    Err(last.unwrap_or_else(windows::core::Error::empty))
}

/// Página de códigos para abrir un .txt: UTF-8/16 si se reconoce; si no, la occidental de Windows.
fn text_encoding(p: &Path) -> Res<u32> {
    let mut b = Vec::new();
    File::open(p)?.take(1 << 20).read_to_end(&mut b)?;
    Ok(guess(&b))
}
fn guess(b: &[u8]) -> u32 {
    if b.starts_with(&[0xFF, 0xFE]) { return 1200; }
    if b.starts_with(&[0xFE, 0xFF]) { return 1201; }
    match std::str::from_utf8(b) { Ok(_) => 65001, Err(e) if e.error_len().is_none() => 65001, Err(_) => 1252 }
}

/// Descarta contraseñas y archivos falsos sin arrancar Office.
pub(crate) fn precheck(src: &Path) -> Res<()> {
    let mut b = Vec::new();
    let mut f = File::open(src)?;
    f.by_ref().take(8).read_to_end(&mut b)?;
    let (zip, ole) = (b.starts_with(b"PK"), b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    let bad = Err("El documento está dañado o no es del tipo que indica su nombre.".into());
    match ext(src).as_str() {
        // Un docx/xlsx/pptx cifrado va dentro de un contenedor OLE.
        "docx" | "xlsx" | "pptx" if ole => Err("El documento está protegido con contraseña. Quítasela y vuelve a intentarlo.".into()),
        "docx" | "xlsx" | "pptx" | "odt" if !zip => bad,
        "ppt" if !ole && !zip => bad,
        _ => Ok(()),
    }
}

// ---------- Hilo anfitrión ----------

enum Reply { Stage(f32), Done(Res<()>) }
/// `_work` mantiene viva la carpeta temporal mientras Office la use, aunque el trabajo ya se haya cancelado.
struct Task { src: PathBuf, to: PathBuf, docx: bool, reply: mpsc::Sender<Reply>, _work: Arc<out::Work> }
struct Host { tx: Option<mpsc::Sender<Task>>, shared: Deadline, thread: Option<std::thread::JoinHandle<()>> }
impl Host {
    fn start(app: App) -> Res<Self> {
        let (tx, rx) = mpsc::channel::<Task>();
        let shared = Deadline::default();
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("islet-office".into()).spawn(move || {
            let _com = crate::wic::Com::new();
            // SAFETY: hilo propio; permite que otro cancele sus llamadas.
            unsafe { let _ = CoEnableCallCancellation(None); s.thread.store(GetCurrentThreadId(), Ordering::Relaxed); }
            let mut session: Option<Session> = None;
            for t in rx {
                let stage = |f| { let _ = t.reply.send(Reply::Stage(f)); };
                let r = match &session { Some(_) => Ok(()), None => Session::start(app, s.clone()).map(|n| session = Some(n)) };
                stage(0.3);
                if s.stopped() { break; }
                let r = r.and_then(|()| session.as_ref().ok_or(Fail::from("Office no se pudo iniciar."))?.convert(&t.src, &t.to, t.docx, &stage));
                // Con la instancia caída la siguiente conversión arranca otra.
                if session.as_ref().is_some_and(|s| s.root.get("Version").is_err()) { session = None; }
                let _ = t.reply.send(Reply::Done(r));
            }
        })?;
        Ok(Self { tx: Some(tx), shared, thread: Some(thread) })
    }
    fn close(&mut self) {
        self.tx = None;
        // Cierre ordenado: Quit y, si el proceso que creamos se queda colgado y sin ventanas, terminarlo.
        let start = Instant::now();
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) && start.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(20)); }
        let gone = |ms| self.shared.process.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            // SAFETY: identificador propio y abierto.
            .is_none_or(|(_, h)| unsafe { WaitForSingleObject(h.0, ms) } == WAIT_OBJECT_0);
        if !gone(if self.shared.killed.load(Ordering::Relaxed) { 1_000 } else if self.shared.stopped() { 5_000 } else { 10_000 }) { self.shared.kill(); }
        if self.thread.as_ref().is_some_and(|t| t.is_finished()) { let _ = self.thread.take().map(|t| t.join()); }
    }
}
impl Drop for Host { fn drop(&mut self) { self.close(); } }
/// Tras cancelar, deja que Office acabe su paso y se cierre bien: terminarlo de golpe haría que la próxima vez ofreciera
/// «recuperar» el documento. Solo se fuerza si no responde o si Islet se está cerrando.
fn retire(mut h: Host, hurry: Arc<AtomicBool>) {
    h.shared.stop.store(true, Ordering::Relaxed);
    h.shared.cancel_call();
    h.tx = None;
    let (start, mut seen) = (Instant::now(), Vec::new());
    while h.thread.as_ref().is_some_and(|t| !t.is_finished()) {
        h.shared.nudge();
        h.shared.dialog(&mut seen);
        // Mientras arranca todavía no se sabe qué proceso es: se le da más tiempo para poder cerrarlo.
        let known = h.shared.owned().is_some() || h.shared.foreign.load(Ordering::Relaxed);
        if start.elapsed() > Duration::from_secs(if hurry.load(Ordering::Relaxed) && known { 3 } else { 45 }) {
            h.shared.abort();
            // Si el hilo sigue atrapado en Office, se abandona.
            std::thread::sleep(Duration::from_secs(1));
            if h.thread.as_ref().is_some_and(|t| !t.is_finished()) { h.thread = None; }
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Reutiliza la misma instancia mientras haya documentos seguidos. `idle` la cierra.
#[derive(Default)]
pub(crate) struct Office { hosts: HashMap<App, Host>, retired: Vec<(App, std::thread::JoinHandle<()>)>, hurry: Arc<AtomicBool> }
impl Drop for Office {
    fn drop(&mut self) {
        self.hurry.store(true, Ordering::Relaxed);
        self.hosts.clear();
        for (_, t) in self.retired.drain(..) { let _ = t.join(); }
    }
}
impl Office {
    pub fn idle(&mut self) { self.hosts.clear(); }
    pub fn convert(&mut self, app: App, src: &Path, work: &Arc<out::Work>, docx: bool, ctx: &Ctx) -> Res<()> {
        if !app.installed() { return Err(format!("Para esta conversión hace falta {} instalado.", app.name()).into()); }
        precheck(src)?;
        let start = Instant::now();
        // Office no pasa de unos 255 caracteres por ruta: en una carpeta muy profunda trabaja en la temporal del usuario.
        let near = if work.path("").as_os_str().encode_wide_vec().len() > 180 { Arc::new(out::Work::new(&std::env::temp_dir())?) } else { work.clone() };
        let to = output_name(&near, docx);
        let mut tries = 0;
        loop {
            tries += 1;
            let r = copy(src, &near, tries, ctx).and_then(|from| self.once(app, &from, &to, &near, docx, start, ctx));
            match r {
                // Word falla o se cuelga de vez en cuando al abrir un PDF; con otra instancia sale bien.
                Err(Fail::Msg(_)) if docx && tries < 4 && start.elapsed() < ctx.opts.office_timeout => { ctx.check()?; self.idle(); let _ = std::fs::remove_file(&to); }
                Ok(()) if !Arc::ptr_eq(&near, work) => { std::fs::copy(&to, output_name(work, docx))?; return Ok(()); }
                r => return r,
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn once(&mut self, app: App, src: &Path, to: &Path, work: &Arc<out::Work>, docx: bool, start: Instant, ctx: &Ctx) -> Res<()> {
        self.hosts.retain(|a, h| *a == app && !h.shared.stopped());
        // PowerPoint es una sola instancia: hay que esperar a que la cancelada termine de cerrarse.
        while let Some(i) = self.retired.iter().position(|r| r.1.is_finished() || (r.0 == app && app == App::PowerPoint)) {
            while !self.retired[i].1.is_finished() { ctx.check()?; std::thread::sleep(Duration::from_millis(40)); }
            let _ = self.retired.swap_remove(i).1.join();
        }
        let host: &Host = match self.hosts.entry(app) { Entry::Occupied(e) => e.into_mut(), Entry::Vacant(e) => e.insert(Host::start(app)?) };
        let (reply, rx) = mpsc::channel();
        ctx.progress(0.05)?;
        host.tx.as_ref().and_then(|tx| tx.send(Task { src: src.to_owned(), to: to.to_owned(), docx, reply, _work: work.clone() }).ok()).ok_or("Office no se pudo iniciar.")?;
        let mut why = None;
        let (mut aborted, mut dialogs) = (start, Vec::new());
        let (mut cpu, mut active) = (Duration::ZERO, Instant::now());
        loop {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(Reply::Stage(f)) => (ctx.report)(f),
                Ok(Reply::Done(r)) => {
                    if let Some(e) = why { return Err(e); }
                    r?;
                    if !to.metadata().is_ok_and(|m| m.len() > 0) { return Err("Office no creó el archivo.".into()); }
                    return ctx.progress(1.0);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(why.unwrap_or_else(|| "Office se cerró durante la conversión.".into())),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if app == App::Word { host.shared.nudge(); }
            if why.is_none() {
                if let Some(now) = host.shared.cpu() { if now > cpu + Duration::from_millis(50) { cpu = now; active = Instant::now(); } } else { active = Instant::now(); }
                if ctx.check().is_err() {
                    if let Some(h) = self.hosts.remove(&app) {
                        let hurry = self.hurry.clone();
                        if let Ok(t) = std::thread::Builder::new().name("islet-office-fin".into()).spawn(move || retire(h, hurry)) { self.retired.push((app, t)); }
                    }
                    return Err(Fail::Cancelled);
                }
                if start.elapsed() > ctx.opts.office_timeout || (docx && active.elapsed() > STUCK) { why = Some(format!("{} tardó demasiado y se canceló.", app.name()).into()); }
                // Un diálogo de avance gasta CPU; una pregunta se queda quieta.
                else if host.shared.dialog(&mut dialogs) && active.elapsed() > Duration::from_secs(3) { why = Some(format!("{} necesita preguntar algo sobre este documento. Ábrelo en {} y expórtalo desde ahí.", app.name(), app.name()).into()); }
                if why.is_some() { host.shared.abort(); aborted = Instant::now(); }
            } else if aborted.elapsed() > Duration::from_secs(10) {
                // El hilo quedó atrapado en Office: se abandona para no bloquear la cola.
                if let Some(mut h) = self.hosts.remove(&app) { h.thread = None; }
                return Err(why.unwrap_or(Fail::Cancelled));
            }
        }
    }
}
/// Word sin gastar CPU durante este tiempo mientras lee un PDF: está colgado.
const STUCK: Duration = Duration::from_secs(15);
/// Office trabaja sobre una copia con el mismo nombre dentro de la carpeta temporal: así no deja archivos `~$` junto al original
/// y, si se cuelga, no lo marca como dañado (Word avisaría al usuario la próxima vez que lo abriera). A la copia se le quita
/// además lo que Office iría a buscar a internet.
fn copy(src: &Path, work: &out::Work, n: u32, ctx: &Ctx) -> Res<PathBuf> {
    let dir = work.path(&format!("o{n}"));
    let mut to = dir.join(src.file_name().unwrap_or_default());
    if to.as_os_str().encode_wide_vec().len() > 240 { to = dir.join("documento").with_extension(ext(src)); }
    std::fs::create_dir(&dir)?;
    std::fs::copy(src, &to)?;
    if !matches!(ext(src).as_str(), "pdf" | "txt") && offline::isolate(&to)? { (ctx.note)(format!("{} enlaza contenido de internet o de otro equipo que no se cargó.", src.file_name().unwrap_or_default().to_string_lossy())); }
    Ok(to)
}
fn output_name(dir: &out::Work, docx: bool) -> PathBuf { dir.path(if docx { "documento.docx" } else { "documento.pdf" }) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codificacion() {
        assert_eq!(guess("año".as_bytes()), 65001);
        assert_eq!(guess(&"añ".as_bytes()[..2]), 65001); // cortado a mitad de letra
        assert_eq!(guess(b"a\xF1o."), 1252);
        assert_eq!(guess(b"\xFF\xFEa\0"), 1200);
    }
    #[test]
    fn distingue_dialogos() {
        for c in ["NUIDialog", "#32770", "bosa_sdm_msword"] { assert_eq!(look(c), Look::Dialog); }
        for c in ["OpusApp", "XLMAIN", "PPTFrameClass"] { assert_eq!(look(c), Look::Main); }
        assert_eq!(look("CMsoProgressBarWindow"), Look::Progress);
    }
    #[test]
    fn descarta_sin_abrir_office() {
        let d = std::env::temp_dir().join(format!("islet-pre-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = |n: &str, b: &[u8]| { let p = d.join(n); std::fs::write(&p, b).unwrap(); precheck(&p) };
        assert!(matches!(f("a.docx", &[0xD0, 0xCF, 0x11, 0xE0, 0]), Err(Fail::Msg(m)) if m.contains("contraseña")));
        assert!(matches!(f("b.xlsx", b"hola"), Err(Fail::Msg(m)) if m.contains("dañado")));
        assert!(f("c.docx", b"PK\x03\x04").is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }
}
