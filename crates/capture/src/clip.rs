//! Copiar, tras un trait: las pruebas y quien quiera otro destino ponen el suyo.
use crate::image;
use islet_core::Pixels;
use std::time::Duration;
use windows::{core::w, Win32::{Foundation::*, System::{DataExchange::*, Memory::*, Ole::{CF_DIBV5, CF_UNICODETEXT}}, UI::WindowsAndMessaging::*}};

/// Se llama desde un hilo de trabajo de este crate.
pub trait Clipboard: Send + Sync {
    fn set_text(&self, text: &str) -> Result<(), String>;
    /// Imagen opaca.
    fn set_image(&self, image: &Pixels) -> Result<(), String>;
}

/// El portapapeles de Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClipboard;
impl Clipboard for SystemClipboard {
    fn set_text(&self, text: &str) -> Result<(), String> {
        put(&[(CF_UNICODETEXT.0 as u32, text_bytes(text))])
    }
    fn set_image(&self, p: &Pixels) -> Result<(), String> {
        let mut v = vec![(CF_DIBV5.0 as u32, dib_bytes(p))];
        // Los navegadores y Office prefieren PNG.
        let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        if let (Ok(d), true) = (image::png(p), format != 0) {
            v.push((format, d));
        }
        put(&v)
    }
}
fn text_bytes(s: &str) -> Vec<u8> {
    let s = s.replace("\r\n", "\n").replace('\n', "\r\n");
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
/// BITMAPV5HEADER y píxeles de abajo hacia arriba, que es lo que todos entienden.
fn dib_bytes(p: &Pixels) -> Vec<u8> {
    let mut h = [0u32; 31];
    (h[0], h[1], h[2], h[3], h[4], h[5]) = (124, p.width, p.height, 1 | 32 << 16, 3 /* BI_BITFIELDS */, p.data.len() as u32);
    (h[10], h[11], h[12], h[13], h[14], h[27]) = (0xFF0000, 0xFF00, 0xFF, 0xFF00_0000, 0x7352_4742 /* sRGB */, 4 /* LCS_GM_IMAGES */);
    let mut d: Vec<u8> = h.iter().flat_map(|v| v.to_le_bytes()).collect();
    p.data.chunks_exact(p.width as usize * 4).rev().for_each(|r| d.extend_from_slice(r));
    d
}

fn put(blocks: &[(u32, Vec<u8>)]) -> Result<(), String> {
    const BUSY: &str = "Otro programa está usando el portapapeles; inténtalo de nuevo.";
    // SAFETY: cada bloque global se llena antes de entregarlo; si Windows lo acepta, pasa a ser suyo, y si no, se libera.
    unsafe {
        let mut memory = Vec::new();
        for (format, d) in blocks {
            let m = GlobalAlloc(GMEM_MOVEABLE, d.len()).map_err(|_| "No hay memoria para copiar la imagen.")?;
            let to = GlobalLock(m);
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(d.as_ptr(), to.cast(), d.len());
            }
            let _ = GlobalUnlock(m);
            memory.push((*format, m));
        }
        // Vaciarlo exige una ventana dueña en este hilo.
        let owner = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).map_err(|_| BUSY)?;
        let open = (0..20).any(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(25));
            }
            OpenClipboard(Some(owner)).is_ok()
        });
        let mut done = false;
        if open {
            let ready = EmptyClipboard().is_ok();
            memory.retain(|(format, m)| {
                let taken = ready && SetClipboardData(*format, Some(HANDLE(m.0))).is_ok();
                done |= taken;
                !taken
            });
            let _ = CloseClipboard();
        }
        for (_, m) in memory {
            let _ = GlobalFree(Some(m));
        }
        let _ = DestroyWindow(owner);
        if done { Ok(()) } else { Err(BUSY.into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contenido_para_windows() {
        assert_eq!(text_bytes("a\nñ"), [97, 0, 13, 0, 10, 0, 0xF1, 0, 0, 0]);
        let p = Pixels { width: 1, height: 2, data: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        let d = dib_bytes(&p);
        assert_eq!((d.len(), &d[..16], &d[124..]), (132, &[124, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0][..], &[4, 5, 6, 255, 1, 2, 3, 255][..]));
    }
}
