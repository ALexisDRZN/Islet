//! Hojas para revisar el aspecto: `cargo run -p islet-widgets --example hojas -- <carpeta> [tipo]`.
use islet_core::Theme;
use islet_gfx::Gfx;
use islet_widgets::{demo::{self, sheet::{kinds, panel, Look}}, Data, Kind};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(args.first().ok_or("falta la carpeta")?);
    std::fs::create_dir_all(&dir)?;
    let only = args.get(1).map_or("", String::as_str);
    let g = Gfx::new()?;
    let now = demo::now();
    let (data, none) = (demo::data(&now), Data { h24: true, ..Data::default() });
    let look = |theme, data| Look { theme: islet_widgets::Palette::from(theme), data, opts: demo::opts(now.local.date), glass: true, mouse: None, editing: false };
    for (name, theme) in [("oscuro", Theme::Ink), ("claro", Theme::Paper)] {
        for (i, k) in Kind::ALL.chunks(3).enumerate() {
            if only.is_empty() || only == format!("{name}{i}") {
                kinds(&g, k, &look(theme, &data), 1.5, &dir.join(format!("{name}-{i}.png")))?;
            }
        }
        let digital = Look { opts: islet_widgets::Opts { digital: true, seconds: true, visualizer: false, ..demo::opts(now.local.date) }, ..look(theme, &data) };
        kinds(&g, &[Kind::Clock, Kind::Music], &digital, 1.5, &dir.join(format!("{name}-variantes.png")))?;
        panel(&g, theme, None, &dir.join(format!("{name}-paleta.png")))?;
        panel(&g, theme, Some(Kind::Countdown), &dir.join(format!("{name}-opciones.png")))?;
        kinds(&g, &[Kind::Weather, Kind::Todo], &Look { editing: true, ..look(theme, &data) }, 1.5, &dir.join(format!("{name}-edicion.png")))?;
    }
    for (i, k) in [&[Kind::Weather, Kind::Music, Kind::System][..], &[Kind::Note, Kind::Todo, Kind::Countdown], &[Kind::Battery, Kind::Mixer, Kind::Apps]].iter().enumerate() {
        let empty = Look { opts: Default::default(), ..look(Theme::Ink, &none) };
        kinds(&g, k, &empty, 1.0, &dir.join(format!("vacios-{i}.png")))?;
    }
    // Sobre un fondo animado no hay vidrio: tarjetas lisas.
    for (i, k) in Kind::ALL.chunks(6).enumerate() {
        for t in [Theme::Ink, Theme::Aurora, Theme::Paper] {
            kinds(&g, k, &Look { glass: false, ..look(t, &data) }, 1.0, &dir.join(format!("lisas-{t:?}-{i}.png").to_lowercase()))?;
        }
    }
    for t in [Theme::Aurora, Theme::Ember, Theme::Moss] {
        kinds(&g, &[Kind::Weather, Kind::Music], &look(t, &data), 1.0, &dir.join(format!("tema-{t:?}.png").to_lowercase()))?;
    }
    Ok(())
}
