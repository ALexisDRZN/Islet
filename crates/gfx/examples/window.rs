//! Ventana real de 3 s que no recibe clics ni foco: comprueba composición, transparencia por píxel,
//! cambios de tamaño y recuperación al perder el dispositivo. Lee de vuelta la pantalla solo dentro de sí misma.
use islet_gfx::*;
use std::time::{Duration, Instant};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::{HiDpi::*, WindowsAndMessaging::*};

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// Segundos de procesador usados por este proceso.
unsafe fn cpu() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
    [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum()
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        // Fondo propio de color conocido: así se comprueba la transparencia sin mirar la pantalla del usuario.
        let back_brush = CreateSolidBrush(COLORREF(0x00C08040));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("IsletGfxPrueba"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("IsletGfxFondo"), hbrBackground: back_brush, ..Default::default() });
        let quiet = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let scale = GetDpiForSystem() as f32 / 96.0;
        let px = |n: f32| (n * scale).round() as i32;
        let (x, y) = (px(40.0), px(120.0));
        let back = CreateWindowExW(quiet | WS_EX_LAYERED, w!("IsletGfxFondo"), None, WS_POPUP, x, y, px(420.0), px(180.0), None, None, Some(inst), None)?;
        SetLayeredWindowAttributes(back, COLORREF(0), 255, LWA_ALPHA)?;
        let hwnd = CreateWindowExW(quiet | WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP, w!("IsletGfxPrueba"), None, WS_POPUP, x, y, px(420.0), px(180.0), None, None, Some(inst), None)?;
        let gfx = if std::env::args().any(|a| a == "warp") { Gfx::new_warp()? } else { Gfx::new()? };
        let mut target = gfx.window_target(hwnd, px(220.0) as u32, px(60.0) as u32)?;
        let _ = ShowWindow(back, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let start = Instant::now();
        let (mut frames, mut worst, mut recovery, mut lost, mut checked) = (0u32, Duration::ZERO, Duration::ZERO, false, false);
        let cpu0 = cpu();
        while start.elapsed() < Duration::from_secs(3) {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            let t = start.elapsed().as_secs_f32();
            let k = (0.5 - (t * 2.0).cos() * 0.5).clamp(0.0, 1.0);
            // A media prueba, la pérdida simulada: debe seguir dibujando en la misma ventana.
            let losing = t > 1.5 && !lost;
            if losing {
                lost = true;
                gfx.simulate_device_loss();
                assert!(target.needs_redraw());
            }
            let (w, h) = (220.0 + 200.0 * k, 60.0 + 120.0 * k);
            target.resize(px(w) as u32, px(h) as u32)?;
            let one = Instant::now();
            target.draw(scale, |c| {
                let i = Island::new(Rect::new(20.0, 10.0, w - 40.0, h - 30.0), 18.0 + 8.0 * k, 18.0 + 8.0 * k, 0.0);
                c.island_shadow(&i, 16.0, 4.0, Color::BLACK.alpha(0.5));
                c.island_fill(&i, Color::hex(0x0B0C0E));
                c.island_stroke(&i, 1.0, Color::WHITE.alpha(0.12));
                c.clip_island(&i, |c| c.text("Islet · prueba de 3 s", i.rect, &Text::new(13.0, Color::WHITE).weight(Weight::Semibold).center()));
            })?;
            if losing {
                recovery = one.elapsed();
            } else if frames > 5 {
                worst = worst.max(one.elapsed());
            }
            frames += 1;
            if t > 2.2 && !checked {
                checked = true;
                let dc = GetDC(None);
                let at = |dx: f32, dy: f32| GetPixel(dc, x + px(dx), y + px(dy)).0;
                // El fondo se ve por la esquina vacía; dentro de la isla, no.
                println!("esquina vacía {:06X} (fondo C08040), dentro de la isla {:06X} (0E0C0B), en BGR", at(2.0, 2.0), at(40.0, 25.0));
                ReleaseDC(None, dc);
                let under = WindowFromPoint(POINT { x: x + px(60.0), y: y + px(30.0) });
                println!("los clics atraviesan la isla: {}", under != hwnd && under != back);
            }
        }
        println!("{frames} cuadros en 3 s, CPU {:.2} ms por cuadro, el más lento {worst:?}, recuperar el dispositivo {recovery:?}, escala {scale}, WARP {}", (cpu() - cpu0) * 1000.0 / frames as f64, gfx.is_software());
        drop(target);
        DestroyWindow(hwnd)?;
        DestroyWindow(back)?;
        let _ = DeleteObject(back_brush.into());
    }
    Ok(())
}
