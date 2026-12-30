//! Modo edición: lo que se dibuja encima de cada widget, la paleta para agregar y las opciones del elegido.
use crate::{demo, model::{Action, Data, Kind, Size}, store::{Metric, Opts, Widget}, theme::Palette, time::{Date, Now}, ui::{Cmd, Cx, Field, Hit, Live, Opt, PAD, RADIUS}, views::{card, RHYTHMS}};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};

pub const WIDTH: f32 = 412.0;
const HEIGHT: f32 = 648.0;
/// Las opciones ocupan menos que la paleta.
pub fn height(options: bool) -> f32 {
    if options { 432.0 } else { HEIGHT }
}
const HEAD: f32 = 56.0;
const COLS: usize = 4;
const TILE: (f32, f32) = (86.0, 112.0);

/// Muestras de la paleta: con datos inventados, para que se vea cómo queda cada uno.
pub struct Samples {
    data: Data,
    opts: Opts,
    lives: Vec<Live>,
}
impl Samples {
    pub fn new(now: &Now) -> Self {
        Self { data: demo::data(now), opts: demo::opts(now.local.date), lives: Kind::ALL.iter().map(|k| demo::live(*k)).collect() }
    }
}

/// Encima de un widget mientras se edita.
pub fn over(c: &Canvas, x: &mut Cx, r: Rect, chosen: bool) {
    // Lo de abajo no responde: aquí solo se mueve, se cambia de tamaño o se quita.
    x.hits.clear();
    let bg = x.p.bg;
    if chosen || x.hot(r) {
        c.fill_round(r, RADIUS, bg.alpha(0.45));
        let b = Rect::centered_at(r.center().0, r.bottom() - 26.0, 114.0, 30.0);
        c.fill_round(b, 15.0, bg);
        let size = x.size;
        x.segments(c, b, &[Size::S, Size::M, Size::L].map(|s| (["S", "M", "L"][s as usize], Cmd::Resize(s), s == size)));
    }
    c.stroke_round(r, RADIUS, if chosen { 2.5 } else { 1.5 }, if chosen { x.p.accent } else { x.p.text3.alpha(0.7) });
    x.button(c, (r.x + 21.0, r.y + 21.0), 26.0, Icon::Close, Cmd::Remove, Some(x.p.danger));
}
/// Dónde va a quedar lo que se arrastra.
pub fn ghost(c: &Canvas, p: &Palette, r: Rect) {
    c.fill_round(r, RADIUS, p.accent.alpha(0.20));
    c.stroke_round(r.inset(1.0), RADIUS - 1.0, 2.0, p.accent.alpha(0.9));
}

pub fn draw(c: &Canvas, x: &mut Cx, r: Rect, chosen: Option<&Widget>, full: bool, offered: &[Kind], samples: &mut Samples) {
    c.fill_round(r, RADIUS, x.p.bg);
    c.fill_gradient(r, RADIUS, Color::WHITE.alpha(if x.p.dark { 0.05 } else { 0.4 }), Color::WHITE.alpha(0.0), 90.0);
    x.hit(Rect::new(r.x, r.y, r.w, HEAD), Cmd::Grab);
    let i = r.inset(PAD + 4.0);
    let title = |c: &Canvas, at: f32, text: &str, note: &str| {
        c.text(text, Rect::new(i.x + at, r.y + 12.0, 230.0, 22.0), &Text::new(16.0, x.p.text).weight(Weight::Semibold));
        c.text(note, Rect::new(i.x + at, r.y + 33.0, 250.0, 16.0), &Text::new(12.0, x.p.text2));
    };
    match chosen {
        None => title(c, 0.0, "Widgets", if full { "No queda sitio: quita o achica alguno" } else { "Elige uno para ponerlo en el escritorio" }),
        Some(w) => {
            title(c, 40.0, w.kind.name(), "Arrástralo para moverlo");
            x.button(c, (i.x + 14.0, r.y + 30.0), 30.0, Icon::Left, Cmd::Palette, None);
        }
    }
    x.pill(c, Rect::new(i.right() - 72.0, r.y + 15.0, 72.0, 30.0), "Listo", Cmd::Done, true);
    let body = Rect::new(i.x, r.y + HEAD + 8.0, i.w, r.bottom() - r.y - HEAD - 16.0);
    match chosen {
        None => palette(c, x, body, offered, samples),
        Some(w) => options(c, x, body, w),
    }
    c.stroke_round(r, RADIUS, c.hairline(), x.p.edge);
}

