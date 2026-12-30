//! Índice de programas del menú Inicio, incluidos los de la Tienda, con iconos bajo demanda.
//!
//! `shell:AppsFolder` es la lista que usa el propio menú Inicio: ya reúne accesos directos y apps de la Tienda, con el
//! nombre en el idioma del usuario. Un hilo la lee, la vuelve a leer cuando cambia y duerme el resto del tiempo.
use crate::calc::Decimal;
use crate::programs::{identity, processes, stem};
use crate::query::{query, Answer, Command, Context};
use crate::search::Key;
use crate::util::{self, event, is_set, join, lock, pump, reset, signal, sleep_on, take, Com, Handle};
use islet_core::{files, Pixels};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Foundation::{HANDLE, PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Identificador dentro de `shell:AppsFolder`; estable entre arranques.
    pub id: String,
    pub name: String,
    /// Ruta del programa; vacía en las apps de la Tienda.
    pub target: String,
    /// Argumentos del acceso directo.
    pub arguments: String,
    key: Key,
    exe: Key,
}
impl App {
    pub fn new(id: String, name: String, target: String, arguments: String) -> Self {
        let (key, exe) = (Key::new(&name), Key::new(stem(&target)));
        Self { id, name, target, arguments, key, exe }
    }
    /// `true`: viene de la Tienda (o está empaquetada).
    pub fn is_store(&self) -> bool { self.target.is_empty() && self.id.contains('!') }
    /// También responde al nombre de su archivo ("winword"), con menos peso.
    pub(crate) fn score(&self, query: &Key) -> f32 { self.key.score(query).max(self.exe.score(query) - 12.0) }
}

