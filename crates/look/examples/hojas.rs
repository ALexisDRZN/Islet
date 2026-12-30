//! Hojas para revisar a ojo. `hojas <carpeta>`
use islet_gfx::{Canvas, Color, Gfx, Icon, Island, Rect, Text, Weight};
use islet_look::*;
use std::path::Path;

const DARK: Color = Color::hex(0x0C0D0F);
const PAPER: Color = Color::hex(0xFAF8F4);

fn ready(kind: Kind, m: Mood, hour: f32) -> Buddy {
    let mut b = Buddy::new(kind);
    b.set_hour(hour);
    b.set_lively(true);
    b.set(m);
    for _ in 0..70 {
        b.step(1.0 / 60.0);
    }
    b
}
/// Contenido inventado, como el de una vista.
fn content(c: &Canvas, r: Rect, p: &Palette) {
    let t = |s: f32, col: Color| Text::new(s, col);
    let mut r = r.inset_xy(20.0, 18.0);
    let head = r.cut_top(30.0);
    c.text("Buenas tardes", head, &t(20.0, p.text).weight(Weight::Semibold));
    c.text("16:42", head, &t(20.0, p.text).weight(Weight::Semibold).tabular().end());
    c.text("Martes 29 de diciembre · 2 pendientes", r.cut_top(20.0), &t(12.5, p.text2));
    r.cut_top(12.0);
    for (i, s) in ["Llamar al taller a las seis", "Terminar el informe de la isla"].into_iter().enumerate() {
        let mut k = r.cut_top(44.0);
        c.fill_round(k, 14.0, p.fill);
        c.icon(Icon::Timer, k.cut_left(44.0).centered(18.0, 18.0), if i == 0 { p.accent } else { p.warn });
        let b = k.cut_right(92.0).centered(74.0, 28.0);
        c.fill_round(b, 14.0, if i == 0 { p.accent } else { p.fill2 });
        c.text("Abrir", b, &t(12.0, if i == 0 { p.on_accent } else { p.text }).weight(Weight::Semibold).center());
        let (a, z) = (k.cut_top(24.0), k);
        c.text(s, Rect { y: a.y + 3.0, ..a }, &t(13.0, p.text).weight(Weight::Medium));
        c.text("Texto terciario de once píxeles", Rect { y: z.y - 2.0, ..z }, &t(11.0, p.text3));
        r.cut_top(8.0);
    }
    let mut k = r.cut_top(20.0);
    for (s, col) in [("Listo", p.good), ("Atención", p.warn), ("Error", p.danger), ("Acento", p.accent)] {
        let w = c.measure(s, 200.0, &t(12.0, col)).0;
        c.text(s, k.cut_left(w), &t(12.0, col));
        k.cut_left(16.0);
    }
}

