//! `cargo run -p islet-web --example shots -- carpeta`: dibuja la barra y los paneles sin abrir ventanas.
use islet_core::Theme;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or("falta la carpeta")?);
    std::fs::create_dir_all(&dir)?;
    let gfx = islet_gfx::Gfx::new_warp()?;
    for name in ["page", "loading", "insecure", "permission", "blocked", "empty", "opening", "missing", "crashed", "folder", "long-origin"] {
        islet_web::shot(&gfx, name, Theme::Ink, 2.0, &dir.join(format!("{name}.png")))?;
    }
    for t in Theme::ALL {
        islet_web::shot(&gfx, "permission", t, 2.0, &dir.join(format!("tema-{t:?}.png")))?;
    }
    Ok(())
}