/// Cuántas veces y cuándo se abrió cada programa desde Islet. Es lo único que se guarda, en `programas.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Usage(HashMap<String, Used>);
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Used { weight: f32, last: u64 }
impl Usage {
    /// Cada dos semanas sin usarse, un programa pesa la mitad.
    const HALF: f32 = 14.0 * 86_400.0;
    pub fn weight(&self, id: &str, now: u64) -> f32 { self.0.get(id).map_or(0.0, |u| u.weight * 0.5f32.powf(now.saturating_sub(u.last) as f32 / Self::HALF)).max(0.0) }
    pub fn bump(&mut self, id: &str, now: u64) {
        let weight = self.weight(id, now) + 1.0;
        self.0.insert(id.into(), Used { weight, last: now });
        if self.0.len() > 300 {
            let least = self.0.iter().min_by(|a, b| self.weight(a.0, now).total_cmp(&self.weight(b.0, now))).map(|l| l.0.clone());
            if let Some(id) = least { self.0.remove(&id); }
        }
    }
    fn parse(bytes: &[u8]) -> Option<Self> {
        let usage: Self = serde_json::from_slice(bytes).ok()?;
        usage.0.values().all(|u| u.weight.is_finite()).then_some(usage)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LauncherEvent {
    /// La lista está lista o cambió.
    Apps,
    /// Ya está el icono de este programa.
    Icon(String),
    /// Mensaje para enseñar.
    Failed(String),
}
pub type LauncherCallback = Arc<dyn Fn(LauncherEvent) + Send + Sync>;

#[derive(Default)]
struct Shared {
    apps: Mutex<Arc<Vec<App>>>,
    /// `None`: pedido y en camino, o no tiene.
    icons: Mutex<HashMap<String, Option<Arc<Pixels>>>>,
    usage: Mutex<Usage>,
}
enum Order { Icon(String), Open(String), Forget, Stop }
pub struct Launcher { shared: Arc<Shared>, tx: Sender<Order>, wake: Option<Arc<Handle>>, thread: Option<JoinHandle<()>>, decimal: Decimal }

const ICON: i32 = 64;
/// Unos 5 MB. Pasado esto se empieza de nuevo: la barra enseña unos pocos a la vez.
const ICONS: usize = 300;

impl Launcher {
    pub fn start(callback: LauncherCallback) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let wake = event().ok().map(Arc::new);
        let thread = wake.clone().and_then(|wake| {
            let shared = shared.clone();
            let file = islet_core::config::data_dir().join("programas.json");
            thread::Builder::new().name("islet-programas".into()).spawn(move || {
                let _com = Com::enter();
                Index { shared, callback, wake, file, save: true }.run(&rx);
            }).ok()
        });
        Self { shared, tx, wake, thread, decimal: Decimal::system() }
    }
    /// Por nombre. Vacía hasta el primer `LauncherEvent::Apps`.
    pub fn apps(&self) -> Arc<Vec<App>> { lock(&self.shared.apps).clone() }
    /// Respuestas de la barra de comandos con los programas de esta PC.
    pub fn query(&self, text: &str, commands: &[Command], web: bool, limit: usize) -> Vec<Answer> {
        let apps = self.apps();
        query(text, &Context { apps: &apps, usage: &lock(&self.shared.usage), commands, web, decimal: self.decimal, now: now(), limit })
    }
    /// Si aún no está, lo pide y devuelve `None`; llegará `LauncherEvent::Icon`.
    pub fn icon(&self, id: &str) -> Option<Arc<Pixels>> {
        let mut icons = lock(&self.shared.icons);
        if let Some(icon) = icons.get(id) { return icon.clone(); }
        if icons.len() >= ICONS { icons.clear(); }
        icons.insert(id.into(), None);
        drop(icons);
        self.send(Order::Icon(id.into()));
        None
    }
    /// Lo abre y lo cuenta como usado. Llamar en respuesta a un clic o tecla, para que Windows lo deje pasar al frente.
    pub fn open(&self, id: &str) { self.send(Order::Open(id.into())); }
    /// Olvida qué programas se usan.
    pub fn forget_usage(&self) { self.send(Order::Forget); }
    /// Identificadores de los que están corriendo. Bajo demanda y mejor fuera del hilo de la interfaz: tarda unos milisegundos.
    pub fn running(&self) -> HashSet<String> { running(&self.apps(), &live()) }
    fn send(&self, order: Order) {
        let _ = self.tx.send(order);
        if let Some(wake) = &self.wake { signal(wake); }
    }
}
impl Drop for Launcher {
    fn drop(&mut self) {
        self.send(Order::Stop);
        join(&mut self.thread);
    }
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

struct Live { path: String, aumid: Option<String> }
fn live() -> Vec<Live> {
    processes().into_iter().filter(|p| p.0 > 4).filter_map(|p| identity(p.0)).map(|(path, aumid)| Live { path: path.to_lowercase(), aumid }).collect()
}
fn running(apps: &[App], live: &[Live]) -> HashSet<String> {
    let paths: HashSet<&str> = live.iter().map(|l| l.path.as_str()).collect();
    let ids: HashSet<String> = live.iter().filter_map(|l| l.aumid.as_ref()).map(|a| a.to_lowercase()).collect();
    let mut shared: HashMap<String, u32> = HashMap::new();
    for a in apps.iter().filter(|a| !a.target.is_empty()) { *shared.entry(a.target.to_lowercase()).or_default() += 1; }
    apps.iter().filter(|a| {
        if a.target.is_empty() { return ids.contains(&a.id.to_lowercase()); }
        let target = a.target.to_lowercase();
        // Instaladores tipo Squirrel (Discord, Slack): el acceso abre Update.exe, que abre el programa en "app-1.2.3\".
        if let Some(exe) = a.arguments.split_once("--processStart").and_then(|(_, r)| r.trim().trim_matches('"').split(['"', ' ']).next()) {
            let (folder, end) = (target.rsplit_once('\\').map_or("", |t| t.0), format!("\\{}", exe.to_lowercase()));
            return !folder.is_empty() && paths.iter().any(|p| p.starts_with(folder) && p.ends_with(&end));
        }
        // Varios accesos a un mismo .exe con argumentos (consolas, páginas instaladas): no se sabe cuál es.
        paths.contains(target.as_str()) && (a.arguments.is_empty() || (shared[&target] == 1 && !is_host(stem(&target))))
    }).map(|a| a.id.clone()).collect()
}
/// Programas de Windows que abren otras cosas: que corran no dice nada del acceso directo.
fn is_host(exe: &str) -> bool { ["cmd", "powershell", "pwsh", "explorer", "rundll32", "mmc", "control", "wscript", "msiexec", "java", "javaw", "python", "pythonw", "wsl"].contains(&exe) }

/// Aviso de cambios en una carpeta y lo que tiene dentro.
struct Tree(HANDLE, GUID);
impl Tree {
    fn watch(folder: &GUID) -> Option<Self> {
        let path = take(unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }.ok()?);
        unsafe { FindFirstChangeNotificationW(&HSTRING::from(path), true, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME) }.ok().map(|h| Self(h, *folder))
    }
}
impl Drop for Tree { fn drop(&mut self) { unsafe { let _ = FindCloseChangeNotification(self.0); } } }

struct Index { shared: Arc<Shared>, callback: LauncherCallback, wake: Arc<Handle>, file: PathBuf, save: bool }
impl Index {
    fn run(mut self, orders: &Receiver<Order>) {
        self.load_usage();
        // Los avisos, antes de leer: lo que cambie mientras tanto no se pierde.
        let mut trees: Vec<Tree> = [&FOLDERID_Programs, &FOLDERID_CommonPrograms].into_iter().filter_map(Tree::watch).collect();
        // Una entrada por paquete instalado. La Tienda no deja ningún archivo en el menú Inicio.
        let packages = util::Key::open(HKEY_CURRENT_USER, r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages")
            .zip(event().ok()).filter(|(key, changed)| key.notify(changed));
        let wake = self.wake.0;
        let all = |trees: &[Tree]| -> Vec<HANDLE> { std::iter::once(wake).chain(trees.iter().map(|t| t.0)).chain(packages.as_ref().map(|p| p.1 .0)).collect() };
        let mut handles = all(&trees);
        self.refresh();
        let mut due: Option<Instant> = None;
        let mut icons = VecDeque::new();
        loop {
            sleep_on(&handles, due, true);
            pump();
            reset(&self.wake);
            loop {
                for order in orders.try_iter() {
                    match order {
                        Order::Stop => return,
                        // Un icono puede tardar 50 ms: abrir no espera a que terminen los que se pidieron antes.
                        Order::Icon(id) => icons.push_back(id),
                        order => { let _ = catch_unwind(AssertUnwindSafe(|| self.obey(order))); }
                    }
                }
                let Some(id) = icons.pop_front() else { break };
                let _ = catch_unwind(AssertUnwindSafe(|| self.obey(Order::Icon(id))));
            }
            let mut changed = false;
            for i in (0..trees.len()).rev().filter(|i| is_set(trees[*i].0)).collect::<Vec<_>>() {
                changed = true;
                if unsafe { FindNextChangeNotification(trees[i].0) }.is_ok() { continue; }
                // Se quedaría avisando sin parar: se empieza de nuevo, y si no se puede se deja de mirar esa carpeta.
                match Tree::watch(&trees[i].1) { Some(t) => trees[i] = t, None => _ = trees.remove(i) }
                handles = all(&trees);
            }
            if let Some((key, event)) = packages.as_ref().filter(|p| is_set(p.1 .0)) { changed = true; key.notify(event); }
            // Una instalación hace muchos cambios seguidos: se espera a que acabe, pero no para siempre.
            if changed { due.get_or_insert_with(|| Instant::now() + Duration::from_secs(4)); }
            if due.is_some_and(|d| Instant::now() >= d) { due = None; self.refresh(); }
        }
    }
    fn refresh(&self) {
        let Ok(Ok(mut list)) = catch_unwind(read_apps) else { return };
        list.sort_by_cached_key(|a| (crate::search::folded(&a.name), a.id.clone()));
        // El mismo nombre dos veces (menú propio y menú común) confunde más de lo que ayuda.
        list.dedup_by(|a, b| a.name == b.name && a.target.eq_ignore_ascii_case(&b.target) && a.arguments == b.arguments);
        {
            let mut apps = lock(&self.shared.apps);
            if **apps == list && !list.is_empty() { return; }
            *apps = Arc::new(list);
        }
        // Una actualización puede traer icono nuevo.
        lock(&self.shared.icons).clear();
        (self.callback)(LauncherEvent::Apps);
    }
    fn obey(&mut self, order: Order) {
        match order {
            Order::Icon(id) => {
                let icon = item(&id).ok().and_then(|i| icon(&i)).map(Arc::new);
                let found = icon.is_some();
                lock(&self.shared.icons).insert(id.clone(), icon);
                if found { (self.callback)(LauncherEvent::Icon(id)); }
            }
            Order::Open(id) => {
                let Some(name) = lock(&self.shared.apps).iter().find(|a| a.id == id).map(|a| a.name.clone()) else {
                    return (self.callback)(LauncherEvent::Failed("Ese programa ya no está".into()));
                };
                if launch(&id).is_err() { return (self.callback)(LauncherEvent::Failed(format!("No se pudo abrir {name}"))); }
                lock(&self.shared.usage).bump(&id, now());
                self.save_usage();
            }
            Order::Forget => {
                *lock(&self.shared.usage) = Usage::default();
                self.save_usage();
            }
            Order::Stop => {}
        }
    }
    fn load_usage(&mut self) {
        match files::read(&self.file) {
            Ok(None) => {}
            Ok(Some(bytes)) => match Usage::parse(&bytes) {
                Some(usage) => *lock(&self.shared.usage) = usage,
                None => self.save = files::back_up(&self.file).is_ok(),
            },
            // Ocupado no es vacío: no se escribe encima.
            Err(_) => self.save = false,
        }
    }
    fn save_usage(&self) {
        if !self.save { return; }
        let bytes = serde_json::to_vec(&*lock(&self.shared.usage));
        if let Ok(bytes) = bytes { let _ = files::write_atomic(&self.file, &bytes); }
    }
}

fn item(id: &str) -> Result<IShellItem> { unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None) } }

