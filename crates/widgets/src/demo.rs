//! Datos inventados: las muestras de la paleta, las hojas de revisión y las pruebas. Nada de aquí lee la PC.
use crate::{model::*, picture::Dice, spectrum::BANDS, store::Opts, time::{Date, Local, Now}, ui::Live};
use islet_core::{Battery, MediaState, Pixels, SystemStats};
use std::{sync::Arc, time::Duration};

type Rgb = [f32; 3];
fn paint(n: u32, f: impl Fn(f32, f32) -> Rgb) -> Arc<Pixels> {
    let at = |i: u32| (i as f32 + 0.5) / n as f32;
    let data = (0..n * n).flat_map(|i| { let c = f(at(i % n), at(i / n)); [c[2], c[1], c[0], 1.0].map(|k| (k.clamp(0.0, 1.0) * 255.0) as u8) }).collect();
    Arc::new(Pixels { width: n, height: n, data })
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}
/// Sol bajo sobre bandas de mar.
fn cover() -> Arc<Pixels> {
    let (top, low, sun) = ([0.16, 0.13, 0.36], [0.93, 0.42, 0.36], [1.0, 0.86, 0.62]);
    paint(256, |u, v| {
        let d = ((u - 0.5).powi(2) + (v - 0.44).powi(2)).sqrt();
        let mut c = mix(top, low, v * 1.1);
        c = mix(c, sun, (1.0 - d * 1.7).max(0.0).powi(3) * 0.7);
        c = mix(c, sun, (0.2 - d) * 160.0);
        for (i, base) in [0.60f32, 0.71, 0.82].iter().enumerate() {
            let wave = base + 0.018 * (u * 9.0 + i as f32 * 2.1).sin();
            c = mix(c, mix(low, [0.02, 0.03, 0.07], 0.25 + 0.28 * i as f32), (v - wave) * 160.0);
        }
        c
    })
}
/// Sierras al amanecer, como foto y como fondo de escritorio.
pub fn hills(n: u32) -> Arc<Pixels> {
    paint(n, |u, v| {
        let mut c = mix([0.36, 0.52, 0.78], [0.99, 0.80, 0.62], v * 1.7);
        let d = ((u - 0.68).powi(2) + (v - 0.36).powi(2)).sqrt();
        c = mix(c, [1.0, 0.95, 0.82], (1.0 - d * 2.2).max(0.0).powi(3));
        for i in 0..4 {
            let k = i as f32;
            let ridge = 0.46 + k * 0.12 + 0.07 * (u * (4.0 + k * 1.7) + k * 2.3).sin() + 0.022 * (u * (17.0 + 5.0 * k) + k).sin();
            c = mix(c, mix([0.52, 0.56, 0.72], [0.07, 0.17, 0.22], k / 3.0), (v - ridge) * n as f32 * 0.6);
        }
        c
    })
}
fn app_icon(a: Rgb, b: Rgb, shape: u32) -> Arc<Pixels> {
    const N: u32 = 96;
    let base = paint(N, |u, v| {
        let (x, y) = (u - 0.5, v - 0.5);
        let on = match shape % 5 {
            0 => 0.24 - x.hypot(y),
            1 => 0.21 - x.abs().max(y.abs()),
            2 => 0.075 - (x.hypot(y) - 0.20).abs(),
            3 => (0.30 - x.abs() - y.abs()) * 0.7,
            _ => (0.075 - (y.abs() - 0.12).abs()).min(0.24 - x.abs()),
        };
        mix(mix(a, b, v), [1.0; 3], on * 70.0)
    });
    // Esquinas redondeadas.
    let mut p = (*base).clone();
    for (i, q) in p.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % N) as f32 + 0.5 - 48.0, (i as u32 / N) as f32 + 0.5 - 48.0);
        let d = (x.abs() - 24.0).max(0.0).hypot((y.abs() - 24.0).max(0.0));
        let k = (22.5 - d).clamp(0.0, 1.0);
        q.iter_mut().for_each(|v| *v = (*v as f32 * k) as u8);
    }
    Arc::new(p)
}
/// Martes 29 de diciembre de 2026, 14:32:08.
pub fn now() -> Now {
    let l = Local { date: Date { year: 2026, month: 12, day: 29 }, hour: 14, minute: 32, second: 8 };
    Now::at(crate::time::to_unix(&l).unwrap_or(1_798_576_328) as f64)
}
pub fn opts(today: Date) -> Opts {
    Opts { title: "Viaje a la costa".into(), date: Date::from_days(today.days() + 47).iso(), since: Date::from_days(today.days() - 60).iso(), ..Opts::default() }
}
pub fn live(kind: Kind) -> Live {
    let mut l = Live::default();
    match kind {
        Kind::Calculator => "1250*3,5".chars().for_each(|k| l.calc.press(k)),
        Kind::Photos => l.photo.now = Some(hills(480)),
        Kind::Music => {
            let mut d = Dice::new(77);
            for (i, b) in l.bands.0.iter_mut().enumerate() {
                let u = i as f32 / BANDS as f32;
                *b = ((0.95 - u * 0.45) * (0.42 + 0.58 * (i as f32 * 0.55).sin().abs()) * (0.72 + d.below(100) as f32 * 0.0028)).min(1.0);
            }
        }
        _ => {}
    }
    l
}
pub fn data(now: &Now) -> Data {
    let wave = |i: f32, a: f32, b: f32| (0.5 + 0.5 * (i * a + b).sin()) * (0.6 + 0.4 * (i * 0.71 + b).cos().abs());
    let stats = (0..60).map(|i| {
        let i = i as f32;
        SystemStats {
            cpu: 0.10 + 0.52 * wave(i, 0.23, 0.4).powi(2),
            gpu: Some(0.06 + 0.72 * wave(i, 0.12, 4.0).powi(3)),
            gpu_waits: false,
            memory: 0.55 + 0.05 * wave(i, 0.07, 1.0),
            memory_used_gb: 18.3,
            memory_total_gb: 31.8,
            net_down: 2_400_000.0 * (0.2 + 1.6 * wave(i, 0.31, 2.0).powi(3)) as f64,
            net_up: 310_000.0 * (0.3 + wave(i, 0.27, 0.7)) as f64,
        }
    }).collect();
    let hour = |hour, temp, sky, is_day| Hour { hour, temp, sky, is_day, rain: None };
    let day = |name: &str, low, high, sky, rain| Day { name: name.into(), high, low, sky, rain };
    let palette: [(Rgb, Rgb); 12] = [
        ([0.35, 0.56, 1.0], [0.18, 0.30, 0.85]), ([1.0, 0.62, 0.36], [0.90, 0.30, 0.30]), ([0.36, 0.82, 0.62], [0.08, 0.52, 0.45]), ([0.74, 0.52, 1.0], [0.43, 0.24, 0.82]),
        ([1.0, 0.80, 0.34], [0.93, 0.55, 0.12]), ([0.42, 0.80, 0.95], [0.12, 0.48, 0.72]), ([1.0, 0.52, 0.68], [0.82, 0.20, 0.45]), ([0.55, 0.60, 0.70], [0.25, 0.29, 0.38]),
        ([0.62, 0.84, 0.36], [0.28, 0.56, 0.16]), ([0.95, 0.45, 0.40], [0.62, 0.14, 0.24]), ([0.40, 0.44, 0.95], [0.20, 0.16, 0.55]), ([0.30, 0.74, 0.72], [0.10, 0.36, 0.44]),
    ];
    let icon = |i: usize| Some(app_icon(palette[i % 12].0, palette[i % 12].1, i as u32));
    let t = now.unix as u64;
    Data {
        h24: true,
        media: Some(MediaState {
            kind: Default::default(),
            title: "Marea baja".into(), artist: "Los Faros del Sur".into(), app: "Reproductor".into(), art: Some(cover()), accent: Some([1.0, 0.65, 0.52]), playing: true,
            position: Duration::from_secs(84), duration: Duration::from_secs(238), sampled_at: Some(now.inst), can_seek: true, can_next: true, can_previous: true,
        }),
        weather: Some(Weather {
            place: "Madrid".into(), temp: 14.2, feels: Some(12.6), sky: Sky::PartlyCloudy, is_day: true, text: "Parcialmente nublado".into(), high: Some(16.0), low: Some(6.0), humidity: Some(58), wind: Some(14.0),
            hours: vec![hour(15, 15.0, Sky::PartlyCloudy, true), hour(16, 16.0, Sky::MostlyClear, true), hour(17, 14.0, Sky::Clear, true), hour(18, 12.0, Sky::Clear, false), hour(19, 11.0, Sky::Cloudy, false), hour(20, 10.0, Sky::Drizzle, false), hour(21, 9.0, Sky::Rain, false)],
            days: vec![day("Mié", 5.0, 13.0, Sky::Rain, Some(80)), day("Jue", 3.0, 11.0, Sky::Cloudy, Some(20)), day("Vie", 1.0, 9.0, Sky::Snow, Some(60)), day("Sáb", 2.0, 12.0, Sky::Clear, None), day("Dom", 6.0, 17.0, Sky::MostlyClear, None)],
            stale: false,
        }),
        stats,
        battery: Some(Battery { percent: 78, charging: false, minutes_left: Some(245) }),
        devices: [("Audífonos", 64, false), ("Ratón", 18, false), ("Teclado", 91, true)].map(|(n, percent, charging)| Device { name: n.into(), percent, charging }).into(),
        notes: vec![
            Note { id: 1, text: "Para la cena del jueves:\npan de masa madre, aceitunas, dos limones y el queso que le gusta a Marta.\n\nPreguntar si alguien trae postre. Si no, tarta de manzana con canela.\n\nLlamar antes de las 6 para apartar la mesa grande de la terraza.".into() },
            Note { id: 2, text: "Medidas de la repisa: 84 x 22 cm".into() },
        ],
        todos: [("Mandar el presupuesto", false), ("Comprar café en grano", false), ("Reservar el tren del viernes", false), ("Regar las plantas", false), ("Respaldar las fotos", true), ("Renovar la biblioteca", true)].into_iter().enumerate().map(|(i, (s, done))| Todo { id: i as u64, text: s.into(), done }).collect(),
        events: vec![
            Event { title: "Revisión con diseño".into(), start: t + 5280, all_day: false },
            Event { title: "Dentista".into(), start: t + 86_400 - 9120, all_day: false },
            Event { title: "Cumpleaños de Iván".into(), start: t + 6 * 86_400, all_day: true },
        ],
        stopwatch: Stopwatch { since: Some(now.inst), elapsed: Duration::from_millis(154_370), laps: [41_230, 38_910, 44_050].map(Duration::from_millis).into() },
        channels: [("Navegador", 0.72, false), ("Reproductor", 0.45, false), ("Juego", 0.88, true), ("Llamada", 1.0, false)].into_iter().enumerate().map(|(i, (n, volume, muted))| Channel { id: i.to_string(), name: n.into(), icon: icon(i), volume, muted }).collect(),
        apps: ["Navegador", "Correo", "Editor", "Música", "Notas", "Mapas", "Fotos", "Terminal", "Juegos", "Dibujo", "Libros", "Chat"].iter().enumerate().map(|(i, n)| App { id: i.to_string(), name: n.to_string(), icon: icon(i) }).collect(),
        ..Data::default()
    }
}

