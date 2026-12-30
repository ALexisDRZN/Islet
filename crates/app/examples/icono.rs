//! Genera los PNG del icono en `crates/app/assets`. Correr solo si cambia el dibujo: `cargo run -p islet --example icono`.
use islet_gfx::{Canvas, Color, Gfx, Island, Rect};
use std::path::Path;

fn draw(c: &Canvas, n: f32) {
    let k = n / 64.0;
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(x * k, y * k, w * k, h * k);
    // En tamaños chicos el dibujo llena más el lienzo: si no, se pierde en la bandeja.
    let m = if n <= 24.0 { 1.0 } else { 3.0 };
    let tile = Island::new(r(m, m, 64.0 - 2.0 * m, 64.0 - 2.0 * m), 17.0 * k, 17.0 * k, 0.0);
    c.island_gradient(&tile, Color::hex(0x232A33), Color::hex(0x0B0D10), 90.0);
    c.island_stroke(&tile, (1.4 * k).max(0.8), Color::WHITE.alpha(0.16));
    // La isla y su burbuja, sobre dos líneas de agua.
    let mint = Color::hex(0x74E4BC);
    let y = if n <= 24.0 { 20.0 } else { 19.0 };
    c.fill_round(r(12.0, y, 27.0, 13.0), 6.5 * k, mint);
    c.circle((46.5 * k, (y + 6.5) * k), 6.0 * k, mint);
    let wave = |y: f32, x0: f32, x1: f32, a: f32| {
        let p: Vec<(f32, f32)> = (0..=24).map(|i| i as f32 / 24.0).map(|t| ((x0 + (x1 - x0) * t) * k, (y + 1.7 * (t * std::f32::consts::TAU * 1.5).sin()) * k)).collect();
        c.polyline(&p, (3.2 * k).max(1.1), Color::WHITE.alpha(a));
    };
    wave(y + 21.0, 14.0, 50.0, 0.85);
    if n > 24.0 {
        wave(y + 29.0, 21.0, 43.0, 0.42);
    }
}

fn main() -> windows::core::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir).expect("assets");
    let gfx = Gfx::new_warp()?;
    for n in [16u32, 20, 24, 32, 40, 48, 64, 256] {
        gfx.render_to_png(n, n, 1.0, &dir.join(format!("icono-{n}.png")), |c| draw(c, n as f32))?;
    }
    Ok(())
}
