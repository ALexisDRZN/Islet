//! `cargo run -p islet-capture --example shots -- <carpeta> [escala] [tema] [nombre]`
use islet_capture::{shot, SHOTS};
use islet_core::Theme;

fn main() -> windows::core::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(a.first().expect("falta la carpeta"));
    let scale = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let gfx = islet_gfx::Gfx::new_warp()?;
    std::fs::create_dir_all(&dir)?;
    for t in Theme::ALL {
        let theme = format!("{t:?}").to_lowercase();
        for name in SHOTS {
            if a.get(2).is_none_or(|x| *x == theme) && a.get(3).is_none_or(|x| x == name) {
                shot(&gfx, name, t, scale, &dir.join(format!("{name}-{theme}.png")))?;
            }
        }
    }
    Ok(())
}