fn palette(c: &Canvas, x: &mut Cx, r: Rect, offered: &[Kind], samples: &mut Samples) {
    let gap = (r.w - COLS as f32 * TILE.0) / (COLS - 1) as f32;
    let rows = offered.len().div_ceil(COLS) as f32;
    x.live.scroll_max = (rows * TILE.1 - r.h).max(0.0);
    x.live.scroll = x.live.scroll.clamp(0.0, x.live.scroll_max);
    let (scroll, max) = (x.live.scroll, x.live.scroll_max);
    let fade = |on: bool| f32::from(u8::from(on));
    c.clip_fade(r, 16.0, fade(scroll > 1.0), fade(scroll < max - 1.0), |c| {
        for (n, (kind, live)) in Kind::ALL.into_iter().zip(&mut samples.lives).filter(|k| offered.contains(&k.0)).enumerate() {
            let b = Rect::new(r.x + (n % COLS) as f32 * (TILE.0 + gap), r.y - scroll + (n / COLS) as f32 * TILE.1, TILE.0, TILE.1 - 8.0);
            let seen = Rect::new(b.x, b.y.max(r.y), b.w, b.bottom().min(r.bottom()) - b.y.max(r.y));
            if seen.h <= 0.0 {
                continue;
            }
            let cmd = Cmd::Add(kind);
            let hot = x.hot(seen);
            if hot {
                c.fill_round(b, 14.0, x.p.fill2);
            }
            let k = 74.0 / 156.0;
            let at = Rect::new(b.x + 6.0, b.y + 6.0, 156.0, 156.0);
            let glass = Rect::new(at.x, at.y, 74.0, 74.0);
            c.fill_round(glass, RADIUS * k, x.p.bg.mix(x.p.text, if x.p.dark { 0.07 } else { 0.03 }));
            let mut none: Vec<Hit> = Vec::new();
            let mut y = Cx { p: x.p, d: &samples.data, o: &samples.opts, size: Size::S, water: x.water, now: x.now, live, hits: &mut none, mouse: None, down: None, still: true, wake: f64::MAX };
            c.transform(k, (at.x, at.y), 0.0, 0.0, |c| card(c, &mut y, kind, at, None));
            c.text(kind.name(), Rect::new(b.x - 2.0, b.bottom() - 21.0, b.w + 4.0, 16.0), &Text::new(11.0, if hot { x.p.text } else { x.p.text2 }).weight(Weight::Medium).center());
            x.hit(seen, cmd);
        }
    });
}

