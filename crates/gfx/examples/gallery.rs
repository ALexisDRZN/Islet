//! Láminas para revisar a ojo la capa de dibujo.
//! `cargo run -p islet-gfx --example gallery [-- carpeta [warp] [zoom]]` (por defecto `vistas/`).
use islet_core::Pixels;
use islet_gfx::*;
use std::{path::PathBuf, sync::Arc};

const FONDO: Color = Color::hex(0x23262E);
const TINTA: Color = Color::hex(0x0B0C0E);
const MENTA: Color = Color::hex(0x6FE3B8);
const NARANJA: Color = Color::hex(0xFF9A5A);
const SUAVE: Color = Color::hex(0x9AA3AF);

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("vistas"));
    std::fs::create_dir_all(&dir)?;
    let gfx = if args.iter().any(|a| a == "warp") { Gfx::new_warp()? } else { Gfx::new()? };
    println!("dibujo por {}", if gfx.is_software() { "procesador (WARP)" } else { "tarjeta de video" });
    let zoom = args.iter().any(|a| a == "zoom");
    let save = |name: &str, w: u32, h: u32, scale: f32, f: &dyn Fn(&Canvas)| -> windows::core::Result<()> {
        let p = gfx.render_to_pixels(w, h, scale, f)?;
        save_png(&p, &dir.join(format!("{name}.png")))?;
        // Ampliación sin suavizar, para contar píxeles.
        if zoom {
            save_png(&enlarge(&p, 5), &dir.join(format!("{name}-x5.png")))?;
        }
        println!("{name}.png  {}x{}", p.width, p.height);
        Ok(())
    };

    save("gfx-iconos", 880, 720, 2.0, &iconos)?;
    for s in [1.0f32, 1.25, 2.0] {
        save(&format!("gfx-iconos-chicos-{s}"), 420, 170, s, &iconos_chicos)?;
        save(&format!("gfx-texto-{s}"), 560, 420, s, &texto)?;
        save(&format!("gfx-isla-{s}"), 640, 560, s, &islas)?;
    }
    let foto = Arc::new(prueba(640, 360));
    save("gfx-formas", 720, 470, 2.0, &|c| formas(c, &foto))?;
    save("gfx-esquina", 420, 230, 3.0, &esquina)?;
    // Con transparencia: el fondo del PNG debe verse vacío.
    gfx.render_to_png(260, 100, 2.0, &dir.join("gfx-transparente.png"), |c| {
        let i = Island::new(Rect::new(35.0, 22.0, 190.0, 36.0), 18.0, 18.0, 0.0);
        c.island_shadow(&i, 24.0, 6.0, Color::BLACK.alpha(0.5));
        c.island_fill(&i, TINTA);
        c.text("Transparente", i.rect, &Text::new(13.0, Color::WHITE).weight(Weight::Semibold).center());
    })?;
    Ok(())
}

fn iconos(c: &Canvas) {
    c.fill_round(c.bounds(), 0.0, FONDO);
    for (i, icon) in Icon::ALL.iter().enumerate() {
        let cell = Rect::new((i % 10) as f32 * 88.0, (i / 10) as f32 * 118.0 + 8.0, 88.0, 112.0).inset(4.0);
        c.fill_round(cell, 10.0, TINTA);
        let mut r = cell;
        c.icon(*icon, r.cut_top(66.0).centered(44.0, 44.0), Color::WHITE);
        c.icon(*icon, r.cut_top(20.0).centered(18.0, 18.0), MENTA);
        c.text(icon.name(), r, &Text::new(10.0, SUAVE).center());
    }
}

fn iconos_chicos(c: &Canvas) {
    c.fill_round(c.bounds(), 0.0, TINTA);
    for (row, size) in [16.0, 18.0, 20.0].into_iter().enumerate() {
        for (i, icon) in Icon::ALL.iter().enumerate() {
            let (col, line) = (i % 30, i / 30);
            c.icon(*icon, Rect::new(col as f32 * 14.0 * 1.0, row as f32 * 54.0 + line as f32 * 26.0, 14.0, 26.0).centered(size, size).offset(0.0, 2.0), if (col + line) % 2 == 0 { Color::WHITE } else { Color::CLEAR });
        }
    }
}

