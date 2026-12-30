//! Qué hay en primer plano y si parece un juego.
use super::count::Rate;
use super::FpsSample;
use crate::util::exe_path;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId};

const NOT_GAMES: [&str; 14] = ["explorer", "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "vlc", "mpv", "applicationframehost", "powerpnt", "obs64", "code", "mstsc"];

pub fn foreground(rates: &[Rate]) -> Option<FpsSample> {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() { return None; }
        let rate = pick(rates, &pids(window))?;
        let app = exe_path(rate.pid).map(|p| stem(&p)).unwrap_or_default();
        let fullscreen = covers_monitor(window);
        Some(FpsSample { rate, game: looks_like_game(&app, fullscreen), app, fullscreen })
    }
}

/// El dueño de la ventana y, detrás, los de sus hijas: en las apps de la Tienda el marco es de otro proceso.
unsafe fn pids(window: HWND) -> Vec<u32> {
    unsafe extern "system" fn each(child: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<u32>) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut pid)) };
        if !list.contains(&pid) { list.push(pid); }
        true.into()
    }
    let mut list = Vec::new();
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        list.push(pid);
        let _ = EnumChildWindows(Some(window), Some(each), LPARAM(&raw mut list as isize));
    }
    list
}
fn pick(rates: &[Rate], pids: &[u32]) -> Option<Rate> {
    pids.iter().filter(|p| **p != 0).find_map(|p| rates.iter().find(|r| r.pid == *p)).copied()
}
unsafe fn covers_monitor(window: HWND) -> bool {
    let mut rect = RECT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if GetWindowRect(window, &mut rect).is_err() || !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() { return false; }
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}
fn stem(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_owned()
}
fn looks_like_game(app: &str, fullscreen: bool) -> bool { fullscreen && !NOT_GAMES.iter().any(|n| app.eq_ignore_ascii_case(n)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elige_el_proceso_al_frente() {
        let rate = |pid| Rate { pid, fps: 1.0, frame_ms: 1000.0, low_1: None };
        let rates = [rate(5), rate(9)];
        assert_eq!(pick(&rates, &[9, 5]).unwrap().pid, 9);
        assert_eq!(pick(&rates, &[1, 5]).unwrap().pid, 5, "marco de la Tienda: vale la ventana hija");
        assert!(pick(&rates, &[1]).is_none());
        assert!(pick(&[rate(0)], &[0]).is_none());
    }
    #[test]
    fn distingue_juegos() {
        assert_eq!(stem(r"C:\Juegos\Mi.Juego.exe"), "Mi.Juego");
        assert!(looks_like_game("Mi.Juego", true));
        assert!(!looks_like_game("Mi.Juego", false));
        assert!(!looks_like_game("Chrome", true));
    }
}
