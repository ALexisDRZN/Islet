//! De un proceso o una ruta a un nombre que una persona reconoce.
use crate::util::{take, Handle};
use std::collections::HashMap;
use windows::core::{w, BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// "Microsoft Edge"
    pub name: String,
    /// "msedge": sin ruta ni ".exe".
    pub exe: String,
    /// Vacía si Windows no la deja leer.
    pub path: String,
}

/// "C:\...\Discord.exe" -> "Discord"
pub fn stem(path: &str) -> &str {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match file.len().checked_sub(4) {
        Some(cut) if file.is_char_boundary(cut) && file[cut..].eq_ignore_ascii_case(".exe") => &file[..cut],
        _ => file,
    }
}

fn open(pid: u32) -> Option<Handle> { unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Handle) }
/// Ruta del ejecutable de un proceso.
pub fn exe_path(pid: u32) -> Option<String> { path_of(&open(pid)?) }
fn path_of(process: &Handle) -> Option<String> {
    // Casi todas caben en 260; con rutas largas activadas llegan a 32 767.
    for size in [260usize, 32_768] {
        let mut buffer = vec![0u16; size];
        let mut len = size as u32;
        if unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.is_ok() {
            return Some(String::from_utf16_lossy(&buffer[..len as usize]));
        }
    }
    None
}
/// Identificador de una app de la Tienda; `None` para los programas normales.
fn aumid_of(process: &Handle) -> Option<String> {
    let mut buffer = [0u16; 130];
    let mut len = buffer.len() as u32;
    let read = unsafe { GetApplicationUserModelId(process.0, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    (read == ERROR_SUCCESS && len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}
/// Ruta e identificador de la Tienda con una sola apertura del proceso.
pub fn identity(pid: u32) -> Option<(String, Option<String>)> {
    let process = open(pid)?;
    Some((path_of(&process)?, aumid_of(&process)))
}

/// Procesos en marcha: número y nombre del archivo ("Discord.exe").
pub fn processes() -> Vec<(u32, String)> {
    let mut list = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Handle) else { return list };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            list.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    list
}

/// Nombres ya averiguados: leer la descripción de un .exe toca el disco.
#[derive(Default)]
pub struct Names(HashMap<String, String>);
impl Names {
    /// Necesita COM en el hilo para el nombre de las apps de la Tienda.
    pub fn program(&mut self, pid: u32) -> Option<Program> {
        let Some((path, aumid)) = identity(pid) else {
            // Los procesos protegidos no dejan leer su ruta, pero su nombre sí se ve.
            let exe = processes().into_iter().find(|p| p.0 == pid).map(|p| stem(&p.1).to_string())?;
            return Some(Program { name: known(&exe).map_or_else(|| capital(&exe), str::to_string), exe, path: String::new() });
        };
        if self.0.len() > 200 { self.0.clear(); }
        let name = self.0.entry(aumid.clone().unwrap_or_else(|| path.to_lowercase())).or_insert_with(|| {
            aumid.and_then(|id| store_name(&id)).unwrap_or_else(|| friendly(&path))
        }).clone();
        Some(Program { name, exe: stem(&path).to_string(), path })
    }
}

fn known(exe: &str) -> Option<&'static str> {
    Some(match exe.to_ascii_lowercase().as_str() {
        "explorer" => "Explorador de archivos",
        "7zg" | "7zfm" | "7z" => "7-Zip",
        "winrar" => "WinRAR",
        _ => return None,
    })
}
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}
fn friendly(path: &str) -> String {
    let exe = stem(path);
    if let Some(name) = known(exe) { return name.to_string(); }
    // Hay descripciones que son párrafos o derechos de autor: entonces dice más el nombre del archivo.
    description(path).filter(|d| (2..=40).contains(&d.chars().count())).unwrap_or_else(|| capital(exe))
}
fn store_name(aumid: &str) -> Option<String> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{aumid}")), None).ok()?;
        Some(take(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)).filter(|n| !n.is_empty())
    }
}
/// "Descripción del archivo" de las propiedades del .exe.
fn description(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 { return None; }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as _).ok()?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        // Sin tabla de idiomas, lo habitual: inglés en Unicode.
        let mut languages = vec![(0x0409u16, 0x04B0u16)];
        if VerQueryValueW(data.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut p, &mut len).as_bool() && len >= 4 {
            languages.insert(0, (p as *const (u16, u16)).read_unaligned());
        }
        languages.into_iter().find_map(|(language, page)| {
            let entry = HSTRING::from(format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"));
            if !VerQueryValueW(data.as_ptr() as _, &entry, &mut p, &mut len).as_bool() || len == 0 { return None; }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, len as usize));
            Some(text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string())
        })
    }
}

/// Programas con ventana abierta, para elegirlos en Ajustes. Bajo demanda y fuera del hilo de la interfaz: tarda
/// unos milisegundos. No lee títulos, solo si la ventana tiene.
pub fn with_window() -> Vec<Program> {
    unsafe extern "system" fn visit(window: HWND, list: LPARAM) -> BOOL {
        unsafe {
            let pids = &mut *(list.0 as *mut Vec<u32>);
            let tool = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(window).as_bool() && !tool && GetWindow(window, GW_OWNER).is_err() && GetWindowTextLengthW(window) > 0 {
                let window = crate::front::content(window);
                let mut pid = 0;
                GetWindowThreadProcessId(window, Some(&mut pid));
                if pid != 0 && pid != std::process::id() && !pids.contains(&pid) { pids.push(pid); }
            }
        }
        true.into()
    }
    let _com = crate::util::Com::enter();
    let mut pids: Vec<u32> = Vec::new();
    unsafe { let _ = EnumWindows(Some(visit), LPARAM(&raw mut pids as isize)); }
    let mut names = Names::default();
    let mut list: Vec<Program> = pids.into_iter().filter_map(|pid| names.program(pid))
        .filter(|p| !["explorer", "applicationframehost", "textinputhost"].contains(&p.exe.to_ascii_lowercase().as_str())).collect();
    list.sort_by_key(|p| (p.name.to_lowercase(), p.path.to_lowercase()));
    list.dedup_by(|a, b| a.path.eq_ignore_ascii_case(&b.path) && a.exe == b.exe);
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nombre_de_archivo() {
        for (path, exe) in [(r"C:\a b\Discord.exe", "Discord"), ("Zoom.EXE", "Zoom"), ("C:/x/y.z.exe", "y.z"), ("sin", "sin"), ("", ""), ("añ", "añ"), (".exe", ""), ("ñññ", "ñññ")] {
            assert_eq!(stem(path), exe, "{path}");
        }
    }
    #[test]
    fn se_reconoce_a_si_mismo() {
        let me = std::process::id();
        let path = exe_path(me).unwrap();
        assert!(path.eq_ignore_ascii_case(std::env::current_exe().unwrap().to_str().unwrap()));
        assert!(processes().iter().any(|p| p.0 == me && stem(&p.1) == stem(&path)));
        let program = Names::default().program(me).unwrap();
        // El ejecutable de pruebas no lleva descripción.
        assert_eq!(program.name, capital(&program.exe));
        assert!(Names::default().program(u32::MAX - 7).is_none());
    }
    #[test]
    fn descripcion_de_un_programa_de_windows() {
        let cmd = format!(r"{}\System32\cmd.exe", std::env::var("SystemRoot").unwrap());
        assert!(!description(&cmd).unwrap().is_empty());
        assert_eq!(friendly(r"C:\Windows\explorer.exe"), "Explorador de archivos");
        assert_eq!(friendly(r"C:\no\existe\miPrograma.exe"), "MiPrograma");
    }
}