fn texto(c: &Canvas) {
    c.fill_round(c.bounds(), 0.0, TINTA);
    let mut r = c.bounds().inset(16.0);
    for size in [11.0, 12.0, 13.0, 14.0, 16.0, 20.0, 28.0] {
        c.text(&format!("{size} · ¿Qué canción es ésta? Ñandú, pingüino, áéíóú ÁÉÍÓÚ"), r.cut_top(size * 1.5), &Text::new(size, Color::WHITE));
    }
    r.cut_top(8.0);
    let mut fila = r.cut_top(24.0);
    for w in [Weight::Regular, Weight::Medium, Weight::Semibold, Weight::Bold] {
        c.text(&format!("{w:?} áñ 0123"), fila.cut_left(130.0), &Text::new(14.0, MENTA).weight(w));
    }
    r.cut_top(8.0);
    // Icono y texto deben compartir eje.
    let mut boton = r.cut_top(32.0).cut_left(150.0);
    c.fill_round(boton, 10.0, Color::hex(0x1C1F24));
    boton.cut_left(8.0);
    c.icon(Icon::Timer, boton.cut_left(20.0), NARANJA);
    boton.cut_left(6.0);
    c.text("25:00 HECHO", boton, &Text::new(13.0, Color::WHITE).weight(Weight::Semibold).tabular());
    r.cut_top(8.0);
    let reloj = Text::new(44.0, Color::WHITE).weight(Weight::Semibold).tabular();
    let mut fila = r.cut_top(100.0);
    let mut horas = fila.cut_left(150.0);
    c.text("11:11", horas.cut_top(50.0), &reloj);
    c.text("08:48", horas, &reloj);
    let mut parrafo = fila.cut_left(180.0);
    c.fill_round(parrafo, 6.0, Color::hex(0x1C1F24));
    parrafo = parrafo.inset(6.0);
    c.text("Tres renglones como máximo: la descripción sigue y sigue hasta que ya no cabe en su sitio.\nY hay más", parrafo, &Text::new(13.0, Color::WHITE).lines(3).top());
    fila.cut_left(12.0);
    for (k, t) in [("Un título larguísimo que no cabe", Text::new(13.0, Color::WHITE)), ("Centrado", Text::new(13.0, Color::WHITE).center()), ("A la derecha", Text::new(13.0, Color::WHITE).end()), ("Emoji 🎧 y 日本語", Text::new(13.0, Color::WHITE))] {
        let f = fila.cut_top(24.0);
        c.stroke_round(f, 4.0, c.hairline(), Color::WHITE.alpha(0.2));
        c.text(k, f, &t);
    }
}

fn formas(c: &Canvas, foto: &Arc<Pixels>) {
    c.fill_round(c.bounds(), 0.0, FONDO);
    let mut filas = c.bounds().inset(16.0).rows(3, 14.0);
    let card = |r: Rect| {
        c.shadow(r.offset(0.0, 4.0), 16.0, 18.0, Color::BLACK.alpha(0.45));
        c.fill_round(r, 16.0, TINTA);
        c.stroke_round(r, 16.0, 1.0, Color::WHITE.alpha(0.1));
        r.inset(14.0)
    };
    let f1: Vec<Rect> = filas.next().unwrap_or_default().columns(4, 14.0).map(card).collect();
    let (x, y) = f1[0].center();
    c.arc((x, y), 40.0, 0.0, 360.0, 6.0, Color::WHITE.alpha(0.1));
    c.arc((x, y), 40.0, -90.0, 250.0, 6.0, NARANJA);
    c.text("17:20", f1[0], &Text::new(20.0, Color::WHITE).weight(Weight::Semibold).tabular().center());
    let pts: Vec<(f32, f32)> = (0..40).map(|i| (f1[1].x + i as f32 * f1[1].w / 39.0, f1[1].center().1 + (i as f32 * 0.5).sin() * 18.0 - (i as f32 * 0.17).cos() * 16.0)).collect();
    c.area(&pts, f1[1].bottom(), MENTA.alpha(0.4), MENTA.alpha(0.0));
    c.polyline(&pts, 2.0, MENTA);
    c.fill_gradient(f1[2], 10.0, Color::hex(0x243B6B), Color::hex(0x7A4FBF), 45.0);
    c.clip_round(f1[3], 12.0, |c| {
        c.fill_round(f1[3], 0.0, Color::hex(0x101830));
        c.glow((f1[3].x + 20.0, f1[3].y + 10.0), 90.0, MENTA.alpha(0.8));
        c.glow((f1[3].right(), f1[3].bottom()), 80.0, NARANJA.alpha(0.6));
    });

    let f2: Vec<Rect> = filas.next().unwrap_or_default().columns(4, 14.0).map(card).collect();
    c.image(foto, f2[0].centered(96.0, 96.0), 14.0);
    let (iw, ih) = (foto.width as f32, foto.height as f32);
    c.image(foto, f2[1].contain(iw, ih), 6.0);
    c.image(foto, f2[2].centered(24.0, 24.0), 5.0);
    c.image(foto, f2[2].centered(24.0, 24.0).offset(40.0, 0.0), 12.0);
    let dos = |c: &Canvas| {
        c.circle((f2[3].center().0 - 18.0, f2[3].center().1), 30.0, NARANJA);
        c.circle((f2[3].center().0 + 18.0, f2[3].center().1), 30.0, MENTA);
    };
    c.layer(0.5, dos);

    let f3: Vec<Rect> = filas.next().unwrap_or_default().columns(4, 14.0).map(card).collect();
    let t = Text::new(16.0, Color::WHITE).center();
    c.blur(6.0, |c| c.text("Desenfocado", f3[0], &t));
    c.transform(0.8, f3[1].center(), 0.0, 6.0, |c| {
        c.stroke_round(f3[1], 10.0, 2.0, SUAVE);
        c.transform(0.5, f3[1].center(), 0.0, 0.0, |c| c.stroke_round(f3[1], 10.0, 2.0, MENTA));
        c.text("0.8", f3[1], &t);
    });
    for (i, a) in [0.0f32, 30.0, 60.0, 90.0].into_iter().enumerate() {
        let y = f3[2].y + 12.0 + i as f32 * 22.0;
        c.line((f3[2].x + 6.0, y), (f3[2].right() - a, y), 1.0 + i as f32 * 2.0, SUAVE);
    }
    // `clip_round` anidado con texto y sombra adentro.
    c.clip_round(f3[3], 30.0, |c| {
        c.fill_gradient(f3[3], 0.0, Color::hex(0x2B1810), NARANJA, 90.0);
        c.shadow(f3[3].centered(60.0, 30.0), 8.0, 12.0, Color::BLACK.alpha(0.6));
        c.fill_round(f3[3].centered(60.0, 30.0), 8.0, Color::WHITE);
        c.text("hola", f3[3].centered(60.0, 30.0), &t.color(TINTA));
    });
}

