//! Imágenes de ejemplo del velo y del editor, sobre un escritorio inventado.
use crate::{
    codes::{Code, CodeKind},
    color::{ColorFormat, Rgb},
    editor::{paint::{self, Btn, Draft, Model, Panel, Tool}, scene::{Item, Typing}},
    ocr::{OcrText, Word},
    os::{Frozen, Screen, Shot},
    style::Style,
    veil::{self, Look, Pick, Purpose},
    Then, Zone,
};
use islet_core::{Pixels, Theme};
use islet_gfx::{Canvas, Color, Gfx, Rect, Text, Weight};
use std::{path::Path, sync::Arc};
use windows::core::Result;

pub const NAMES: [&str; 11] = ["velo-ventana", "velo-zona", "cuentagotas", "editor", "editor-escribir", "editor-recortar", "editor-texto", "editor-codigo", "editor-aviso", "editor-angosto", "editor-vacio"];

/// Dibuja una de `NAMES`. Devuelve false si no existe.
pub fn shot(gfx: &Gfx, name: &str, theme: Theme, scale: f32, path: &Path) -> Result<bool> {
    if name.starts_with("velo") || name == "cuentagotas" {
        return veil(gfx, name, theme, scale, path);
    }
    let Some(m) = editor(gfx, name, theme, scale)? else { return Ok(false) };
    gfx.render_to_png(m.size.0 as u32, m.size.1 as u32, scale, path, |c| paint::paint(c, &m))?;
    Ok(true)
}

fn desk(c: &Canvas) {
    c.fill_gradient(c.bounds(), 0.0, Color::hex(0x27486B), Color::hex(0xC98A6B), 60.0);
    page(c, Rect::new(90.0, 80.0, 520.0, 400.0));
    let r = Rect::new(640.0, 190.0, 330.0, 330.0);
    c.shadow(r, 10.0, 30.0, Color::BLACK.alpha(0.35));
    c.fill_round(r, 10.0, Color::hex(0x20242B));
    c.text("Ventas por mes", Rect::new(664.0, 206.0, 280.0, 30.0), &Text::new(17.0, Color::WHITE).weight(Weight::Semibold));
    for (i, h) in [70.0, 110.0, 90.0, 160.0, 205.0, 180.0].into_iter().enumerate() {
        c.fill_round(Rect::new(668.0 + i as f32 * 47.0, 490.0 - h, 32.0, h), 5.0, Color::hex([0x5AA9E6, 0x7FC8F8, 0xF9C74F, 0xF9844A, 0xF25F5C, 0x90BE6D][i]));
    }
}
fn page(c: &Canvas, r: Rect) {
    c.shadow(r, 10.0, 30.0, Color::BLACK.alpha(0.35));
    c.fill_round(r, 10.0, Color::hex(0xFCFCFA));
    let mut b = r.inset(28.0);
    c.text("Plan del huerto", b.cut_top(40.0), &Text::new(26.0, Color::hex(0x1D2A22)).weight(Weight::Bold));
    for line in LINES {
        c.text(line, b.cut_top(28.0), &Text::new(15.0, Color::hex(0x3B463F)));
    }
    b.cut_top(14.0);
    for (r, k) in b.cut_top(110.0).columns(3, 12.0).zip([0x8CB369, 0xF4A259, 0x5B8E7D]) {
        c.fill_gradient(r, 8.0, Color::hex(k), Color::hex(k).mix(Color::WHITE, 0.35), 45.0);
    }
}
const LINES: [&str; 5] = ["Sembrar tomate y albahaca antes del 15 de marzo.", "Regar cada tercer día, temprano y al pie de la planta.", "Clave de la bodega: 4471-B", "Pedir seis costales de composta a la cooperativa.", "Revisar la malla sombra después de la lluvia."];

