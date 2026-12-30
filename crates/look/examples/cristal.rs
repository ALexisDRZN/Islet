//! Prueba del vidrio con ventanas propias: una de fondo con un dibujo inventado y otra encima. No lee nada ajeno: la
//! copia de pantalla abarca solo la ventana de fondo.
//! `cristal <frost|liquid|nada> <segundos> <fijo|movil|anima> <salida.png|-> [pid de dwm|-] [chica] [clara]`
use islet_gfx::{save_png, Color, Gfx, Island, Rect, Text, Weight};
use islet_look::{paint, Glass, Material, Rgb, Theme};
use std::time::{Duration, Instant};
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, Performance::*, Threading::*};
use windows::Win32::UI::{HiDpi::*, WindowsAndMessaging::*};

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    DefWindowProcW(h, m, w, l)
}
fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}
fn cpu() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u).unwrap() };
    let s = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    s(&t[2]) + s(&t[3])
}
struct Meter(PDH_HQUERY, Vec<(String, PDH_HCOUNTER)>);
impl Meter {
    fn new(pid: &str) -> Self {
        unsafe {
            let mut q = PDH_HQUERY::default();
            PdhOpenQueryW(None, 0, &mut q);
            let mut v = Vec::new();
            for (n, p) in [("GPU de dwm", format!("\\GPU Engine(pid_{pid}_*)\\Utilization Percentage")), ("CPU de dwm (de un núcleo)", "\\Process(dwm*)\\% Processor Time".into())] {
                let mut c = PDH_HCOUNTER::default();
                if PdhAddEnglishCounterW(q, &HSTRING::from(p), 0, &mut c) == 0 {
                    v.push((n.to_string(), c));
                }
            }
            PdhCollectQueryData(q);
            Self(q, v)
        }
    }
    fn read(&self) {
        unsafe {
            PdhCollectQueryData(self.0);
            for (n, c) in &self.1 {
                let (mut size, mut count) = (0, 0);
                PdhGetFormattedCounterArrayW(*c, PDH_FMT(512 | 0x8000), &mut size, &mut count, None);
                let mut b = vec![0u64; size as usize / 8 + 1];
                PdhGetFormattedCounterArrayW(*c, PDH_FMT(512 | 0x8000), &mut size, &mut count, Some(b.as_mut_ptr().cast()));
                let items = std::slice::from_raw_parts(b.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize);
                println!("{n}: {:.2} %", items.iter().map(|i| i.FmtValue.Anonymous.doubleValue).sum::<f64>());
            }
        }
    }
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let material = match a[1].as_str() {
        "frost" => Some(Material::Frost),
        "liquid" => Some(Material::Liquid),
        _ => None,
    };
    let secs: f32 = a[2].parse().unwrap();
    let moving = a[3] == "movil";
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("IsletPruebaVidrio"), ..Default::default() });
        let s = GetDpiForSystem() as f32 / 96.0;
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut area).cast()), Default::default())?;
        let (lw, lh) = (620.0f32, 400.0f32);
        let (pw, ph) = ((lw * s) as i32, (lh * s) as i32);
        let (x, y) = (area.left, area.bottom - ph);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let make = || CreateWindowExW(ex, w!("IsletPruebaVidrio"), w!("Prueba de vidrio de Islet"), WS_POPUP, x, y, pw, ph, None, None, Some(inst), None);
        let (back, top) = (make()?, make()?);
        let gfx = Gfx::new()?;
        let mut tb = gfx.window_target(back, pw as u32, ph as u32)?;
        let mut tt = gfx.window_target(top, pw as u32, ph as u32)?;
        let scene = |c: &islet_gfx::Canvas, t: f32| {
            let r = c.bounds();
            c.fill_gradient(r, 0.0, Color::hex(0xF4F1E8), Color::hex(0x7FB8E6), 60.0);
            for i in 0..16 {
                let x = i as f32 * 40.0;
                c.fill_round(Rect::new(x, 0.0, 14.0, r.h), 0.0, Color::hex([0xE4572E, 0x17BEBB, 0xFFC914, 0x2E282A][i % 4]).alpha(0.75));
            }
            for i in 0..13 {
                let q = Rect::new(20.0, 8.0 + i as f32 * 30.0, 580.0, 22.0);
                c.text("Texto inventado para probar la refracción 0123456789 ABCDEFG", q, &Text::new(17.0, Color::BLACK).weight(Weight::Bold));
            }
            c.circle((310.0 + 200.0 * (t * 1.3).cos(), 150.0 + 90.0 * (t * 1.9).sin()), 34.0, Color::hex(0xD81E5B));
        };
        tb.draw(s, |c| scene(c, 0.6))?;
        let big = Island::new(Rect::new(60.0, 40.0, 500.0, 220.0), 30.0, 30.0, 0.0);
        let shapes = if a.iter().any(|s| s == "chica") { vec![Island::new(Rect::new(215.0, 60.0, 190.0, 36.0), 18.0, 18.0, 0.0)] } else { vec![big] };
        let t0 = Instant::now();
        let mut glass = if material.is_some() { drop(Glass::new(top)?); Some(Glass::new(top)?) } else { None };
        if let Some(g) = &mut glass {
            g.update(&shapes, s, material.unwrap(), 1.0)?;
            println!("crear el vidrio: {:?}", t0.elapsed());
        }
        let m = material.unwrap_or_default();
        let bg = if a.iter().any(|s| s == "clara") { 0xF6F4F0 } else { 0x0C0D0F };
        let p = Theme { material: m, ..Theme::new("Prueba", Rgb::hex(bg), Rgb::hex(0x74E4BC)) }.palette();
        let face = |c: &islet_gfx::Canvas, big: &Island| {
            let tall = big.rect.h > 200.0;
            paint(c, big, &p, m, 1.0);
            c.island_stroke(big, c.hairline(), p.edge);
            let r = big.rect.inset_xy(18.0, 0.0);
            c.text("Islet sobre vidrio", Rect { h: big.rect.h * if tall { 0.45 } else { 1.0 }, ..r }, &Text::new(if tall { 22.0 } else { 13.0 }, p.text).weight(Weight::Semibold));
            if tall {
                c.text("Segundo tono, el de las descripciones", Rect::new(r.x, r.y + 90.0, r.w, 20.0), &Text::new(13.0, p.text2));
                c.text("Tercer tono, once píxeles", Rect::new(r.x, r.y + 118.0, r.w, 18.0), &Text::new(11.0, p.text3));
                c.text("Acento", Rect::new(r.x, r.y + 146.0, r.w, 20.0), &Text::new(13.0, p.accent));
            }
        };
        tt.draw(s, |c| face(c, &shapes[0]))?;
        for h in [back, top] {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let begin = Instant::now();
        let (mut meter, mut c0, mut shot, mut frames) = (None, 0.0, false, 0);
        while begin.elapsed().as_secs_f32() < secs {
            pump();
            let t = begin.elapsed().as_secs_f32();
            if moving {
                tb.draw(s, |c| scene(c, t))?;
                frames += 1;
            } else if a[3] == "anima" {
                let k = 0.5 + 0.5 * (t * 5.0).sin();
                let (w, h) = (190.0 + 310.0 * k, 36.0 + 184.0 * k);
                let i = Island::new(Rect::new(310.0 - w / 2.0, 40.0, w, h), 18.0 + 12.0 * k, 18.0 + 12.0 * k, 0.0);
                tt.draw(s, |c| face(c, &i))?;
                if let Some(g) = &mut glass {
                    g.update(&[i], s, m, 1.0)?;
                }
                frames += 1;
            } else {
                MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            if t > 0.8 && !shot {
                shot = true;
                if a[4] != "-" {
                    shoot(x, y, pw, ph, &a[4])?;
                }
                meter = a.get(5).filter(|p| *p != "-").map(|p| Meter::new(p));
                (c0, frames) = (cpu(), 0);
            }
        }
        println!("CPU propia: {:.2} s en {:.1} s, {frames} cuadros propios", cpu() - c0, secs - 0.8);
        if let Some(m) = meter {
            m.read();
        }
        drop(glass);
        drop((tb, tt));
        for h in [top, back] {
            let _ = DestroyWindow(h);
        }
        pump();
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
unsafe fn shoot(x: i32, y: i32, w: i32, h: i32, path: &str) -> Result<()> {
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(Some(screen));
    let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
    let old = SelectObject(dc, bmp.into());
    BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY)?;
    let mut data = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
    data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    SelectObject(dc, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(dc);
    ReleaseDC(None, screen);
    save_png(&islet_core::Pixels { width: w as u32, height: h as u32, data }, std::path::Path::new(path))
}