fn islas(c: &Canvas) {
    c.fill_gradient(c.bounds(), 0.0, Color::hex(0x8FA6C8), Color::hex(0xD9C7B8), 60.0);
    let pinta = |i: Island, titulo: &str| {
        c.island_shadow(&i, 28.0, 8.0, Color::BLACK.alpha(0.4));
        c.island_fill(&i, TINTA);
        c.island_stroke(&i, 1.0, Color::WHITE.alpha(0.12));
        let mut r = i.rect.inset_xy(10.0, 0.0);
        if i.rect.h < 60.0 {
            c.icon(Icon::Music, r.cut_left(18.0).centered(18.0, 18.0), MENTA);
            r.cut_left(8.0);
        }
        c.text(titulo, r, &Text::new(13.0, Color::WHITE).weight(Weight::Medium));
    };
    pinta(Island::new(Rect::new(225.0, 8.0, 190.0, 36.0), 18.0, 18.0, 0.0), "Compacta 190 × 36");
    pinta(Island::new(Rect::new(423.0, 8.0, 36.0, 36.0), 18.0, 18.0, 0.0), "");
    pinta(Island::new(Rect::new(15.0, 0.0, 190.0, 36.0), 0.0, 16.0, 10.0), "Pegada, orejas 10");
    pinta(Island::new(Rect::new(500.0, 0.0, 110.0, 32.0), 0.0, 14.0, 14.0), "Orejas 14");
    pinta(Island::new(Rect::new(130.0, 64.0, 380.0, 110.0), 30.0, 30.0, 0.0), "A medio abrir 380 × 110, radio 30");
    pinta(Island::new(Rect::new(40.0, 200.0, 560.0, 200.0), 34.0, 34.0, 0.0), "Abierta 560 × 200, radio 34");
    pinta(Island::new(Rect::new(40.0, 430.0, 160.0, 90.0), 12.0, 40.0, 0.0), "Radios distintos");
    pinta(Island::new(Rect::new(230.0, 430.0, 100.0, 100.0), 50.0, 50.0, 0.0), "Círculo");
    let a = Island::new(Rect::new(360.0, 430.0, 240.0, 90.0), 28.0, 28.0, 0.0);
    c.island_gradient(&a, Color::hex(0x16224A), Color::hex(0x2F6B6B), 20.0);
    c.clip_island(&a, |c| c.glow((420.0, 430.0), 80.0, MENTA.alpha(0.5)));
}

/// Esquina continua (menta) contra arco simple (naranja) y la oreja, de cerca.
fn esquina(c: &Canvas) {
    c.fill_round(c.bounds(), 0.0, FONDO);
    let r = Rect::new(20.0, 20.0, 260.0, 190.0);
    c.fill_round(r, 70.0, NARANJA);
    c.island(r, 70.0, 70.0, 0.0, MENTA.alpha(0.85));
    let o = Island::new(Rect::new(340.0, 0.0, 50.0, 120.0), 0.0, 24.0, 28.0);
    c.island_fill(&o, TINTA);
    c.island_stroke(&o, 1.0, Color::WHITE.alpha(0.5));
}

/// Degradado con rejilla: delata deformaciones y mal remuestreo.
fn prueba(w: u32, h: u32) -> Pixels {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let g = if (x / 20 + y / 20) % 2 == 0 { 255 } else { 90 };
            data.extend_from_slice(&[(x * 255 / w) as u8, g, (y * 255 / h) as u8, 255]);
        }
    }
    Pixels { width: w, height: h, data }
}

fn enlarge(p: &Pixels, n: u32) -> Pixels {
    let data = (0..p.height * n).flat_map(|y| (0..p.width * n).flat_map(move |x| { let i = ((y / n * p.width + x / n) * 4) as usize; [i, i + 1, i + 2, i + 3] })).map(|i| p.data[i]).collect();
    Pixels { width: p.width * n, height: p.height * n, data }
}
