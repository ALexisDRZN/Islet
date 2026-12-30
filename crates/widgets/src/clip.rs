//! Copiar y pegar texto en los campos, solo cuando el usuario lo pide con el teclado.
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::{DataExchange::*, Memory::*};

const UNICODE: u32 = 13;

pub fn paste(owner: HWND) -> Option<String> {
    // SAFETY: el bloque es de Windows y se lee bloqueado, sin pasar de su tamaño; el portapapeles se cierra siempre.
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(UNICODE).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g).cast::<u16>();
            if p.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
            let s = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(all.len())]);
            let _ = GlobalUnlock(g);
            Some(s.replace("\r\n", "\n"))
        });
        let _ = CloseClipboard();
        text
    }
}
pub fn copy(owner: HWND, text: &str) {
    let wide: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    // SAFETY: el bloque es propio hasta que `SetClipboardData` lo acepta; si no, se libera.
    unsafe {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else { return };
        let p = GlobalLock(g).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(g);
            if OpenClipboard(Some(owner)).is_ok() {
                let given = EmptyClipboard().is_ok() && SetClipboardData(UNICODE, Some(HANDLE(g.0))).is_ok();
                let _ = CloseClipboard();
                if given {
                    return;
                }
            }
        }
        let _ = windows::Win32::Foundation::GlobalFree(Some(g));
    }
}
