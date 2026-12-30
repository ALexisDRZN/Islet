//! Quién usa la cámara y el micrófono, según el registro que lleva Windows para su propio icono de la barra.
//!
//! `ConsentStore` anota cuándo empezó y terminó cada programa; `LastUsedTimeStop` = 0 significa "ahora". No se abre
//! ningún dispositivo ni se escucha nada. De ahí sale también la llamada de Discord: es el rato que tiene abierto el micrófono.
use crate::programs::{exe_path, identity, processes, stem, Names, Program};
use crate::util::{event, Handle, Key};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER, SW_SHOWNORMAL};

#[derive(Clone, Debug, PartialEq)]
pub struct AppUse { pub program: Program, pub since: SystemTime }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InUse { pub camera: Vec<AppUse>, pub microphone: Vec<AppUse> }

pub(crate) const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
/// Una marca de "en uso" más vieja que esto quedó de un programa que se cayó.
const OLD: Duration = Duration::from_secs(24 * 3600);

/// Un dispositivo del registro, con su aviso de cambios.
pub(crate) struct Device { key: Key, pub changed: Handle }
#[derive(Clone, Debug, PartialEq)]
struct Mark { key: String, packaged: bool, since: SystemTime }

impl Device {
    pub fn open(store: &str, name: &str) -> Option<Self> {
        let device = Self { key: Key::open(HKEY_CURRENT_USER, &format!("{store}\\{name}"))?, changed: event().ok()? };
        device.key.notify(&device.changed).then_some(device)
    }
    pub fn read(&self, names: &mut Names) -> Vec<AppUse> {
        self.key.notify(&self.changed);
        let marks = self.marks();
        // Lo normal: nadie lo usa, y no hace falta mirar los procesos.
        if marks.is_empty() { return Vec::new(); }
        resolve(&marks, names)
    }
    fn marks(&self) -> Vec<Mark> {
        let mut marks = Vec::new();
        let mut look = |parent: &Key, name: String, packaged| {
            let since = parent.child(&name).and_then(|k| active(k.number("LastUsedTimeStart")?, k.number("LastUsedTimeStop")?, SystemTime::now()));
            if let Some(since) = since { marks.push(Mark { key: name, packaged, since }); }
        };
        for name in self.key.children() {
            if name != "NonPackaged" { look(&self.key, name, true); }
            else if let Some(inner) = self.key.child(&name) { for exe in inner.children() { look(&inner, exe, false); } }
        }
        marks
    }
}
/// Fechas en intervalos de 100 ns desde 1601.
fn active(start: u64, stop: u64, now: SystemTime) -> Option<SystemTime> {
    if stop != 0 { return None; }
    let since = UNIX_EPOCH + Duration::from_nanos(start.checked_sub(116_444_736_000_000_000)?.checked_mul(100)?);
    now.duration_since(since).map_or(Some(since), |age| (age < OLD).then_some(since))
}
/// Windows a veces no cierra la marca si el programa se cae: solo vale si sigue corriendo.
fn resolve(marks: &[Mark], names: &mut Names) -> Vec<AppUse> {
    let running = processes();
    let own = std::process::id();
    let mut list: Vec<AppUse> = Vec::new();
    for mark in marks {
        // "Familia_8wekyb3d8bbwe" o "C:#Carpeta#programa.exe". La ruta no se puede deshacer si llevaba "#": se compara al revés.
        let file = mark.key.rsplit('#').next().unwrap_or("");
        let pid = running.iter().filter(|p| p.0 > 4 && p.0 != own).find(|(pid, exe)| {
            if mark.packaged { return identity(*pid).and_then(|i| i.1).is_some_and(|aumid| aumid.split('!').next().is_some_and(|f| f.eq_ignore_ascii_case(&mark.key))); }
            // De los protegidos no se ve la ruta: basta el nombre.
            exe.eq_ignore_ascii_case(file) && exe_path(*pid).is_none_or(|p| p.replace('\\', "#").to_lowercase() == mark.key.to_lowercase())
        }).map(|p| p.0);
        let Some(program) = pid.and_then(|pid| names.program(pid)) else { continue };
        if !list.iter().any(|u| u.program == program) { list.push(AppUse { program, since: mark.since }); }
    }
    list.sort_by_key(|u| u.since);
    list
}

fn is_discord(exe: &str) -> bool { ["discord", "discordptb", "discordcanary", "discorddevelopment"].contains(&exe.to_ascii_lowercase().as_str()) }
/// Desde cuándo dura la llamada de Discord. Cambiar de micrófono lo cierra y lo abre: sigue siendo la misma llamada.
#[derive(Default)]
pub(crate) struct Call { now: Option<SystemTime>, last: Option<(SystemTime, SystemTime)> }
impl Call {
    const GAP: Duration = Duration::from_secs(15);
    pub fn update(&mut self, microphone: &[AppUse], at: SystemTime) -> Option<SystemTime> {
        let open = microphone.iter().find(|u| is_discord(&u.program.exe)).map(|u| u.since);
        self.now = match (open, self.now) {
            (Some(_), Some(since)) => Some(since),
            (Some(since), None) => Some(self.last.take().filter(|(_, end)| since.duration_since(*end).unwrap_or_default() < Self::GAP).map_or(since, |l| l.0)),
            (None, Some(since)) => { self.last = Some((since, at)); None }
            (None, None) => None,
        };
        self.now
    }
}