const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
const ARGUMENTS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674), pid: 100 };
fn read_apps() -> Result<Vec<App>> {
    let mut list = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut got = 0;
            if all.Next(&mut next, Some(&mut got)).is_err() || got == 0 { return Ok(list); }
            let Some(item) = next[0].take().and_then(|i| windows::core::Interface::cast::<IShellItem2>(&i).ok()) else { continue };
            let (Ok(id), Ok(name)) = (item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(take), item.GetDisplayName(SIGDN_NORMALDISPLAY).map(take)) else { continue };
            let text = |key: &PROPERTYKEY| item.GetString(key).map(take).unwrap_or_default();
            let target = text(&TARGET);
            if name.trim().is_empty() || id.is_empty() || is_clutter(&name, &id, &target) { continue; }
            list.push(App::new(id, name, target, text(&ARGUMENTS)));
        }
    }
}
/// Desinstaladores, manuales y páginas web que los instaladores dejan en el menú.
fn is_clutter(name: &str, id: &str, target: &str) -> bool {
    let name = crate::search::folded(name);
    let ends = |s: &str| { let s = s.to_ascii_lowercase(); [".txt", ".chm", ".htm", ".html", ".pdf", ".rtf", ".url", ".hlp"].iter().any(|e| s.ends_with(e)) };
    let web = |s: &str| ["http:", "https:"].iter().any(|p| s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)));
    ["uninstall", "desinstalar", "quitar "].iter().any(|w| name.starts_with(w)) || name.ends_with(" uninstall") || ends(target) || ends(id) || web(id) || web(target)
}