fn veil(gfx: &Gfx, name: &str, theme: Theme, scale: f32, path: &Path) -> Result<bool> {
    let (w, h) = (1060u32, 620u32);
    let image = Arc::new(gfx.render_to_pixels(w, h, scale, desk)?);
    let px = |x: f32, y: f32| ((x * scale) as i32, (y * scale) as i32);
    let zone = Zone::new(0, 0, image.width as i32, image.height as i32);
    let win = |x: f32, y: f32, w: f32, h: f32| Zone::new(px(x, y).0, px(x, y).1, px(w, h).0, px(w, h).1);
    let shot = Shot { parts: vec![Frozen { screen: Screen { handle: 0, zone, work: zone, scale }, image }], windows: vec![win(640.0, 190.0, 330.0, 330.0), win(90.0, 80.0, 520.0, 400.0)] };
    let mut pick = Pick::default();
    let mut purpose = Purpose::Zone(Then::Edit);
    match name {
        "velo-ventana" => pick.moved(px(420.0, 300.0), 4),
        "velo-zona" => {
            pick.down(px(655.0, 200.0));
            pick.moved(px(900.0, 420.0), 4);
        }
        "cuentagotas" => {
            purpose = Purpose::Color;
            pick.moved(px(815.0, 330.0), 4);
        }
        _ => return Ok(false),
    }
    let recent = [0xF25F5C, 0x5AA9E6, 0x90BE6D, 0x27486B, 0xF9C74F, 0xFFFFFF, 0x101010].map(|v: u32| Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)).to_vec();
    let look = Look { style: Style::of(theme), shot: &shot, purpose, zone: pick.zone(&shot), pick, format: ColorFormat::Hex, recent };
    gfx.render_to_png(w, h, scale, path, |c| veil::paint(c, &shot.parts[0], &look))?;
    Ok(true)
}

fn editor(gfx: &Gfx, name: &str, theme: Theme, scale: f32) -> Result<Option<Model>> {
    let base: Arc<Pixels> = Arc::new(gfx.render_to_pixels(600, 440, scale, |c| {
        c.fill_gradient(c.bounds(), 0.0, Color::hex(0x27486B), Color::hex(0xC98A6B), 60.0);
        page(c, Rect::new(40.0, 24.0, 520.0, 392.0));
    })?);
    let mut m = Model::new(Style::of(theme), base);
    (m.size, m.scale) = ((860.0, 600.0), scale);
    let q = |x: f32, y: f32| (x * scale, y * scale);
    let drawn = |m: &mut Model| -> Result<()> {
        let (red, w) = (paint::COLORS[0], 4.5 * scale);
        let patch = m.history.now.patch(gfx, &m.base, Zone::new(q(200.0, 0.0).0 as i32, q(0.0, 152.0).1 as i32, q(56.0, 0.0).0 as i32, q(0.0, 25.0).1 as i32))?;
        m.history.add(patch);
        m.history.add(Item::Stroke { points: vec![q(68.0, 106.0), q(395.0, 106.0)], width: 18.0 * scale, color: paint::COLORS[2], marker: true });
        m.history.add(Item::Arrow { a: q(470.0, 250.0), b: q(400.0, 205.0), width: w, color: red });
        m.history.add(Item::Box { rect: Rect::new(66.0 * scale, 177.0 * scale, 330.0 * scale, 26.0 * scale), width: w * 0.6, color: red });
        m.history.add(Item::Stroke { points: (0..40).map(|i| q(300.0 + i as f32 * 5.0, 330.0 + 18.0 * (i as f32 * 0.45).sin())).collect(), width: w, color: paint::COLORS[5], marker: false });
        Ok(())
    };
    match name {
        "editor" => {
            drawn(&mut m)?;
            (m.tool, m.hover) = (Tool::Arrow, Some(Btn::Tool(Tool::Mosaic)));
        }
        "editor-escribir" => {
            drawn(&mut m)?;
            (m.tool, m.width) = (Tool::Text, 1);
            m.typing = Some(Typing { at: q(420.0, 256.0), text: "¿Seis o\nocho?".into(), caret: "¿Seis o\nocho".len() });
        }
        "editor-recortar" => {
            m.tool = Tool::Crop;
            m.draft = Some(Draft::Drag(q(56.0, 90.0), q(440.0, 240.0)));
        }
        "editor-texto" => {
            let mut lines = Vec::new();
            for (i, l) in LINES.iter().enumerate() {
                let mut x = 68.0;
                lines.push(l.split(' ').map(|w| {
                    let len = w.chars().count() as f32 * 7.3;
                    let r = Rect::new(x * scale, (99.0 + i as f32 * 28.0) * scale, len * scale, 15.0 * scale);
                    x += len + 4.0;
                    Word { text: w.into(), rect: r }
                }).collect());
            }
            m.panel = Panel::Text { text: OcrText { lines }, picked: Some((11, 22)), language: Some("español (México)".into()) };
            m.hover = Some(Btn::CopyPart);
        }
        "editor-codigo" => m.panel = Panel::Codes(vec![Code { kind: CodeKind::Qr, text: "https://ejemplo.mx/huerto/registro?mesa=4".into() }]),
        "editor-aviso" => {
            drawn(&mut m)?;
            m.pinned = true;
            m.notice = Some("Guardada en Imágenes\\Islet".into());
        }
        "editor-angosto" => (m.size, m.tool) = (paint::MIN_SIZE, Tool::Eraser),
        "editor-vacio" => {}
        _ => return Ok(None),
    }
    Ok(Some(m))
}
