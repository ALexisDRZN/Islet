//! El fondo de pantalla real, desenfocado, detrás de cada tarjeta. Se calcula una vez por cambio de fondo, a un octavo de
//! tamaño, y cada widget guarda su pedazo ya teñido: dibujar una tarjeta cuesta lo que una imagen pequeña.
use crate::{grid::Px, picture, theme::Palette};
use islet_core::Pixels;
use islet_gfx::Color;
use std::path::{Path, PathBuf};
use windows::core::{Result, BOOL, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::{HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2}, Shell::*, WindowsAndMessaging::*};

/// Píxeles de pantalla por cada uno de la copia.
const DOWN: f32 = 8.0;
/// Radio del desenfoque, en píxeles de la copia.
const BLUR: usize = 3;

/// Lo que se ve en un monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub screen: Px,
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
}

/// Dónde dibuja Windows la imagen, en píxeles del escritorio virtual.
fn place(fit: DESKTOP_WALLPAPER_POSITION, (iw, ih): (f32, f32), screen: Px, all: Px) -> (f32, f32, f32, f32) {
    let a = if fit == DWPOS_SPAN { all } else { screen };
    let (l, t, w, h) = (a.l as f32, a.t as f32, a.w() as f32, a.h() as f32);
    let k = match fit {
        DWPOS_STRETCH => return (l, t, w, h),
        DWPOS_TILE => return (l, t, iw, ih),
        DWPOS_CENTER => 1.0,
        DWPOS_FIT => (w / iw).min(h / ih),
        _ => (w / iw).max(h / ih),
    };
    (l + (w - iw * k) / 2.0, t + (h - ih * k) / 2.0, iw * k, ih * k)
}

