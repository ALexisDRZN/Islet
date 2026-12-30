//! Lo que se le pregunta a Windows sobre la pantalla: monitores, ventanas y píxeles.
use crate::Zone;
use islet_core::Pixels;
use std::sync::Arc;
use windows::{core::{Error, Result, BOOL}, Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::Com::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
}};

/// COM multihilo para el hilo actual.
pub struct Com(bool, std::marker::PhantomData<*const ()>);
impl Com {
    pub fn new() -> Self {
        // Si el último hilo con COM lo apaga, Windows descarga sus DLL de captura aunque sus propios hilos sigan dentro, y
        // `windows` conserva punteros a ellas: la siguiente grabación se caía. Así COM dura lo que el programa.
        static KEEP: std::sync::Once = std::sync::Once::new();
        KEEP.call_once(|| {
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // SAFETY: se empareja con CoUninitialize en Drop, en el mismo hilo (el tipo no se comparte).
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(), std::marker::PhantomData)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

/// Mientras vive, esas ventanas no salen en capturas ni grabaciones, sin ocultarlas al usuario. Al soltarlo quedan como
/// estaban. Antes de Windows 10 2004 no se puede y simplemente salen.
pub struct Hide(Vec<(isize, u32)>);
impl Hide {
    pub fn new(windows: &[isize]) -> Self {
        let done: Vec<_> = windows.iter().filter_map(|&w| {
            let mut old = 0;
            // SAFETY: si la ventana ya no existe o es de otro programa, falla y se omite.
            unsafe {
                GetWindowDisplayAffinity(HWND(w as _), &mut old).ok()?;
                SetWindowDisplayAffinity(HWND(w as _), WDA_EXCLUDEFROMCAPTURE).ok()?;
            }
            Some((w, old))
        }).collect();
        if !done.is_empty() {
            // Que la composición en pantalla ya no las tenga.
            for _ in 0..2 {
                let _ = unsafe { DwmFlush() };
            }
        }
        Self(done)
    }
}
impl Drop for Hide {
    fn drop(&mut self) {
        for &(w, old) in &self.0 {
            let _ = unsafe { SetWindowDisplayAffinity(HWND(w as _), WINDOW_DISPLAY_AFFINITY(old)) };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub handle: isize,
    pub zone: Zone,
    /// Zona sin la barra de tareas.
    pub work: Zone,
    pub scale: f32,
}
/// El hilo debe ser Per-Monitor V2: si no, Windows da medidas escaladas.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
        let (mut i, mut dpi, mut y) = (MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() }, 96, 96);
        if GetMonitorInfoW(m, &mut i).as_bool() {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            (*(p.0 as *mut Vec<Screen>)).push(Screen { handle: m.0 as isize, zone: i.rcMonitor.into(), work: i.rcWork.into(), scale: dpi as f32 / 96.0 });
        }
        true.into()
    }
    let mut v = Vec::<Screen>::new();
    // SAFETY: la enumeración termina antes de volver.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut v as isize)) };
    v
}
/// Ventanas a la vista, de adelante hacia atrás. No lee títulos.
pub fn windows(skip: &[isize]) -> Vec<Zone> {
    unsafe extern "system" fn add(h: HWND, p: LPARAM) -> BOOL {
        let (skip, out) = &mut *(p.0 as *mut (&[isize], Vec<Zone>));
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        // Las que dejan pasar los clics son adornos sobre toda la pantalla (contadores, filtros de color).
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || ex.contains(WS_EX_TRANSPARENT) || skip.contains(&(h.0 as isize)) {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let mut name = [0u16; 16];
        let n = GetClassNameW(h, &mut name) as usize;
        let desktop = ["Progman", "WorkerW"].iter().any(|d| d.encode_utf16().eq(name[..n].iter().copied()));
        let mut r = RECT::default();
        // El rectángulo normal incluye los bordes invisibles.
        if cloaked == 0 && !desktop && DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_ok() {
            let z = Zone::from(r);
            if z.w > 8 && z.h > 8 {
                out.push(z);
            }
        }
        true.into()
    }
    let mut state: (&[isize], Vec<Zone>) = (skip, Vec::new());
    // SAFETY: la enumeración termina antes de volver.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut state as isize)) };
    state.1
}
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Copia los píxeles que se ven en `zone`: de toda la pantalla, o del área cliente de una ventana.
pub fn grab(from: Option<HWND>, zone: Zone) -> Result<Pixels> {
    if zone.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: cada objeto de GDI se libera en este mismo bloque; `bits` vale mientras vive `bitmap`.
    unsafe {
        let screen = GetDC(from);
        if screen.is_invalid() {
            return Err(Error::from_thread());
        }
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: zone.w, biHeight: -zone.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let r = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|bitmap| {
            let dc = CreateCompatibleDC(Some(screen));
            let old = SelectObject(dc, bitmap.into());
            // CAPTUREBLT: sin él faltarían las ventanas con transparencia.
            let r = BitBlt(dc, 0, 0, zone.w, zone.h, Some(screen), zone.x, zone.y, SRCCOPY | CAPTUREBLT).map(|()| {
                let _ = GdiFlush();
                let mut data = std::slice::from_raw_parts(bits.cast::<u8>(), zone.w as usize * zone.h as usize * 4).to_vec();
                data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
                Pixels { width: zone.w as u32, height: zone.h as u32, data }
            });
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap.into());
            r
        });
        ReleaseDC(from, screen);
        r
    }
}

/// Un monitor congelado en el instante de la captura.
#[derive(Clone, Debug)]
pub struct Frozen {
    pub screen: Screen,
    pub image: Arc<Pixels>,
}
/// Foto de todos los monitores.
#[derive(Clone, Debug, Default)]
pub struct Shot {
    pub parts: Vec<Frozen>,
    pub windows: Vec<Zone>,
}
impl Shot {
    pub fn take(own: &[isize]) -> Result<Self> {
        let _hidden = Hide::new(own);
        let screens = screens();
        let windows = windows(own);
        let parts = screens.into_iter().map(|s| Ok(Frozen { screen: s, image: Arc::new(grab(None, s.zone)?) })).collect::<Result<Vec<_>>>()?;
        if parts.is_empty() { Err(E_FAIL.into()) } else { Ok(Self { parts, windows }) }
    }
    pub fn part_at(&self, p: (i32, i32)) -> Option<&Frozen> {
        self.parts.iter().find(|f| f.screen.zone.contains(p))
    }
    pub fn pixel(&self, p: (i32, i32)) -> Option<[u8; 3]> {
        let f = self.part_at(p)?;
        let i = ((p.1 - f.screen.zone.y) as usize * f.image.width as usize + (p.0 - f.screen.zone.x) as usize) * 4;
        f.image.data.get(i..i + 3).map(|b| [b[2], b[1], b[0]])
    }
    /// Recorta; puede abarcar varios monitores. Lo que no cubre ninguno queda negro.
    pub fn crop(&self, zone: Zone) -> Pixels {
        let z = zone.max_one();
        let mut data = [0, 0, 0, 255].repeat(z.w as usize * z.h as usize);
        for f in &self.parts {
            let c = z.intersect(&f.screen.zone);
            for y in c.y..c.y + c.h {
                let from = ((y - f.screen.zone.y) as usize * f.image.width as usize + (c.x - f.screen.zone.x) as usize) * 4;
                let to = ((y - z.y) as usize * z.w as usize + (c.x - z.x) as usize) * 4;
                data[to..to + c.w as usize * 4].copy_from_slice(&f.image.data[from..from + c.w as usize * 4]);
            }
        }
        Pixels { width: z.w as u32, height: z.h as u32, data }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn flat(x: i32, w: i32, v: u8) -> Frozen {
        let zone = Zone::new(x, 0, w, 4);
        Frozen { screen: Screen { handle: 0, zone, work: zone, scale: 1.0 }, image: Arc::new(Pixels { width: w as u32, height: 4, data: [v, v + 1, v + 2, 255].repeat(w as usize * 4) }) }
    }
    #[test]
    fn recorta_a_traves_de_monitores() {
        let s = Shot { parts: vec![flat(-10, 10, 10), flat(0, 8, 50)], windows: vec![] };
        let p = s.crop(Zone::new(-2, 1, 4, 6));
        assert_eq!((p.width, p.height), (4, 6));
        assert_eq!([p.data[0], p.data[4], p.data[8], p.data[12]], [10, 10, 50, 50]);
        assert_eq!(p.data[3 * 16..3 * 16 + 4], [0, 0, 0, 255], "fuera de los monitores");
        assert_eq!(s.pixel((3, 3)), Some([52, 51, 50]));
        assert_eq!(s.pixel((8, 3)), None);
    }
    #[test]
    fn hay_monitores() {
        let s = screens();
        assert!(!s.is_empty() && s.iter().all(|s| s.scale >= 1.0 && !s.zone.is_empty()));
    }
}