fn options(c: &Canvas, x: &mut Cx, r: Rect, w: &Widget) {
    let o = &w.opts;
    let mut y = r.y + 4.0;
    let mut row = |h: f32, gap: f32| {
        let b = Rect::new(r.x, y, r.w, h);
        y += h + gap;
        b
    };
    let label = |c: &Canvas, x: &Cx, b: Rect, s: &str| c.text(s, b, &x.label());
    let set = |v: Opt| Cmd::Set(v);
    label(c, x, row(16.0, 6.0), "Tamaño");
    x.segments(c, row(32.0, 18.0), &[("Chico", Cmd::Resize(Size::S), w.size == Size::S), ("Mediano", Cmd::Resize(Size::M), w.size == Size::M), ("Grande", Cmd::Resize(Size::L), w.size == Size::L)]);
    let hint = |c: &Canvas, x: &Cx, b: Rect, s: &str| c.text(s, b, &Text::new(12.0, x.p.text2).lines(3).top());
    match w.kind {
        Kind::Clock => {
            label(c, x, row(16.0, 6.0), "Estilo");
            x.segments(c, row(32.0, 14.0), &[("Agujas", set(Opt::Digital(false)), !o.digital), ("Números", set(Opt::Digital(true)), o.digital)]);
            x.toggle(c, row(32.0, 8.0), "Segundos", o.seconds, set(Opt::Seconds(!o.seconds)));
        }
        Kind::Weather => {
            hint(c, x, row(34.0, 8.0), "La ciudad y las unidades se eligen en Clima, dentro de la isla.");
            x.pill(c, Rect { w: 120.0, ..row(32.0, 8.0) }, "Abrir Clima", Cmd::Act(Action::Open(Kind::Weather)), false);
        }
        Kind::Music => {
            x.toggle(c, row(32.0, 4.0), "Visualizador", o.visualizer, set(Opt::Visualizer(!o.visualizer)));
            hint(c, x, row(34.0, 8.0), "Se mueve con lo que suena en los altavoces, en tamaño mediano y grande. No graba nada.");
        }
        Kind::System => {
            label(c, x, row(16.0, 6.0), "En tamaño chico");
            let m = |name, m| (name, set(Opt::Metric(m)), o.metric == m);
            x.segments(c, row(32.0, 14.0), &[m("CPU", Metric::Cpu), m("GPU", Metric::Gpu), m("Memoria", Metric::Memory), m("Red", Metric::Net)]);
        }
        Kind::Countdown => {
            for (name, field, value, ph) in [("Qué esperas", Field::Title, &o.title, "Viaje, cumpleaños, entrega…"), ("Cuándo", Field::Date, &o.date, "15 de agosto, 25/12, 2027-08-15…")] {
                label(c, x, row(16.0, 6.0), name);
                let b = row(36.0, 14.0);
                c.fill_round(b, 10.0, x.p.fill);
                let on = x.live.edit.as_ref().is_some_and(|e| e.field == field);
                let typed = x.live.edit.as_ref().filter(|_| on).map(|e| e.ed.text());
                let shown = match (field, o.target()) {
                    (Field::Date, Some(d)) => d.short(),
                    _ => value.clone(),
                };
                if on {
                    let bad = field == Field::Date && typed.is_some_and(|t| !t.trim().is_empty() && crate::time::parse_date(&t, x.now.local.date).is_none());
                    c.stroke_round(b, 10.0, 1.5, if bad { x.p.danger } else { x.p.accent });
                }
                x.field(c, b.inset_xy(12.0, 0.0), field, &shown, ph, &Text::new(13.0, x.p.text));
            }
        }
        Kind::Moon => x.toggle(c, row(32.0, 8.0), "Como se ve en el hemisferio sur", o.south, set(Opt::South(!o.south))),
        Kind::Photos => {
            let b = row(32.0, 6.0);
            x.pill(c, Rect::new(b.x, b.y, 126.0, b.h), "Elegir foto", Cmd::PickPhoto, false);
            x.pill(c, Rect::new(b.x + 134.0, b.y, 140.0, b.h), "Elegir carpeta", Cmd::PickFolder, false);
            let name = o.path.as_ref().and_then(|p| p.file_name()).map_or("Nada elegido todavía".into(), |n| n.to_string_lossy());
            c.text(&name, row(18.0, 12.0), &Text::new(12.0, x.p.text2));
            label(c, x, row(16.0, 6.0), "Cambiar cada");
            let e = |name, s| (name, set(Opt::Every(s)), o.every == s);
            x.segments(c, row(32.0, 14.0), &[e("15 s", 15), e("1 min", 60), e("10 min", 600), e("1 h", 3600)]);
            x.toggle(c, row(32.0, 8.0), "Orden al azar", o.shuffle, set(Opt::Shuffle(!o.shuffle)));
        }
        Kind::Water => {
            let b = row(32.0, 8.0);
            c.text("Vasos al día", b, &Text::new(13.0, x.p.text));
            let m = b.center().1;
            x.button(c, (b.right() - 84.0, m), 30.0, Icon::Minus, Cmd::Goal(-1), None);
            c.text(&x.water.goal.to_string(), Rect::centered_at(b.right() - 50.0, m, 34.0, 22.0), &Text::new(14.0, x.p.text).weight(Weight::Semibold).center().tabular());
            x.button(c, (b.right() - 16.0, m), 30.0, Icon::Plus, Cmd::Goal(1), None);
        }
        Kind::Breathe => {
            label(c, x, row(16.0, 6.0), "Ritmo");
            x.segments(c, row(32.0, 14.0), &[0, 1, 2].map(|i| (RHYTHMS[i].name, set(Opt::Rhythm(i as u8)), o.rhythm as usize == i)));
        }
        Kind::Note | Kind::Todo | Kind::Mixer | Kind::Apps | Kind::Battery | Kind::Month | Kind::Calculator | Kind::Stopwatch => {
            hint(c, x, row(34.0, 8.0), match w.kind {
                Kind::Note => "Haz clic en el texto para escribir. Son las mismas notas de la isla.",
                Kind::Todo => "Son los mismos pendientes de la isla.",
                Kind::Mixer => "Clic en el icono para silenciar ese programa.",
                Kind::Apps => "Los favoritos se eligen en la isla.",
                Kind::Month => "Los eventos vienen del calendario de la isla.",
                Kind::Stopwatch => "Es el mismo cronómetro de la isla.",
                _ => "Este no tiene más opciones.",
            });
        }
    }
    let b = Rect::new(r.x, r.bottom() - 36.0, 150.0, 34.0);
    let hot = x.hot(b);
    c.fill_round(b, 17.0, x.p.danger.alpha(if hot { 0.24 } else { 0.14 }));
    c.icon(Icon::Trash, Rect::new(b.x + 14.0, b.y + 9.0, 16.0, 16.0), x.p.danger);
    c.text("Quitar", Rect::new(b.x + 38.0, b.y, 100.0, b.h), &Text::new(12.5, x.p.danger).weight(Weight::Semibold));
    x.hit(b, Cmd::Remove);
}

/// Fecha por defecto de una cuenta atrás nueva: el próximo Año Nuevo.
pub fn next_year(today: Date) -> Date {
    Date { year: today.year + 1, month: 1, day: 1 }
}