impl Shot {
    pub fn flat(screen: Px, c: [f32; 3]) -> Self {
        Self { screen, w: 1, h: 1, rgb: vec![c] }
    }
    /// `load` recibe el tamaño al que se verá la imagen (ya reducido) según sus medidas.
    fn compose(screen: Px, all: Px, fit: DESKTOP_WALLPAPER_POSITION, back: [f32; 3], load: impl FnOnce(&mut dyn FnMut(u32, u32) -> (u32, u32)) -> Result<Pixels>) -> Self {
        let mut at = (0.0, 0.0, 0.0, 0.0);
        let img = load(&mut |iw, ih| {
            at = place(fit, (iw as f32, ih as f32), screen, all);
            (((at.2 / DOWN).round() as u32).max(1), ((at.3 / DOWN).round() as u32).max(1))
        });
        let Ok(img) = img else { return Self::flat(screen, back) };
        let (w, h) = (((screen.w() as f32 / DOWN).ceil() as usize).max(1), ((screen.h() as f32 / DOWN).ceil() as usize).max(1));
        let (iw, ih) = (img.width as i64, img.height as i64);
        let mut rgb = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let u = (((screen.l as f32 - at.0) + (x as f32 + 0.5) * DOWN) / at.2 * iw as f32).floor() as i64;
                let v = (((screen.t as f32 - at.1) + (y as f32 + 0.5) * DOWN) / at.3 * ih as f32).floor() as i64;
                let (u, v, out) = if fit == DWPOS_TILE { (u.rem_euclid(iw), v.rem_euclid(ih), false) } else { (u.clamp(0, iw - 1), v.clamp(0, ih - 1), u < 0 || v < 0 || u >= iw || v >= ih) };
                let i = ((v * iw + u) * 4) as usize;
                let (p, a) = (&img.data[i..i + 4], img.data[i + 3] as f32 / 255.0);
                // En "Ajustar" la orilla cae a medio píxel: hasta uno de más se considera imagen.
                let outside = out && fit != DWPOS_FILL && fit != DWPOS_SPAN && fit != DWPOS_STRETCH;
                rgb.push(if outside { back } else { [2, 1, 0].map(|c| p[c] as f32 / 255.0 + back[2 - c] * (1.0 - a)) });
            }
        }
        // Tres pasadas de caja son casi una gaussiana.
        for _ in 0..3 {
            rgb = box_blur(&rgb, w, h, BLUR, false);
            rgb = box_blur(&rgb, w, h, BLUR, true);
        }
        Self { screen, w, h, rgb }
    }
    /// Imagen inventada en vez del fondo real, para pruebas.
    pub fn of(screen: Px, p: &Pixels) -> Self {
        Self::compose(screen, screen, DWPOS_FILL, [0.0; 3], |size| {
            let (w, h) = size(p.width, p.height);
            let at = |x: u32, y: u32| ((y * p.height / h * p.width + x * p.width / w) * 4) as usize;
            Ok(Pixels { width: w, height: h, data: (0..w * h).flat_map(|i| p.data[at(i % w, i / w)..][..4].to_vec()).collect() })
        })
    }
    /// Color en un punto de la pantalla, suavizado.
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let (u, v) = (((x - self.screen.l as f32) / DOWN - 0.5).clamp(0.0, self.w as f32 - 1.0), ((y - self.screen.t as f32) / DOWN - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (i, j) = (u as usize, v as usize);
        let (a, b) = (u - i as f32, v - j as f32);
        let at = |i: usize, j: usize| self.rgb[j.min(self.h - 1) * self.w + i.min(self.w - 1)];
        let (p, q, r, s) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        [0, 1, 2].map(|c| (p[c] * (1.0 - a) + q[c] * a) * (1.0 - b) + (r[c] * (1.0 - a) + s[c] * a) * b)
    }
    /// El pedazo detrás de `r`, teñido lo justo para que todo lo que va encima se lea (4.5:1).
    pub fn card(&self, r: Px, p: &Palette) -> Pixels {
        let (w, h) = (((r.w() as f32 / DOWN).ceil() as u32 + 1).max(2), ((r.h() as f32 / DOWN).ceil() as u32 + 1).max(2));
        let bg = [p.bg.r, p.bg.g, p.bg.b];
        let mut px: Vec<[f32; 3]> = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = self.sample(r.l as f32 + (x as f32 + 0.5) / w as f32 * r.w() as f32, r.t as f32 + (y as f32 + 0.5) / h as f32 * r.h() as f32);
                // El tinte apaga los colores: se avivan antes.
                let l = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
                px.push(c.map(|v| (l + (v - l) * 1.45).clamp(0.0, 1.0)));
            }
        }
        let mix = |c: &[f32; 3], a: f32| [0, 1, 2].map(|i| c[i] + (bg[i] - c[i]) * a);
        let color = |c: [f32; 3]| Color::rgb(c[0], c[1], c[2]);
        let reads = |a: f32| px.iter().step_by(3).all(|c| { let b = color(mix(c, a)); p.inks().iter().all(|i| i.contrast(b) >= 4.5) });
        let a = (0..18).map(|i| 0.60 + i as f32 * 0.02).find(|a| reads(*a)).unwrap_or(0.95);
        let data = px.iter().flat_map(|c| { let c = mix(c, a); [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0 + 0.5) as u8) }).collect();
        Pixels { width: w, height: h, data }
    }
}
fn box_blur(src: &[[f32; 3]], w: usize, h: usize, r: usize, vertical: bool) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0; 3]; src.len()];
    let (lines, len) = if vertical { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| if vertical { i * w + line } else { line * w + i };
    let k = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let get = |i: isize| src[at(line, i.clamp(0, len as isize - 1) as usize)];
        let mut sum = [0.0f32; 3];
        for i in -(r as isize)..=r as isize {
            let p = get(i);
            (0..3).for_each(|c| sum[c] += p[c]);
        }
        for i in 0..len {
            out[at(line, i)] = sum.map(|s| s * k);
            let (add, sub) = (get((i + r + 1) as isize), get(i as isize - r as isize));
            (0..3).for_each(|c| sum[c] += add[c] - sub[c]);
        }
    }
    out
}