/// Trae Discord al frente, o lo saca de la bandeja. Solo tras un clic del usuario.
pub fn show_discord() -> Result<(), &'static str> {
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let (pids, found) = &mut *(data.0 as *mut (Vec<u32>, isize));
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let main = pids.contains(&pid) && IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_err() && GetWindowTextLengthW(window) > 0;
            if main { *found = window.0 as isize; }
            (!main).into()
        }
    }
    let pids: Vec<u32> = processes().into_iter().filter(|p| is_discord(stem(&p.1))).map(|p| p.0).collect();
    if pids.is_empty() { return Err("Discord no está abierto"); }
    let mut data = (pids, 0isize);
    unsafe { let _ = EnumWindows(Some(visit), LPARAM(&raw mut data as isize)); }
    if data.1 != 0 && crate::front::bring(data.1) { return Ok(()); }
    let mut run = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_FLAG_NO_UI, lpFile: w!("discord:"), nShow: SW_SHOWNORMAL.0, ..Default::default() };
    unsafe { ShellExecuteExW(&mut run) }.map_err(|_| "No se pudo abrir Discord")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    use windows::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, REG_QWORD};

    fn at(secs: u64) -> SystemTime { UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs) }
    fn ticks(t: SystemTime) -> u64 { t.duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64 / 100 + 116_444_736_000_000_000 }
    #[test]
    fn marcas() {
        assert_eq!(active(ticks(at(0)), 0, at(60)), Some(at(0)));
        assert_eq!(active(ticks(at(0)), ticks(at(5)), at(60)), None);
        assert_eq!(active(ticks(at(0)), 0, at(25 * 3600)), None, "de ayer");
        assert_eq!(active(ticks(at(9)), 0, at(0)), Some(at(9)), "el reloj pudo ajustarse");
        for start in [0, 1, u64::MAX] { assert_eq!(active(start, 0, at(0)), None); }
    }
    fn using(exe: &str, since: SystemTime) -> AppUse { AppUse { program: Program { exe: exe.into(), ..Default::default() }, since } }
    #[test]
    fn llamada_de_discord() {
        let mut c = Call::default();
        assert_eq!(c.update(&[using("zoom", at(0))], at(1)), None);
        assert_eq!(c.update(&[using("Discord", at(5))], at(5)), Some(at(5)));
        assert_eq!(c.update(&[], at(100)), None);
        assert_eq!(c.update(&[using("Discord", at(103))], at(103)), Some(at(5)), "solo cambió de micrófono");
        assert_eq!(c.update(&[using("Discord", at(103))], at(104)), Some(at(5)));
        assert_eq!(c.update(&[], at(200)), None);
        assert_eq!(c.update(&[], at(201)), None);
        assert_eq!(c.update(&[using("DiscordPTB", at(300))], at(300)), Some(at(300)), "otra llamada");
    }

    /// Un registro de mentira bajo HKCU, para no tocar el de Windows. Se borra al terminar.
    struct Fake(String);
    impl Fake {
        fn set(&self, sub: &str, start: u64, stop: u64) {
            let path = HSTRING::from(format!("{}\\{sub}", self.0));
            // Primero el fin, como hace Windows: así nunca se ve una marca a medias.
            for (name, v) in [(w!("LastUsedTimeStop"), stop), (w!("LastUsedTimeStart"), start)] {
                assert!(unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &path, name, REG_QWORD.0, Some(&raw const v as _), 8) }.is_ok());
            }
        }
    }
    impl Drop for Fake { fn drop(&mut self) { unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)); } } }

    #[test]
    #[ignore = "solo como proceso hijo"]
    fn hijo_que_espera() { let _ = std::io::stdin().read_line(&mut String::new()); }
    #[test]
    fn avisa_y_descarta_marcas_huerfanas() {
        let fake = Fake(format!(r"Software\IsletPrueba-{}", std::process::id()));
        let now = SystemTime::now();
        // Este mismo programa en otro proceso: nadie más lo está ejecutando.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "privacy::tests::hijo_que_espera"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap();
        let exe = exe_path(child.id()).unwrap().replace('\\', "#");
        fake.set("microphone\\NonPackaged\\C:#no#existe.exe", ticks(now), 0);
        fake.set(&format!("microphone\\NonPackaged\\{exe}"), 5, 9);
        fake.set("microphone\\Inventada_123", ticks(now), 0);
        let device = Device::open(&fake.0, "microphone").unwrap();
        let mut names = Names::default();
        assert_eq!(device.marks().len(), 2);
        assert!(device.read(&mut names).is_empty(), "ninguno de los dos corre");
        assert!(!crate::util::is_set(device.changed.0));
        fake.set(&format!("microphone\\NonPackaged\\{exe}"), ticks(now), 0);
        assert!(crate::util::is_set(device.changed.0), "el aviso llega sin sondear");
        let list = device.read(&mut names);
        assert_eq!(list.iter().map(|u| u.program.exe.as_str()).collect::<Vec<_>>(), [stem(&exe.replace('#', "\\"))]);
        assert!(now.duration_since(list[0].since).unwrap() < Duration::from_millis(1));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(device.read(&mut names).is_empty(), "se cayó sin soltar el micrófono");
        assert!(Device::open(&fake.0, "webcam").is_none());
    }
}
