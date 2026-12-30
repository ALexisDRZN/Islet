//! El cielo, con los mismos dibujos que la isla.
use crate::{model::Sky, theme::Palette};
use islet_gfx::{Canvas, Color, Icon, Rect};

pub fn sky(c: &Canvas, p: &Palette, what: Sky, day: bool, r: Rect) {
    use Sky::*;
    let side = r.w.min(r.h);
    let r = r.centered(side, side);
    let at = |x: f32, y: f32, k: f32| Rect::new(r.x + side * x, r.y + side * y, side * k, side * k);
    let cloud = if p.dark { p.text.mix(p.bg, 0.10) } else { Color::hex(0x8C99A6) };
    let back = cloud.mix(p.bg, if p.dark { 0.48 } else { 0.0 }).mix(Color::WHITE, if p.dark { 0.0 } else { 0.35 });
    let star = |b: Rect| if day { c.icon(Icon::SunFull, b, p.gold) } else { c.icon(Icon::MoonFull, b.inset(b.w * 0.06), Color::hex(if p.dark { 0xC9D3F2 } else { 0x5A6B96 })) };
    match what {
        Unknown => c.icon(Icon::Cloud, r, p.text3),
        Clear => star(r),
        MostlyClear => {
            star(at(0.0, -0.02, 0.96));
            c.icon(Icon::CloudFull, at(0.42, 0.44, 0.56), cloud);
        }
        PartlyCloudy => {
            star(at(0.28, -0.04, 0.74));
            c.icon(Icon::CloudFull, at(-0.03, 0.16, 0.84), cloud);
        }
        Cloudy => {
            c.icon(Icon::CloudFull, at(0.32, 0.0, 0.68), back);
            c.icon(Icon::CloudFull, at(-0.03, 0.13, 0.86), cloud);
        }
        Fog | Drizzle | Rain | HeavyRain | Snow | Storm => {
            c.icon(Icon::CloudFull, at(0.05, -0.12, 0.90), cloud);
            let w = (side * 0.075).max(1.3);
            let drop = |x: f32, long: f32| c.line((r.x + side * x, r.y + side * 0.70), (r.x + side * (x - long * 0.3), r.y + side * (0.70 + long)), w, p.rain);
            match what {
                Drizzle => [0.38, 0.66].into_iter().for_each(|x| drop(x, 0.14)),
                Rain => [0.32, 0.54, 0.76].into_iter().for_each(|x| drop(x, 0.20)),
                HeavyRain => [0.24, 0.42, 0.60, 0.78].into_iter().for_each(|x| drop(x, 0.26)),
                Snow => [(0.28, 0.76), (0.50, 0.90), (0.72, 0.76)].into_iter().for_each(|(x, y)| c.circle((r.x + side * x, r.y + side * y), side * 0.055, p.rain)),
                Storm => {
                    let q = [(0.56, 0.58), (0.40, 0.80), (0.53, 0.80), (0.45, 0.99)].map(|(x, y)| (r.x + side * x, r.y + side * y));
                    c.polyline(&q, w * 1.25, p.gold);
                    drop(0.28, 0.16);
                    drop(0.78, 0.16);
                }
                _ => {
                    for (y, a, b) in [(0.76, 0.16, 0.78), (0.92, 0.30, 0.90)] {
                        c.line((r.x + side * a, r.y + side * y), (r.x + side * b, r.y + side * y), w, back);
                    }
                }
            }
        }
    }
}
