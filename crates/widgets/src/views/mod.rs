//! Dibujo de cada tipo de widget, con distribución propia por tamaño.
mod info;
mod media;
mod sky;
mod time;
mod tools;
mod write;

use crate::{model::Kind, ui::{Cx, PAD, RADIUS}};
use islet_core::Pixels;
use islet_gfx::{Canvas, Color, Rect};
use std::sync::Arc;

pub use media::PHOTO_FADE;
pub use tools::RHYTHMS;

/// Tarjeta completa: fondo de vidrio, contenido y borde.
pub fn card(c: &Canvas, x: &mut Cx, kind: Kind, r: Rect, glass: Option<&Arc<Pixels>>) {
    match glass {
        Some(g) => c.image(g, r, RADIUS),
        None => c.fill_round(r, RADIUS, x.p.bg),
    }
    // Un brillo leve arriba separa la tarjeta de un fondo parecido.
    c.fill_gradient(r, RADIUS, Color::WHITE.alpha(if x.p.dark { 0.055 } else { 0.30 }), Color::WHITE.alpha(0.0), 90.0);
    draw(c, x, kind, r);
    c.stroke_round(r, RADIUS, c.hairline(), x.p.edge);
}
fn draw(c: &Canvas, x: &mut Cx, kind: Kind, r: Rect) {
    let i = r.inset(PAD);
    match kind {
        Kind::Clock => time::clock(c, x, i),
        Kind::Countdown => time::countdown(c, x, i),
        Kind::Month => time::month(c, x, i),
        Kind::Moon => time::moon(c, x, i),
        Kind::Stopwatch => time::stopwatch(c, x, i),
        Kind::Weather => info::weather(c, x, i),
        Kind::System => info::system(c, x, r),
        Kind::Battery => info::battery(c, x, i),
        Kind::Music => media::music(c, x, r),
        Kind::Photos => media::photos(c, x, r),
        Kind::Mixer => media::mixer(c, x, i),
        Kind::Apps => media::apps(c, x, i),
        Kind::Note => write::note(c, x, i),
        Kind::Todo => write::todo(c, x, i),
        Kind::Calculator => tools::calculator(c, x, r),
        Kind::Water => tools::water(c, x, r),
        Kind::Breathe => tools::breathe(c, x, i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, model::{Data, Size}, store::{Opts, Water}, theme::Palette, ui::{Cmd, Hit}};
    use islet_core::Theme;
    use islet_gfx::Gfx;
    /// Dibuja todo, con y sin datos: nada falla, los clics caen dentro y ningún objetivo mide menos de 28.
    #[test]
    fn todos_los_tipos_y_tamanos() {
        let g = Gfx::new_warp().unwrap();
        let now = demo::now();
        let (full, none, water, p) = (demo::data(&now), Data::default(), Water::default(), Palette::of(Theme::Ink));
        for kind in Kind::ALL {
            for size in Size::ALL {
                for (d, o) in [(&full, demo::opts(now.local.date)), (&none, Opts::default())] {
                    let (w, h) = size.px();
                    let (mut live, mut hits, mut wake): (_, Vec<Hit>, _) = (demo::live(kind), Vec::new(), 0.0);
                    if d == &none {
                        live = Default::default();
                    }
                    g.render_to_pixels(w as u32, h as u32, 1.0, |c| {
                        let mut x = Cx { p: &p, d, o: &o, size, water: &water, now: &now, live: &mut live, hits: &mut hits, mouse: Some((w / 2.0, h / 2.0)), down: None, still: false, wake: f64::MAX };
                        card(c, &mut x, kind, c.bounds(), None);
                        wake = x.wake;
                    }).unwrap();
                    assert!(wake > 0.0, "{kind:?} {size:?}: en reposo no se anima");
                    for t in &hits {
                        assert!(t.rect.w >= 28.0 && t.rect.h >= 28.0, "{kind:?} {size:?}: {t:?}");
                        assert!(t.rect.x >= -1.0 && t.rect.y >= -1.0 && t.rect.right() <= w + 1.0 && t.rect.bottom() <= h + 1.0, "{kind:?} {size:?}: {t:?}");
                    }
                    if kind == Kind::Calculator {
                        assert!("0123456789,+-*/=".chars().all(|k| hits.iter().any(|t| t.cmd == Cmd::Calc(k))));
                    }
                }
            }
        }
    }
}