fn main() -> windows::core::Result<()> {
    let dir = std::env::args().nth(1).expect("falta la carpeta");
    let at = |n: &str| Path::new(&dir).join(n);
    let g = Gfx::new()?;
    // Cada ánimo a 72 px, sobre oscuro y claro.
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        g.render_to_png(600, 440, 2.0, &at(&format!("personaje-{}.png", n + 1)), |c| {
            c.fill_round(c.bounds(), 0.0, DARK);
            c.fill_round(Rect::new(0.0, 220.0, 600.0, 220.0), 0.0, PAPER);
            for (i, m) in Mood::ALL.into_iter().enumerate() {
                for row in 0..2 {
                    let q = Rect::new((i % 6) as f32 * 100.0, row as f32 * 220.0 + (i / 6) as f32 * 108.0, 100.0, 108.0);
                    ready(kind, m, 13.0).draw(c, Rect::new(q.x + 14.0, q.y + 10.0, 72.0, 72.0));
                    c.text(m.name(), Rect::new(q.x, q.y + 84.0, 100.0, 16.0), &Text::new(11.0, if row == 0 { Color::hex(0x9AA0A8) } else { Color::hex(0x625D56) }).center());
                }
            }
        })?;
    }
    // A 22 px, como en la isla compacta, a escala 1, 1.5 y 2; la imagen se amplía para verla.
    for (s, n) in [(1.0, "1"), (1.25, "125"), (2.0, "2")] {
        g.render_to_png(12 * 34, 3 * 34, s, &at(&format!("chico-{n}.png")), |c| {
            c.fill_round(c.bounds(), 0.0, DARK);
            for (y, kind) in Kind::ALL.into_iter().enumerate() {
                for (x, m) in Mood::ALL.into_iter().enumerate() {
                    ready(kind, m, 13.0).draw(c, Rect::new(x as f32 * 34.0 + 6.0, y as f32 * 34.0 + 6.0, 22.0, 22.0));
                }
            }
        })?;
    }
    g.render_to_png(700, 330, 2.0, &at("horas.png"), |c| {
        c.fill_round(c.bounds(), 0.0, DARK);
        for (y, kind) in Kind::ALL.into_iter().enumerate() {
            for (x, h) in [3.0, 7.0, 10.0, 13.0, 17.5, 19.0, 22.0].into_iter().enumerate() {
                let q = Rect::new(x as f32 * 100.0 + 5.0, y as f32 * 110.0 + 4.0, 90.0, 90.0);
                ready(kind, Mood::Calm, h).draw(c, q);
                c.text(&format!("{h} h"), Rect::new(q.x, q.bottom(), 90.0, 14.0), &Text::new(11.0, Color::hex(0x9AA0A8)).center());
            }
        }
    })?;
    // Una transición, cuadro a cuadro.
    g.render_to_png(1000, 200, 1.5, &at("transicion.png"), |c| {
        c.fill_round(c.bounds(), 0.0, DARK);
        for (row, (a, b)) in [(Mood::Calm, Mood::Surprised), (Mood::Sad, Mood::InLove)].into_iter().enumerate() {
            let mut k = ready(Kind::Dune, a, 13.0);
            k.set(b);
            for i in 0..10 {
                k.draw(c, Rect::new(i as f32 * 100.0 + 5.0, row as f32 * 100.0 + 5.0, 90.0, 90.0));
                (0..3).for_each(|_| k.step(1.0 / 60.0));
            }
        }
    })?;
    for dark in [true, false] {
        g.render_to_png(1200, 780, 1.5, &at(if dark { "escenas-oscuras.png" } else { "escenas-claras.png" }), |c| {
            c.fill_round(c.bounds(), 0.0, if dark { Color::hex(0x30343A) } else { Color::hex(0xB8BDC4) });
            for (i, s) in Scene::ALL.into_iter().enumerate() {
                let (bg, accent) = s.colors();
                let t = Theme { scene: Some(s), ..Theme::new(s.name(), if dark { bg } else { Rgb::hex(0xFAF6F0) }, accent) };
                let p = t.palette();
                let isle = Island::new(Rect::new(26.0 + (i % 2) as f32 * 590.0, 12.0 + (i / 2) as f32 * 256.0, 560.0, 240.0), 30.0, 30.0, 0.0);
                let mut stage = Stage::new(s);
                (0..9 * i + 5).for_each(|_| stage.step(0.2));
                stage.draw(c, &isle, &p);
                content(c, isle.rect, &p);
                c.island_stroke(&isle, c.hairline(), p.edge);
            }
        })?;
    }
    // Las escenas solas, sin texto.
    g.render_to_png(1200, 780, 1.5, &at("escenas-solas.png"), |c| {
        c.fill_round(c.bounds(), 0.0, Color::hex(0x30343A));
        for (i, t) in Theme::seasons().iter().enumerate() {
            let isle = Island::new(Rect::new(26.0 + (i % 2) as f32 * 590.0, 12.0 + (i / 2) as f32 * 256.0, 560.0, 240.0), 30.0, 30.0, 0.0);
            let mut s = Stage::new(Scene::ALL[i]);
            (0..60).for_each(|_| s.step(0.2));
            s.draw(c, &isle, &t.palette());
        }
    })?;
    // Temas a partir de dos colores, algunos a propósito difíciles.
    let list = [(0x0C0D0F, 0x74E4BC), (0x808080, 0x808080), (0x5B1A8C, 0x5B1A8C), (0xFFE14D, 0xFFE14D), (0x9B1C1C, 0x00FF00), (0xE8F0FF, 0xAFC8FF)];
    g.render_to_png(1200, 780, 1.5, &at("temas.png"), |c| {
        c.fill_round(c.bounds(), 0.0, Color::hex(0x6A7078));
        for (i, (bg, ac)) in list.into_iter().enumerate() {
            let p = Theme::new("x", Rgb::hex(bg), Rgb::hex(ac)).palette();
            let isle = Island::new(Rect::new(26.0 + (i % 2) as f32 * 590.0, 12.0 + (i / 2) as f32 * 256.0, 560.0, 240.0), 30.0, 30.0, 0.0);
            c.island_gradient(&isle, p.bg, p.bg2, 90.0);
            content(c, isle.rect, &p);
            c.island_stroke(&isle, c.hairline(), p.edge);
            for (k, col) in [bg, ac].into_iter().enumerate() {
                c.circle((isle.rect.right() - 28.0 - 20.0 * k as f32, isle.rect.bottom() - 22.0), 8.0, Color::WHITE);
                c.circle((isle.rect.right() - 28.0 - 20.0 * k as f32, isle.rect.bottom() - 22.0), 6.5, Color::hex(col));
            }
        }
    })?;
    g.render_to_png(300, 200, 2.0, &at("selector.png"), |c| {
        c.fill_round(c.bounds(), 0.0, DARK);
        Picker::new(Rgb::hex(0x3F8FD8)).draw(c, Rect::new(20.0, 16.0, 260.0, 130.0), Rect::new(20.0, 164.0, 260.0, 14.0));
    })
}
