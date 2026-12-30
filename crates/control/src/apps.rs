//! A qué programa pertenece un proceso: nombre visible e icono.
use crate::util::{take_pwstr, wide, Handle};
use islet_core::Pixels;
use std::sync::Arc;
use windows::core::{Error, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, E_FAIL, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::Storage::EnhancedStorage::PKEY_FileDescription;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItem, IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateItemInKnownFolder, KF_FLAG_DONT_VERIFY,
    SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
};

const ICON: i32 = 64;
/// Las páginas de WebView2 suenan desde este proceso; el programa de verdad es quien lo abrió.
const WEBVIEW: &str = "msedgewebview2.exe";

#[derive(Clone, Debug, PartialEq)]
pub struct App { pub id: String, pub name: String, pub icon: Option<Arc<Pixels>> }

/// Identificador estable de un programa y de dónde sacar su nombre e icono.
#[derive(Clone, Debug, PartialEq)]
pub enum Source { Packaged(String), File(String) }
impl Source {
    pub fn of(pid: u32) -> Option<Self> {
        let mut pid = pid;
        let mut path = exe_path(pid)?;
        // El tope evita vueltas sin fin si un identificador de proceso se reutilizó.
        for _ in 0..4 {
            if !file_name(&path).eq_ignore_ascii_case(WEBVIEW) { break; }
            let Some((parent, up)) = parent_of(pid).and_then(|p| Some((p, exe_path(p)?))) else { break };
            (pid, path) = (parent, up);
        }
        Some(aumid(pid).map_or(Self::File(path), Self::Packaged))
    }
    pub fn id(&self) -> String { match self { Self::Packaged(id) => id.to_lowercase(), Self::File(path) => path.to_lowercase() } }
    pub fn describe(&self) -> App {
        let item = self.item().ok();
        let icon = item.as_ref().and_then(|i| shell_icon(i).ok()).map(Arc::new);
        let name = item.as_ref().and_then(|i| match self {
            Self::Packaged(_) => unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok(),
            Self::File(_) => unsafe { i.cast::<IShellItem2>().ok()?.GetString(&PKEY_FileDescription) }.ok(),
        }).map(take_pwstr).map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| match self {
            Self::Packaged(id) => id.split(['_', '!']).next().unwrap_or(id).to_owned(),
            Self::File(path) => stem(path),
        });
        App { id: self.id(), name, icon }
    }
    fn item(&self) -> Result<IShellItem> {
        unsafe {
            match self {
                Self::Packaged(id) => SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, &HSTRING::from(id.as_str())),
                Self::File(path) => SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None),
            }
        }
    }
}

fn file_name(path: &str) -> &str { path.rsplit(['\\', '/']).next().unwrap_or(path) }
fn stem(path: &str) -> String {
    let name = file_name(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_owned()
}

fn open(pid: u32) -> Option<Handle> { unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Handle) }
fn exe_path(pid: u32) -> Option<String> {
    let process = open(pid)?;
    // Máximo de Windows: con rutas largas activadas pasan de 260.
    let mut buffer = vec![0u16; 32_768];
    let mut len = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}
/// None en programas de escritorio normales.
fn aumid(pid: u32) -> Option<String> {
    let process = open(pid)?;
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    let result = unsafe { GetApplicationUserModelId(process.0, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    (result == ERROR_SUCCESS).then(|| crate::util::text(&buffer)).filter(|id| !id.is_empty())
}
fn parent_of(pid: u32) -> Option<u32> {
    unsafe {
        let list = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list.0, &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid { return Some(entry.th32ParentProcessID); }
            more = Process32NextW(list.0, &mut entry).is_ok();
        }
        None
    }
}

fn shell_icon(item: &IShellItem) -> Result<Pixels> {
    unsafe {
        let bitmap = item.cast::<IShellItemImageFactory>()?.GetImage(SIZE { cx: ICON, cy: ICON }, SIIGBF_ICONONLY)?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels.ok_or_else(|| Error::from_hresult(E_FAIL))
    }
}
unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) == 0 { return None; }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) { return None; }
        let mut header = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut data = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, height as u32, Some(data.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines != height { return None; }
        fix_alpha(&mut data);
        Some(Pixels { width: width as u32, height: height as u32, data })
    }
}
/// Iconos viejos sin canal alfa: opacos. Y si vinieran sin premultiplicar, se premultiplican.
fn fix_alpha(data: &mut [u8]) {
    let pixels = data.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        for p in pixels { p[3] = 255; }
    } else if pixels.iter().any(|p| p[..3].iter().any(|c| *c > p[3])) {
        for [b, g, r, a] in pixels { for c in [b, g, r] { *c = (*c as u32 * *a as u32 / 255) as u8; } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nombres_desde_la_ruta() {
        assert_eq!(stem(r"C:\Juegos\Mi.Juego\juego.exe"), "juego");
        assert_eq!(stem("sin_extension"), "sin_extension");
        assert_eq!(Source::File(r"C:\A\B.exe".into()).id(), r"c:\a\b.exe");
    }
    #[test]
    fn describe_un_programa_de_windows() {
        let _com = crate::util::Com::enter(windows::Win32::System::Com::COINIT_MULTITHREADED);
        let app = Source::File(format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap())).describe();
        assert!(!app.name.is_empty() && app.name != "explorer", "sale de la descripción del archivo");
        let icon = app.icon.unwrap();
        assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
        assert!(icon.data.iter().any(|b| *b != 0));
    }
    #[test]
    fn el_propio_proceso_es_un_archivo() {
        let me = Source::of(std::process::id()).unwrap();
        assert!(matches!(&me, Source::File(p) if p.to_lowercase().ends_with(".exe")));
        assert_eq!(Source::of(u32::MAX), None);
    }
    #[test]
    fn alfa_corregida() {
        let mut opaque = vec![10, 20, 30, 0];
        fix_alpha(&mut opaque);
        assert_eq!(opaque, [10, 20, 30, 255]);
        let mut straight = vec![200, 100, 0, 128, 0, 0, 0, 0];
        fix_alpha(&mut straight);
        assert_eq!(straight, [100, 50, 0, 128, 0, 0, 0, 0]);
    }
}