fn take(p: PWSTR) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: cadena de COM terminada en cero, que toca liberar aquí.
    unsafe {
        let s = std::ffi::OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        s.into()
    }
}
pub fn themes_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Themes")
}
/// Lee (solo lee) el fondo de cada monitor. Vacío: no se sabe qué hay detrás y toca color liso. Tarda lo que tarde en
/// decodificarse la imagen: llamarlo fuera del hilo de las ventanas, con COM iniciado.
pub fn read() -> Vec<Shot> {
    // SAFETY: solo cambia cómo ve los píxeles este hilo.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if live_wallpaper() {
        return Vec::new();
    }
    let ask = || -> Result<Vec<Shot>> {
        // SAFETY: interfaz de solo lectura; los textos se liberan en `take`.
        unsafe {
            let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            let fit = d.GetPosition().unwrap_or(DWPOS_FILL);
            let c = d.GetBackgroundColor().map_or(0, |c| c.0);
            let back = [c & 255, c >> 8 & 255, c >> 16 & 255].map(|v| v as f32 / 255.0);
            let mut screens = Vec::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let id = d.GetMonitorDevicePathAt(i)?;
                // Un monitor apagado sigue en la lista, sin rectángulo.
                if let Ok(r) = d.GetMonitorRECT(id) {
                    screens.push((Px::new(r.left, r.top, r.right, r.bottom), d.GetWallpaper(id).ok().map(take).filter(|p| !p.as_os_str().is_empty())));
                }
                CoTaskMemFree(Some(id.0.cast()));
            }
            let all = screens.iter().map(|s| s.0).reduce(|a, b| Px::new(a.l.min(b.l), a.t.min(b.t), a.r.max(b.r), a.b.max(b.b))).unwrap_or_default();
            // Presentación, Contenido destacado o un original movido: Windows guarda su copia aquí.
            let copy = themes_dir().join("TranscodedWallpaper");
            let one = |(screen, path): (Px, Option<PathBuf>)| {
                let Some(path) = path else { return Shot::flat(screen, back) };
                let path: &Path = if path.is_file() { &path } else { &copy };
                Shot::compose(screen, all, fit, back, |size| picture::load(path, size))
            };
            Ok(screens.into_iter().map(one).collect())
        }
    };
    ask().unwrap_or_default()
}