fn launch(id: &str) -> Result<()> {
    unsafe {
        let list = SHGetIDListFromObject(&item(id)?)?;
        let mut run = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_ASYNCOK, lpIDList: list as _, nShow: SW_SHOWNORMAL.0, ..Default::default() };
        let done = ShellExecuteExW(&mut run);
        CoTaskMemFree(Some(list as _));
        done
    }
}

/// Icono tal como lo dibuja el Explorador.
fn icon(item: &IShellItem) -> Option<Pixels> {
    unsafe {
        let factory: IShellItemImageFactory = windows::core::Interface::cast(item).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: ICON, cy: ICON }, SIIGBF_ICONONLY).ok()?;
        let pixels = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}
fn pixels(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&raw mut b as _)) == 0 { return None; }
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) { return None; }
        // Alto negativo: filas de arriba abajo.
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut data = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(data.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines != h { return None; }
        premultiply(&mut data);
        Some(Pixels { width: w as u32, height: h as u32, data })
    }
}
/// Unos iconos llegan con el color ya multiplicado por su alfa y otros no; un color mayor que su alfa delata a los segundos.
/// Sin ningún alfa, el icono es opaco.
fn premultiply(data: &mut [u8]) {
    let pixels = data.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) { pixels.iter_mut().for_each(|p| p[3] = 255); return; }
    if !pixels.iter().any(|p| p[..3].iter().any(|c| *c > p[3].saturating_add(2))) { return; }
    for p in pixels {
        let a = u32::from(p[3]);
        for c in &mut p[..3] { *c = ((u32::from(*c) * a + 127) / 255) as u8; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;

    fn app(id: &str, target: &str, arguments: &str) -> App { App::new(id.into(), id.into(), target.into(), arguments.into()) }
    #[test]
    fn cuales_corren() {
        let apps = [
            app("chrome", r"C:\G\chrome.exe", ""), app("web", r"C:\G\chrome.exe", "--app=x"), app("Disc", r"C:\D\Update.exe", "--processStart Discord.exe"), app("Slack", r"C:\S\Update.exe", "--processStart \"slack.exe\" -a"),
            app("consola", r"C:\W\cmd.exe", "/k vars.bat"), app("juego", r"C:\J\juego.exe", "-dx12"), app("Fam_1!App", "", ""), app("Fam_2!App", "", ""),
        ];
        let live: Vec<Live> = [(r"c:\g\chrome.exe", None), (r"c:\d\app-1.2\discord.exe", None), (r"c:\otra\slack.exe", None), (r"c:\w\cmd.exe", None), (r"c:\j\juego.exe", None), (r"c:\x\a.exe", Some("fam_1!app"))]
            .into_iter().map(|(p, a)| Live { path: p.into(), aumid: a.map(str::to_string) }).collect();
        let mut on: Vec<String> = running(&apps, &live).into_iter().collect();
        on.sort();
        assert_eq!(on, ["Disc", "Fam_1!App", "chrome", "juego"]);
        assert!(running(&apps, &[]).is_empty());
    }
    #[test]
    fn lo_que_sobra_en_el_menu() {
        for (n, id, t) in [("Uninstall Foo", "a", r"C:\u.exe"), ("Desinstalar Foo", "a", ""), ("Manual", "a", r"C:\m.PDF"), ("Sitio de Foo", "https://foo.com", ""), ("Léeme", "a", r"C:\l.txt")] { assert!(is_clutter(n, id, t), "{n}"); }
        for (n, id, t) in [("Juego", "steam://rungameid/10", ""), ("Word", "Microsoft.Office", r"C:\w.exe"), ("ñ", "ñ", "ñ")] { assert!(!is_clutter(n, id, t), "{n}"); }
    }
    #[test]
    fn uso_acotado_y_en_disco() {
        let mut u = Usage::default();
        for i in 0..400u64 { u.bump(&format!("a{i}"), 1000 + i); }
        u.bump("a399", 2000);
        assert_eq!(u.0.len(), 300);
        assert!(u.weight("a399", 2000) > 1.9 && u.weight("a0", 2000) == 0.0);
        assert!((u.weight("a399", 2000 + 14 * 86_400) - 1.0).abs() < 0.01);
        assert!(u.weight("a399", 0) > 0.0, "un reloj atrasado no lo rompe");
        assert_eq!(Usage::parse(&serde_json::to_vec(&u).unwrap()), Some(u));
        for bad in ["", "[]", "{\"a\":1}", "{\"a\":{\"weight\":1e999,\"last\":1}}"] { assert_eq!(Usage::parse(bad.as_bytes()), None, "{bad}"); }
    }
    #[test]
    fn archivo_de_uso_danado_se_aparta() {
        let t = Temp::new("uso");
        let file = t.0.join("programas.json");
        std::fs::write(&file, "{roto").unwrap();
        let mut index = Index { shared: Arc::default(), callback: Arc::new(|_| {}), wake: Arc::new(event().unwrap()), file: file.clone(), save: true };
        index.load_usage();
        assert!(index.save);
        assert_eq!(std::fs::read(t.0.join("programas.json.bak")).unwrap(), b"{roto");
        lock(&index.shared.usage).bump("x", 5);
        index.save_usage();
        index.obey(Order::Open("no existe".into()));
        let shared = std::mem::take(&mut *lock(&index.shared.usage));
        index.load_usage();
        assert_eq!(*lock(&index.shared.usage), shared);
        index.obey(Order::Forget);
        assert_eq!(std::fs::read(&file).unwrap(), b"{}");
    }
    #[test]
    fn alfa_de_los_iconos() {
        let mut opaque = vec![10, 20, 30, 0, 1, 2, 3, 0];
        premultiply(&mut opaque);
        assert_eq!(opaque, [10, 20, 30, 255, 1, 2, 3, 255]);
        let mut straight = vec![255, 100, 0, 128, 9, 9, 9, 0];
        premultiply(&mut straight);
        assert_eq!(straight, [128, 50, 0, 128, 0, 0, 0, 0]);
        let mut ready = vec![64, 50, 0, 128];
        premultiply(&mut ready);
        assert_eq!(ready, [64, 50, 0, 128]);
    }
    /// Lee el menú Inicio de verdad. Solo cuenta: no imprime nombres.
    #[test]
    fn menu_inicio_de_esta_pc() {
        let _com = Com::enter();
        let apps = read_apps().unwrap();
        assert!(apps.len() > 5 && apps.iter().any(App::is_store) && apps.iter().any(|a| !a.target.is_empty()));
        let lost = apps.iter().filter(|a| item(&a.id).is_err()).count();
        assert_eq!(lost, 0, "de {} no se podrían abrir", apps.len());
        let icons = apps.iter().take(12).filter_map(|a| icon(&item(&a.id).unwrap())).filter(|p| p.data.len() == (p.width * p.height * 4) as usize && p.data.iter().any(|b| *b != 0)).count();
        assert!(icons >= 10, "{icons} de 12");
        assert!(item("No.Existe_123!App").is_err());
    }
}