/// Hojas de revisión: cada tipo en S, M y L sobre un fondo inventado.
pub mod sheet {
    use super::*;
    use crate::{glass::Shot, grid::Px, panel, store::{Water, Widget}, theme::Palette, ui::{Cx, Hit}, views};
    use islet_core::Theme;
    use islet_gfx::{Canvas, Color, Gfx, Rect};
    use std::path::Path;

    pub struct Look<'a> {
        pub theme: Palette,
        pub data: &'a Data,
        pub opts: Opts,
        pub glass: bool,
        pub mouse: Option<(f32, f32)>,
        pub editing: bool,
    }
    fn water(today: Date) -> Water {
        let mut w = Water::default();
        for (i, n) in [6, 8, 5, 9, 7, 8, 5].into_iter().enumerate() {
            w.add(Date::from_days(today.days() - 6 + i as i64), n);
        }
        w
    }
    /// Una fila por tipo con sus tres tamaños.
    pub fn kinds(g: &Gfx, kinds: &[Kind], l: &Look, scale: f32, path: &Path) -> windows::core::Result<()> {
        let now = now();
        let (w, h) = (20.0 + 156.0 + 20.0 + 324.0 + 20.0 + 324.0 + 20.0, 20.0 + kinds.len() as f32 * 344.0);
        let back = hills(700);
        let p = l.theme;
        let screen = Px::new(0, 0, w as i32, h as i32);
        let shot = Shot::of(screen, &back);
        let water = water(now.local.date);
        g.render_to_png(w as u32, h as u32, scale, path, |c| {
            c.image(&back, c.bounds(), 0.0);
            for (n, kind) in kinds.iter().enumerate() {
                let mut left = 20.0;
                for size in Size::ALL {
                    let (cw, ch) = size.px();
                    let r = Rect::new(left, 20.0 + n as f32 * 344.0, cw, ch);
                    left += cw + 20.0;
                    let glass = l.glass.then(|| Arc::new(shot.card(Px::new(r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32), &p)));
                    let mut live = live(*kind);
                    let mut hits: Vec<Hit> = Vec::new();
                    let mut x = Cx { p: &p, d: l.data, o: &l.opts, size, water: &water, now: &now, live: &mut live, hits: &mut hits, mouse: l.mouse.map(|m| (m.0 + r.x, m.1 + r.y)), down: None, still: true, wake: f64::MAX };
                    views::card(c, &mut x, *kind, r, glass.as_ref());
                    if l.editing {
                        panel::over(c, &mut x, r, size == Size::M);
                    }
                }
            }
        })
    }
    /// El panel de edición: la paleta o las opciones de `chosen`.
    pub fn panel(g: &Gfx, theme: Theme, chosen: Option<Kind>, path: &Path) -> windows::core::Result<()> {
        let (now, p) = (now(), Palette::of(theme));
        let (d, water) = (data(&now), water(now.local.date));
        let mut samples = panel::Samples::new(&now);
        let w = chosen.map(|kind| Widget { id: 1, kind, size: Size::M, home: Default::default(), opts: opts(now.local.date) });
        let (mut live, mut hits, o) = (Live::default(), Vec::new(), Opts::default());
        g.render_to_png(panel::WIDTH as u32, panel::height(chosen.is_some()) as u32, 1.5, path, |c: &Canvas| {
            c.fill_round(c.bounds(), 0.0, Color::hex(0x6B7C93));
            let mut x = Cx { p: &p, d: &d, o: &o, size: Size::S, water: &water, now: &now, live: &mut live, hits: &mut hits, mouse: Some((150.0, 120.0)), down: None, still: true, wake: f64::MAX };
            panel::draw(c, &mut x, c.bounds(), w.as_ref(), false, &Kind::ALL, &mut samples);
        })
    }
}