/// ¿Otro programa dibuja el escritorio (Wallpaper Engine, Lively)? Todos meten su ventana dentro de las del Explorador. Entonces
/// el fondo de Windows no es lo que se ve, y leer el suyo obligaría a pedirle una copia de la pantalla al Explorador.
fn live_wallpaper() -> bool {
    unsafe extern "system" fn child(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` apunta a la tupla de quien llama durante la enumeración.
        let (shell, found) = unsafe { &mut *(l.0 as *mut (u32, bool)) };
        let (mut pid, mut r) = (0, RECT::default());
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let _ = GetWindowRect(h, &mut r);
            if pid != *shell && pid != 0 && IsWindowVisible(h).as_bool() && r.right - r.left > 600 && r.bottom - r.top > 400 {
                *found = true;
            }
        }
        BOOL::from(!*found)
    }
    // SAFETY: consultas sobre ventanas ajenas; si alguna desaparece, la llamada solo falla.
    unsafe {
        let mut state = (0u32, false);
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut state.0));
        let mut top = Vec::new();
        for class in [windows::core::w!("Progman"), windows::core::w!("WorkerW")] {
            let mut last = None;
            while let Ok(h) = FindWindowExW(None, last, class, None) {
                top.push(h);
                last = Some(h);
                if top.len() > 32 {
                    break;
                }
            }
        }
        for h in top {
            let _ = EnumChildWindows(Some(h), Some(child), LPARAM(&raw mut state as isize));
        }
        state.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::Theme;
    const S: Px = Px::new(0, 0, 1920, 1080);
    #[test]
    fn ajustes_del_fondo() {
        let two = Px::new(0, 0, 3840, 1080);
        assert_eq!(place(DWPOS_FILL, (1000.0, 1000.0), S, two), (0.0, -420.0, 1920.0, 1920.0));
        assert_eq!(place(DWPOS_FIT, (1000.0, 1000.0), S, two), (420.0, 0.0, 1080.0, 1080.0));
        assert_eq!(place(DWPOS_CENTER, (1000.0, 1000.0), S, two), (460.0, 40.0, 1000.0, 1000.0));
        assert_eq!(place(DWPOS_STRETCH, (10.0, 1000.0), S, two), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(place(DWPOS_SPAN, (3840.0, 1080.0), S, two), (0.0, 0.0, 3840.0, 1080.0));
        assert_eq!(place(DWPOS_TILE, (100.0, 50.0), Px::new(1920, 0, 3840, 1080), two), (1920.0, 0.0, 100.0, 50.0));
    }
    /// Izquierda roja y derecha verde.
    fn halves(size: &mut dyn FnMut(u32, u32) -> (u32, u32), w: u32, h: u32) -> Result<Pixels> {
        let (w, h) = size(w, h);
        Ok(Pixels { width: w, height: h, data: (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 255, 255] } else { [0, 255, 0, 255] }).collect() })
    }
    fn is(c: [f32; 3], want: [f32; 3]) -> bool {
        c.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.03)
    }
    #[test]
    fn se_ve_lo_mismo_que_en_el_escritorio() {
        const R: [f32; 3] = [1.0, 0.0, 0.0];
        const G: [f32; 3] = [0.0, 1.0, 0.0];
        const B: [f32; 3] = [0.0, 0.0, 1.0];
        let s = Shot::compose(S, S, DWPOS_FIT, B, |z| halves(z, 1000, 1000));
        assert!(is(s.sample(50.0, 500.0), B) && is(s.sample(700.0, 500.0), R) && is(s.sample(1300.0, 500.0), G) && is(s.sample(1880.0, 500.0), B));
        // Extendido en dos monitores: cada uno ve su mitad.
        let (all, right) = (Px::new(0, 0, 3840, 1080), Px::new(1920, 0, 3840, 1080));
        let (a, b) = (Shot::compose(S, all, DWPOS_SPAN, B, |z| halves(z, 3840, 1080)), Shot::compose(right, all, DWPOS_SPAN, B, |z| halves(z, 3840, 1080)));
        assert!(is(a.sample(300.0, 500.0), R) && is(b.sample(2200.0, 500.0), G) && is(b.sample(3700.0, 500.0), G));
        let t = Shot::compose(S, S, DWPOS_TILE, B, |z| halves(z, 960, 540));
        assert!(is(t.sample(240.0, 100.0), R) && is(t.sample(720.0, 100.0), G) && is(t.sample(1200.0, 800.0), R));
        assert_eq!(Shot::compose(S, S, DWPOS_FILL, B, |_| Err(windows::Win32::Foundation::E_FAIL.into())), Shot::flat(S, B));
    }
    #[test]
    fn siempre_se_lee() {
        for t in Theme::ALL {
            let p = Palette::of(t);
            for c in [[1.0, 1.0, 1.0], [0.0, 0.0, 0.0], [1.0, 0.1, 0.1], [0.1, 0.9, 0.3], [0.5, 0.5, 0.5], [0.1, 0.2, 1.0], [1.0, 0.95, 0.2]] {
                let card = Shot::flat(S, c).card(Px::new(100, 100, 256, 256), &p);
                let b = Color::rgb(card.data[2] as f32 / 255.0, card.data[1] as f32 / 255.0, card.data[0] as f32 / 255.0);
                for i in p.inks() {
                    assert!(i.contrast(b) >= 4.4, "{t:?} sobre {c:?}: {:.2}", i.contrast(b));
                }
            }
            assert!(p.on_accent.contrast(p.accent) >= 4.5);
        }
    }
    #[test]
    fn leer_el_fondo_real_no_falla() {
        let _com = picture::Com::new();
        for s in read() {
            assert!(s.screen.w() > 0 && s.rgb.iter().flatten().all(|v| (-0.01..=1.01).contains(v)));
        }
    }
}
