//! La isla: forma, resortes y composición de la compacta, la burbuja y la vista abierta.
use crate::{activity::{Lead, Pill, Trail}, clock::Now, fmt, place::Frame, state::State, theme::{self, Palette}, ui::{id, tune, Cmd, Cx, Kind, SortList, Ui}, views::{self, home, weather, View, SECTIONS}};
use islet_core::{Action, AgentStatus, Spring};
use islet_gfx::{Canvas, Color, Icon, Island, Rect, Text, Weight};

/// Ancho abierta, y lienzo con sitio para la sombra y el rebote.
pub const WIDTH: f32 = 560.0;
pub const CANVAS: (f32, f32) = (700.0, 516.0);
pub const MAX_H: f32 = 420.0;
/// Aire que se deja encima de la isla dentro del lienzo; el resto del margen lo pone la ventana.
pub const HEADROOM: f32 = 16.0;
const BAR_H: f32 = 52.0;
const PAD: f32 = 16.0;
#[cfg(test)]
pub const MAX_BODY: f32 = MAX_H - BAR_H - PAD;
pub const COMPACT_H: f32 = 36.0;
const TALL_H: f32 = 54.0;
const BUBBLE_GAP: f32 = 8.0;
/// Escondida queda esta tira pegada arriba; bajo el puntero crece.
const STRIP: (f32, f32) = (76.0, 8.0);
const STRIP_HOT: (f32, f32) = (96.0, 12.0);
/// Zona de cada lado de la compacta de donde se jala su ancho.
const GRIP: f32 = 8.0;
const OPEN_RADIUS: f32 = 30.0;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub struct Shell {
    pub open: bool,
    pub view: View,
    leaving: Option<(View, f32)>,
    dir: f32,
    /// Centro, y el borde que no se mueve (`Frame::up`).
    x: Spring,
    y: Spring,
    w: Spring,
    h: Spring,
    r: Spring,
    /// 0 compacta, 1 abierta.
    o: Spring,
    /// Entrada de la vista nueva.
    tab: Spring,
    pill: Option<Pill>,
    old: Option<Pill>,
    swap: Spring,
    bubble: Option<Pill>,
    b: Spring,
    /// Fase del degradado de Aurora: solo corre con la isla abierta.
    pub phase: f32,
    /// 1: escondida en su tira.
    hid: Spring,
    /// Opacidad de toda la isla: en reposo, o mientras cede el paso.
    pub fade: Spring,
    frame: Frame,
    /// Aparece ya en su sitio, sin moverse hasta él.
    jump: bool,
    first: bool,
    drawn: Vec<Island>,
    /// De donde se puede agarrar la isla abierta.
    handle: Option<Rect>,
    /// Tema propio del usuario: escena y vidrio.
    pub look: Option<islet_look::Look>,
}

impl Default for Shell {
    fn default() -> Self {
        let one = |r| Spring::new(1.0, r, 1.0);
        let frame = Frame::default();
        Self {
            open: false,
            view: View::Home,
            leaving: None,
            dir: 1.0,
            x: Spring::new(frame.x, 0.38, 0.8),
            y: Spring::new(frame.pill, 0.38, 0.8),
            w: Spring::new(170.0, 0.38, 0.8),
            h: Spring::new(COMPACT_H, 0.38, 0.8),
            r: Spring::new(COMPACT_H / 2.0, 0.38, 1.0),
            o: Spring::new(0.0, 0.38, 1.0),
            tab: one(0.30),
            pill: None,
            old: None,
            swap: one(0.32),
            bubble: None,
            b: Spring::new(0.0, 0.34, 0.85),
            phase: 1.0,
            hid: Spring::new(0.0, 0.30, 1.0),
            fade: one(0.22),
            frame,
            jump: false,
            first: true,
            drawn: Vec::new(),
            handle: None,
            look: None,
        }
    }
}

impl Shell {
    pub fn at(view: View) -> Self {
        Self { view, ..Self::default() }
    }
    pub fn set_open(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        let (response, ratio) = if open { (0.38, 0.8) } else { (0.30, 1.0) };
        for s in self.body() {
            tune(s, response, ratio);
        }
        tune(&mut self.r, response, 1.0);
        tune(&mut self.o, response, 1.0);
        // Al abrir, la burbuja se recoge antes de que la isla la alcance.
        tune(&mut self.b, if open { 0.16 } else { 0.36 }, if open { 1.0 } else { 0.85 });
        self.o.to(open as u32 as f32);
        self.leaving = None;
        self.tab.snap(1.0);
    }
    pub fn go(&mut self, v: View) {
        if v == self.view {
            return;
        }
        if self.open {
            self.dir = if v.index() > self.view.index() { 1.0 } else { -1.0 };
            self.leaving = Some((self.view, self.tab.value));
            self.tab.snap(0.0);
            self.tab.to(1.0);
            for s in self.body() {
                tune(s, 0.34, 0.9);
            }
        }
        self.view = v;
    }
    /// Sitio y tamaño van siempre al mismo paso: si no, el borde que debe quedarse quieto temblaría.
    fn body(&mut self) -> [&mut Spring; 4] {
        [&mut self.x, &mut self.y, &mut self.w, &mut self.h]
    }
    fn springs(&mut self) -> [&mut Spring; 11] {
        [&mut self.x, &mut self.y, &mut self.w, &mut self.h, &mut self.r, &mut self.o, &mut self.tab, &mut self.swap, &mut self.b, &mut self.hid, &mut self.fade]
    }
    pub fn frame(&self) -> &Frame {
        &self.frame
    }
    /// Otro acomodo dentro del lienzo. `glide`: llega con sus resortes desde donde se veía.
    pub fn reframe(&mut self, f: Frame, glide: bool) {
        if f.up != self.frame.up {
            self.y.value += if f.up { self.h.value } else { -self.h.value };
        }
        self.jump |= !glide;
        self.frame = f;
    }
    /// En la mano: la compacta se queda bajo `at` (del lienzo) y sin límites, que los pone la pantalla al soltarla.
    pub fn hold(&mut self, at: (f32, f32)) {
        let mut f = Frame { lo: -4000.0, hi: 4000.0, notch: false, x: self.x.target, pill: self.y.target, ..self.frame };
        if self.o.value > 0.3 {
            // Venía abierta: se recoge hacia la mano.
            (f.x, f.pill) = (at.0, at.1 + if f.up { 0.5 } else { -0.5 } * COMPACT_H);
        }
        self.frame = f;
    }
    /// ¿Ese punto es de la barra de la isla abierta, donde no hay ningún botón?
    pub fn on_handle(&self, x: f32, y: f32) -> bool {
        self.open && self.handle.is_some_and(|h| h.contains(x, y))
    }
    pub fn step(&mut self, dt: f32) {
        for s in self.springs() {
            s.step(dt);
        }
        if self.o.value > 0.5 {
            self.phase = (self.phase + dt) % theme::AURORA_TURN;
        }
        if self.tab.at_rest() {
            self.leaving = None;
        }
        if self.swap.at_rest() {
            self.old = None;
        }
    }
    pub fn moving(&self) -> bool {
        [&self.x, &self.y, &self.w, &self.h, &self.r, &self.o, &self.tab, &self.swap, &self.b, &self.hid, &self.fade].iter().any(|s| !s.at_rest())
    }
    pub fn settle(&mut self) {
        for s in self.springs() {
            s.snap(s.target);
        }
        self.leaving = None;
        self.old = None;
    }
    /// Lo que se vio en el último cuadro, en coordenadas del lienzo: para recortar los clics.
    pub fn silhouettes(&self) -> &[Island] {
        &self.drawn
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.drawn.iter().any(|i| i.contains(x, y))
    }

    fn set_pills(&mut self, main: Pill, bubble: Option<Pill>, tucked: bool) {
        if self.pill.as_ref().is_none_or(|p| p.key != main.key) {
            if let Some(p) = self.pill.take() {
                if self.o.value < 0.5 {
                    self.old = Some(p);
                    self.swap.snap(0.0);
                    self.swap.to(1.0);
                }
            }
            if !self.open {
                for s in self.body() {
                    tune(s, 0.40, 0.82);
                }
            }
        }
        self.pill = Some(main);
        self.b.to((bubble.is_some() && !self.open && !tucked) as u32 as f32);
        if bubble.is_some() {
            self.bubble = bubble;
        } else if self.b.at_rest() {
            self.bubble = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &Canvas, s: &State, p: &Palette, ui: &mut Ui, now: &Now, main: Pill, bubble: Option<Pill>) {
        ui.begin();
        let tucked = s.config.tucked && !self.open;
        self.set_pills(main, bubble, tucked);
        let f = self.frame;
        let page = self.view.page();
        let open_h = (BAR_H + (page.height)(s) + PAD).min(f.room);
        let compact = if tucked {
            let k = ui.anim(STRIP_ID ^ 1, (ui.hover == Some(STRIP_ID) || ui.pressed == Some(STRIP_ID)) as u32 as f32, 0.2);
            (STRIP.0 + (STRIP_HOT.0 - STRIP.0) * k, STRIP.1 + (STRIP_HOT.1 - STRIP.1) * k)
        } else {
            self.pill.as_ref().map_or((170.0, COMPACT_H), |q| {
                let (w, h) = pill_size(c, q, s.config.extra_width);
                (w.min(f.hi - f.lo - 2.0 * self.b.target * (BUBBLE_GAP + COMPACT_H)), h)
            })
        };
        let (tw, th, tr) = if self.open { (WIDTH, open_h, OPEN_RADIUS) } else { (compact.0, compact.1, compact.1 / 2.0) };
        // La compacta y su burbuja van centradas en su sitio, sin salirse de la pantalla.
        let half = tw / 2.0 + self.b.target * (BUBBLE_GAP + COMPACT_H) / 2.0;
        let middle = if f.lo + half < f.hi - half { f.x.clamp(f.lo + half, f.hi - half) } else { (f.lo + f.hi) / 2.0 };
        self.x.to(if self.open { CANVAS.0 / 2.0 } else { middle });
        self.y.to(if self.open { f.edge } else { f.pill });
        self.w.to(tw);
        self.h.to(th);
        self.r.to(tr);
        self.hid.to(tucked as u32 as f32);
        if std::mem::take(&mut self.jump) {
            for s in [&mut self.x, &mut self.y] {
                s.snap(s.target);
            }
        }
        if ui.instant || std::mem::take(&mut self.first) {
            self.settle();
        }
        let o = self.o.value.clamp(0.0, 1.0);
        let hid = self.hid.value.clamp(0.0, 1.0);

        // Forma. En reposo, sobre la rejilla de píxeles.
        let b = self.b.value.max(0.0);
        let shift = (BUBBLE_GAP + COMPACT_H) * self.b.value / 2.0;
        let least = 20.0 - 16.0 * hid;
        let (w, h) = (self.w.value.max(20.0), self.h.value.max(least));
        let y = if f.up { self.y.value - h } else { self.y.value };
        let mut rect = Rect::new(self.x.value - w / 2.0 - shift, y, w, h);
        if !self.moving() {
            rect = c.snap_rect(rect);
        }
        let ears = if f.notch { 9.0 } else { 0.0 };
        let radius = self.r.value.clamp(least / 5.0, (h / 2.0).max(least / 5.0));
        let low = if f.notch { radius.min(h / 2.0).max(14.0f32.min(h / 2.0)) } else { radius };
        let shape = Island::new(rect, radius * (1.0 - hid), low + (h * 0.8 - low) * hid, ears);
        let small = (b > 0.02).then(|| {
            let size = COMPACT_H * (0.5 + 0.5 * b.min(1.06));
            // Nace de dentro de la isla y se separa.
            let x = rect.right() - COMPACT_H / 2.0 + (BUBBLE_GAP + COMPACT_H) * self.b.value + ears * b;
            let y = if f.notch { rect.y + COMPACT_H / 2.0 + 1.0 } else if f.up { rect.bottom() - rect.h.min(TALL_H) / 2.0 } else { rect.y + rect.h.min(TALL_H) / 2.0 };
            let q = Rect::centered_at(x, y, size, size);
            let q = if self.moving() { q } else { c.snap_rect(q) };
            Island::new(q, size / 2.0, size / 2.0, 0.0)
        });
        self.drawn.clear();
        self.drawn.push(shape);
        self.drawn.extend(small);
        // Lo que se ve abierto sigue al borde fijo mientras la forma llega.
        let top = if f.up { rect.bottom() - open_h } else { rect.y };
        let frame = Rect::new(CANVAS.0 / 2.0 - WIDTH / 2.0, top, WIDTH, open_h);
        self.handle = Some(if f.up { Rect { y: frame.bottom() - BAR_H, h: BAR_H, ..frame } } else { Rect { h: BAR_H, ..frame } });

        c.layer(self.fade.value.clamp(0.0, 1.0), |_| {
            let (blur, dy) = (14.0 + 16.0 * o, 4.0 + 6.0 * o);
            let shade = Color::BLACK.alpha(if s.config.shadow { p.shadow * (0.8 + 0.2 * o) * (1.0 - 0.6 * hid) } else { 0.0 });
            if let Some(q) = &small {
                if s.config.shadow {
                    c.island_shadow(q, 14.0, 4.0, shade.alpha(b.min(1.0)));
                }
                self.fill(c, p, q);
            }
            if s.config.shadow {
                c.island_shadow(&shape, blur, dy, shade);
            }
            self.fill(c, p, &shape);

            let compact_alpha = (1.0 - smooth(o * 3.4)) * (1.0 - smooth(hid * 2.5));
            let open_alpha = smooth((o - 0.22) / 0.55);
            let mut cx = Cx { c, s, p, ui, now, clip: None, area: None, owner: None };
            c.clip_island(&shape, |_| {
                if compact_alpha > 0.0 {
                    let (new, gone) = (smooth(self.swap.value * 1.5 - 0.35), 1.0 - smooth(self.swap.value * 2.6));
                    if let Some(q) = &self.old {
                        c.layer(compact_alpha * gone, |_| compact_content(&mut cx, q, rect, f32::INFINITY, false));
                    }
                    if let Some(q) = &self.pill {
                        let a = if self.old.is_some() { new } else { 1.0 };
                        let live = !self.open && !tucked && a > 0.5;
                        cx.clip = live.then_some(rect);
                        c.layer(compact_alpha * a, |_| c.transform(1.0, (0.0, 0.0), 0.0, (1.0 - a) * 5.0, |_| compact_content(&mut cx, q, rect, if self.open { f32::INFINITY } else { self.w.target }, live)));
                    }
                }
                if tucked {
                    cx.clip = Some(rect);
                    strip(&mut cx, rect, hid);
                }
                if open_alpha > 0.0 {
                    let hot = self.open && open_alpha > 0.5;
                    // El contenido crece con la isla: nunca se ve cortado por los lados.
                    let fit = if self.w.at_rest() { 1.0 } else { (w / WIDTH).min(1.0) };
                    let (away, anchor) = if f.up { (-1.0, frame.bottom()) } else { (1.0, top) };
                    c.layer(open_alpha, |_| {
                        c.transform(fit, (CANVAS.0 / 2.0, anchor), self.x.value - CANVAS.0 / 2.0 - shift, (1.0 - open_alpha) * 6.0 * away, |_| self.open_content(&mut cx, frame, hot));
                    });
                }
            });
            c.island_stroke(&shape, c.hairline(), p.edge);
            if let (Some(i), Some(q)) = (&small, &self.bubble) {
                // Al nacer pasa por debajo de la isla, así que su contenido espera a estar fuera.
                let a = smooth(b * 2.0 - 1.0);
                c.layer(a, |_| {
                    bubble_content(&mut cx, q, i.rect);
                    c.island_stroke(i, c.hairline(), p.edge);
                });
                if b > 0.6 && !self.open && !tucked {
                    cx.clip = Some(i.rect);
                    cx.hit(id("burbuja", 0), i.rect, Kind::Pill(q.go.clone().unwrap_or(Cmd::Go(q.view))));
                }
            }
        });
        ui.end();
    }

    fn fill(&self, c: &Canvas, p: &Palette, i: &Island) {
        if let Some(l) = &self.look {
            if l.glassy() {
                c.erase_island(i);
            }
            return l.fill(c, i, self.o.value.clamp(0.0, 1.0));
        }
        c.island_gradient(i, p.bg, p.bg2, 90.0);
        if p.aurora {
            c.clip_island(i, |c| aurora(c, i.rect, self.phase, 1.0));
        }
    }

    fn open_content(&self, cx: &mut Cx, r: Rect, hot: bool) {
        let c = cx.c;
        let up = self.frame.up;
        let mut body = r.inset_xy(PAD, 0.0);
        let cut = if up { (PAD, BAR_H) } else { (BAR_H, PAD) };
        body.cut_top(cut.0);
        body.cut_bottom(cut.1);
        let t = self.tab.value.clamp(0.0, 1.0);
        cx.clip = None;
        if let Some((v, was)) = self.leaving {
            let a = was.clamp(0.0, 1.0) * (1.0 - smooth(t * 2.4));
            let page = v.page();
            let h = (page.height)(cx.s).min(self.frame.room - BAR_H - PAD);
            let old = Rect { h, y: if up { body.bottom() - h } else { body.y }, ..body };
            c.layer(a, |_| c.transform(1.0, (0.0, 0.0), -self.dir * 14.0 * smooth(t), 0.0, |_| (page.draw)(cx, old)));
        }
        let a = if self.leaving.is_some() { smooth(t * 1.5 - 0.3) } else { 1.0 };
        cx.clip = (hot && a > 0.4).then_some(r);
        c.layer(a, |_| c.transform(1.0, (0.0, 0.0), self.dir * 14.0 * (1.0 - a), 0.0, |_| (self.view.page().draw)(cx, body)));
        cx.clip = hot.then_some(r);
        // La barra, siempre junto al borde que no se mueve: al cambiar de sección los iconos no se van de debajo del puntero.
        self.bar(cx, Rect::new(r.x + 12.0, if up { r.bottom() - 42.0 } else { r.y + 10.0 }, r.w - 24.0, 32.0));
        crate::hub::view::toast(cx, r, up, self.view);
        cx.draw_tip(r);
    }

    fn bar(&self, cx: &mut Cx, mut r: Rect) {
        let p = cx.p;
        if self.view == View::Drop {
            // Con un archivo en la mano los iconos solo estorban.
            let t = cx.t(13.0, p.text2).weight(Weight::Medium).center();
            return cx.c.text("Suéltalo en una de las zonas", r, &t);
        }
        let label = |c: &Canvas, v: View| c.measure(v.page().label, 160.0, &Text::new(12.5, p.text).weight(Weight::Semibold)).0;
        let one = |cx: &mut Cx, r: &mut Rect, v: View, right: bool| {
            let k = cx.ui.anim(id("pestaña", v as u64), (v == self.view) as u32 as f32, 0.28);
            let w = 34.0 + k * (label(cx.c, v) + 13.0);
            (v, if right { r.cut_right(w) } else { r.cut_left(w) }, k)
        };
        let (v, b, k) = one(cx, &mut r, View::Settings, true);
        tab(cx, v, b, k);
        r.cut_right(1.0);
        let tabs: Vec<_> = views::bar(&cx.s.config, self.view)
            .into_iter()
            .chain([View::More])
            .map(|v| {
                let t = one(cx, &mut r, v, false);
                r.cut_left(1.0);
                t
            })
            .collect();
        // La que se está moviendo, encima de las demás.
        let held = |cx: &Cx, v: View| cx.ui.sorting.is_some_and(|s| s.id == tab_id(v));
        for on_top in [false, true] {
            for (v, b, k) in tabs.iter().filter(|t| held(cx, t.0) == on_top).copied().collect::<Vec<_>>() {
                tab(cx, v, b, k);
            }
        }
        crate::activity_b::badge(cx, &mut r);
        r.cut_right(8.0);
        // La hora, salvo en Inicio, donde ya está en grande, y si queda sitio.
        let time = fmt::clock(&cx.now.local, &cx.s.config);
        let t = cx.t(12.5, p.text2).weight(Weight::Medium).tabular().end();
        let fits = cx.c.measure(&time, 120.0, &t).0 + 10.0 <= r.w;
        let k = cx.ui.anim(id("hora-barra", 0), (self.view != View::Home && fits) as u32 as f32, 0.25);
        if fits {
            cx.c.text(&time, r, &t.color(p.text2.alpha(k)));
        }
    }
}
const STRIP_ID: u64 = id("tira", 0);
/// Escondida: una raya que se tiñe si algo está esperando al usuario.
fn strip(cx: &mut Cx, r: Rect, hid: f32) {
    let s = cx.s;
    let waiting = !s.hub.ringing.is_empty() || s.reminders.iter().any(|r| r.fired) || s.agents.iter().any(|a| a.status == AgentStatus::Needs);
    let h = cx.heat(STRIP_ID);
    let (w, t) = (34.0 + 8.0 * h, 2.5 + 0.5 * h);
    let live = crate::activity_b::on_tape(s);
    let color = if live { cx.p.danger } else if waiting { cx.p.warn } else { cx.p.text3.mix(cx.p.text, h) };
    cx.c.fill_round(Rect::centered_at(r.center().0, r.bottom() - 2.5 - t / 2.0, w, t), t / 2.0, color.alpha(smooth(hid * 2.0 - 1.0)));
    cx.hit(STRIP_ID, r, Kind::Pill(Cmd::Act(Action::Tuck(false))));
}

/// Lo que pide atención en una sección que no es la abierta.
pub fn alert(cx: &Cx, v: View) -> Option<Color> {
    let (p, s) = (cx.p, cx.s);
    match v {
        View::Timers if s.reminders.iter().any(|r| r.fired) || !s.hub.ringing.is_empty() => Some(p.warn),
        View::Agents if s.agents.iter().any(|a| a.status == AgentStatus::Needs) => Some(p.warn),
        View::Agents if cx.ui.news => Some(p.good),
        View::Notifications if s.notes.fresh => Some(p.accent),
        View::Convert if s.convert.active().next().is_some() => Some(p.accent),
        View::Web if s.page_open => Some(p.good),
        View::Chats if s.extra.chat.is_some() => Some(p.good),
        View::Capture if s.extra.recording.is_some() => Some(p.danger),
        // Lo de las secciones sin icono propio se anuncia aquí.
        View::More => {
            let shown = views::bar(&s.config, View::Home);
            SECTIONS.iter().filter(|v| !shown.contains(v)).find_map(|v| alert(cx, *v))
        }
        _ => None,
    }
}

fn tab_id(v: View) -> u64 {
    id("ir", v as u64)
}
fn tab(cx: &mut Cx, v: View, slot: Rect, k: f32) {
    let (p, page) = (cx.p, v.page());
    let key = tab_id(v);
    // Las fijadas se reordenan arrastrándolas.
    let at = v.tab().and_then(|t| cx.s.config.bar.iter().position(|b| *b == t));
    let r = if at.is_some() { cx.slide_into(SortList::Bar, key, slot) } else { slot };
    let h = cx.heat(key);
    cx.c.fill_round(r, 11.0, p.fill2.alpha((h * 0.6 * (1.0 - k)).max(k * 0.95)));
    let mut q = r;
    let icon = q.cut_left(34.0);
    let side = 18.5;
    cx.c.icon(page.icon, icon.centered(side, side), p.text2.mix(p.text, h).mix(p.accent, k));
    if let Some(c) = alert(cx, v).filter(|_| k < 1.0) {
        let (x, y) = icon.center();
        // Los tres puntos de "Más" son bajos: el aviso se les arrima.
        let at = (x + 8.5, y - if v == View::More { 6.0 } else { 8.0 });
        cx.c.circle(at, 4.8, p.bg.alpha(1.0 - k));
        cx.c.circle(at, 3.2, c.alpha(1.0 - k));
    }
    if k < 0.5 {
        cx.tip(key, r, page.label);
    }
    if k > 0.02 {
        cx.c.clip_round(r, 0.0, |c| c.text(page.label, Rect::new(icon.right() - 1.0, r.y, 160.0, r.h), &Text::new(12.5, p.text.alpha(smooth(k * 1.6 - 0.6))).weight(Weight::Semibold)));
    }
    cx.focus_ring(key, r, 11.0);
    let cmd = Cmd::Go(v);
    cx.hit(key, slot, match at {
        Some(at) => Kind::Sort { list: SortList::Bar, at, cmd },
        None => Kind::Button(cmd),
    });
}

/// Las luces de Aurora. `strength`: 1 en la isla, menos en la miniatura de Ajustes.
pub fn aurora(c: &Canvas, r: Rect, phase: f32, strength: f32) {
    let k = r.w.max(120.0);
    for l in theme::aurora(phase) {
        c.glow((r.x + r.w * l.at.0, r.y + r.h * l.at.1), k * l.radius, l.color.alpha(strength));
    }
}

// --- Compacta ---

/// Lado del personaje en la compacta.
const BUDDY: f32 = 27.0;

fn lead_width(l: &Lead) -> (f32, f32, f32) {
    // (margen izquierdo, ancho, hueco después)
    match l {
        Lead::None => (16.0, 0.0, 0.0),
        Lead::Icon(..) | Lead::Swatch(_) => (12.0, 18.0, 8.0),
        Lead::Badge(..) => (10.0, 34.0, 12.0),
        Lead::Art(..) => (6.0, 24.0, 10.0),
        Lead::Ring(..) | Lead::Progress(..) => (9.0, 19.0, 9.0),
        Lead::Sky(..) => (11.0, 21.0, 8.0),
        Lead::App(..) | Lead::Buddy { tint: Some(_), .. } => (10.0, 34.0, 12.0),
        Lead::Buddy { sky, .. } => (8.0, BUDDY + if sky.is_some() { 7.0 + 21.0 } else { 0.0 }, 8.0),
        Lead::Dial(..) => (9.0, 19.0, 9.0),
        Lead::Call(..) => (12.0, 18.0, 8.0),
    }
}
fn title_style(p: &Pill) -> Text {
    Text::new(if p.tall() { 13.5 } else { 13.0 }, p.title_color).weight(if p.tall() { Weight::Semibold } else { Weight::Medium })
}
fn trail_style(color: Color, strong: bool) -> Text {
    let t = Text::new(if strong { 13.0 } else { 12.0 }, color).weight(if strong { Weight::Semibold } else { Weight::Medium });
    if strong { t.tabular() } else { t }
}
fn small_button(c: &Canvas, label: &str) -> f32 {
    c.measure(label, 200.0, &Text::new(12.0, Color::WHITE).weight(Weight::Semibold)).0 + 24.0
}
/// (ancho, margen derecho)
fn trail_width(c: &Canvas, t: &Trail) -> (f32, f32) {
    match t {
        Trail::None => (0.0, 16.0),
        Trail::Text(s, col, strong) => (c.measure(s, 160.0, &trail_style(*col, *strong)).0, 16.0),
        Trail::Bars(_) => (19.5, 15.0),
        Trail::Buddy => (BUDDY, 9.0),
        Trail::Level(_, _, col) => (112.0 + 10.0 + c.measure("100", 60.0, &trail_style(*col, true)).0, 15.0),
        Trail::Battery(_, s, col) => (25.0 + 7.0 + c.measure(s, 60.0, &trail_style(*col, true)).0, 15.0),
        Trail::Buttons(b) => (b.iter().map(|b| small_button(c, b.0)).sum::<f32>() + 6.0 * b.len().saturating_sub(1) as f32, 15.0),
    }
}
fn title_width(c: &Canvas, p: &Pill) -> f32 {
    let max = if p.long { 300.0 } else if p.tall() { 216.0 } else { 172.0 };
    let t = c.measure(&p.title, max, &title_style(p)).0;
    t.max(if p.tall() { c.measure(&p.sub, max, &Text::new(12.0, p.title_color)).0 } else { 0.0 })
}
/// Hueco entre el texto y lo de la derecha.
fn middle(p: &Pill, title: f32, trail: f32) -> f32 {
    match (title > 0.0 && trail > 0.0, p.tall()) {
        (false, _) => 0.0,
        (_, true) => 18.0,
        _ => 14.0,
    }
}
/// `extra`: lo que el usuario la ensanchó. Se lo queda el texto.
pub fn pill_size(c: &Canvas, p: &Pill, extra: f32) -> (f32, f32) {
    let (left, lead, gap) = lead_width(&p.lead);
    let (trail, right) = trail_width(c, &p.trail);
    let title = title_width(c, p);
    let mid = middle(p, title, trail);
    let w = left + lead + gap + title + mid + trail + right;
    // A píxel par: centrada, sus dos bordes caen en la rejilla.
    let px = ((w.max(124.0) + extra) * c.scale() / 2.0).ceil() * 2.0 / c.scale();
    (px, if p.tall() { TALL_H } else { COMPACT_H })
}

/// `fit`: el ancho que va a tener la isla.
pub fn compact_content(cx: &mut Cx, q: &Pill, island: Rect, fit: f32, live: bool) {
    let (w, h) = pill_size(cx.c, q, cx.s.config.extra_width);
    // En una pantalla angosta puede no caber todo lo que se ensanchó.
    let w = w.min(fit);
    let (x, y) = island.center();
    let r = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
    let r = if live && (island.w - w).abs() < 0.9 { island } else { r };
    let (p, c) = (cx.p, cx.c);
    if live {
        let key = id("compacta", 0);
        let heat = cx.heat(key);
        c.fill_round(r, h / 2.0, p.text.alpha(0.035 * heat));
        cx.hit(key, r, Kind::Pill(Cmd::Go(q.view)));
        if !cx.s.config.locked {
            for side in [-1.0f32, 1.0] {
                let key = id("borde", (side > 0.0) as u64);
                let b = Rect { x: if side < 0.0 { r.x } else { r.right() - GRIP }, w: GRIP, ..r };
                let k = cx.heat(key);
                c.fill_round(b.centered(2.0, 12.0), 1.0, p.text2.alpha(0.7 * k));
                cx.hit(key, b, Kind::Edge(side, Cmd::Go(q.view)));
            }
        }
    }
    let (left, lead, gap) = lead_width(&q.lead);
    let (trail, right) = trail_width(c, &q.trail);
    let mut k = r;
    k.cut_left(left);
    lead_draw(cx, &q.lead, k.cut_left(lead));
    k.cut_left(gap);
    k.cut_right(right);
    let alone = q.title.is_empty() && matches!((&q.lead, &q.trail), (Lead::None, Trail::Text(..)));
    let t = if alone { r.centered(trail + 2.0, r.h) } else { k.cut_right(trail) };
    k.cut_right(middle(q, title_width(c, q), trail));
    if q.tall() {
        let mut two = k.centered(k.w, 36.0);
        c.text(&q.title, two.cut_top(18.5), &title_style(q));
        c.text(&q.sub, two, &cx.t(12.0, p.text2));
    } else {
        c.text(&q.title, k, &title_style(q));
    }
    match &q.trail {
        Trail::None => {}
        Trail::Text(s, col, strong) => c.text(s, t, &trail_style(*col, *strong).end()),
        Trail::Bars(col) => bars(cx, t, *col),
        Trail::Buddy => cx.ui.buddy.draw(c, t.centered(BUDDY, BUDDY)),
        Trail::Level(v, s, col) => {
            let mut t = t;
            let n = t.cut_right(trail - 122.0);
            c.text(s, n, &trail_style(p.text, true).end());
            t.cut_right(10.0);
            let v = cx.ui.anim(id("nivel", 0), *v, 0.16);
            cx.slider(0, t, v, *col, None);
        }
        Trail::Battery(v, s, col) => {
            let mut t = t;
            home::battery(cx, t.cut_left(25.0), *v, false, *col);
            c.text(s, t, &trail_style(p.text, true).end());
        }
        Trail::Buttons(list) => {
            let mut t = t;
            for (i, (label, look, cmd)) in list.iter().enumerate() {
                let b = t.cut_left(small_button(c, label)).centered(small_button(c, label), (h - 8.0).min(32.0));
                cx.button(id("aviso", i as u64), b, label, None, *look, cmd.clone());
                t.cut_left(6.0);
            }
        }
    }
    if live {
        crate::hub::view::in_use(cx, r);
    }
}

fn lead_draw(cx: &mut Cx, l: &Lead, r: Rect) {
    let c = cx.c;
    match l {
        Lead::None => {}
        Lead::Icon(i, col) => c.icon(*i, r.centered(18.0, 18.0), *col),
        Lead::Swatch(col) => {
            c.circle(r.center(), 9.0, *col);
            c.stroke_round(r.centered(18.0, 18.0), 9.0, 1.2, cx.p.text.alpha(0.3));
        }
        Lead::Badge(i, col) => {
            c.circle(r.center(), 17.0, col.alpha(0.17));
            c.icon(*i, r.centered(19.0, 19.0), *col);
        }
        Lead::Art(a, col) => art(cx, a, r.centered(24.0, 24.0), 8.0, *col),
        Lead::Sky(w, day) => weather::sky(c, cx.p, *w, *day, r.centered(21.0, 21.0)),
        Lead::App(i, col) => match i {
            Some(i) => c.image(i, r.centered(28.0, 28.0), 7.0),
            None => {
                c.circle(r.center(), 17.0, col.alpha(0.17));
                c.icon(Icon::Bell, r.centered(19.0, 19.0), *col);
            }
        },
        Lead::Buddy { tint: Some(col), .. } => {
            c.circle(r.center(), 17.0, col.alpha(0.17));
            cx.ui.buddy.draw(c, r.centered(29.0, 29.0));
        }
        Lead::Buddy { sky, tint: None } => {
            let mut r = r;
            cx.ui.buddy.draw(c, r.cut_left(BUDDY).centered(BUDDY, BUDDY));
            if let Some((w, day)) = sky {
                weather::sky(c, cx.p, *w, *day, r.cut_right(21.0).centered(21.0, 21.0));
            }
        }
        Lead::Call(_, col) => c.icon(Icon::Phone, r.centered(18.0, 18.0), *col),
        Lead::Progress(f, col) | Lead::Dial(f, _, col) => {
            let f = cx.ui.anim(id("avance", 0), *f, 0.3);
            c.arc(r.center(), 8.2, 0.0, 360.0, 2.6, col.alpha(0.24));
            c.arc(r.center(), 8.2, -90.0, (360.0 * f).max(4.0), 2.6, *col);
        }
        Lead::Ring(f, col) => {
            c.arc(r.center(), 8.2, 0.0, 360.0, 2.6, col.alpha(0.24));
            c.arc(r.center(), 8.2, -90.0, (360.0 * f).max(1.0), 2.6, *col);
        }
    }
}
fn art(cx: &Cx, a: &Option<std::sync::Arc<islet_core::Pixels>>, r: Rect, radius: f32, col: Color) {
    match a {
        Some(a) => cx.c.image(a, r, radius),
        None => {
            cx.c.fill_round(r, radius, col.alpha(0.18));
            cx.c.icon(Icon::Music, r.centered(14.0, 14.0), col);
        }
    }
}
/// Ecualizador decorativo: no escucha el audio.
fn bars(cx: &Cx, r: Rect, col: Color) {
    let t = if cx.ui.instant { 7.3 } else { cx.now.t };
    for (i, (a, b)) in [(5.1f64, 0.0f64), (6.7, 1.9), (5.8, 4.1), (7.4, 2.7)].into_iter().enumerate() {
        let v = (0.5 + 0.3 * (t * a + b).sin() + 0.2 * (t * a * 0.43 + b * 2.0).sin()) as f32;
        let h = 4.0 + 11.0 * v.clamp(0.0, 1.0);
        cx.c.fill_round(Rect::new(r.x + i as f32 * 5.5, r.y + (r.h - h) / 2.0, 3.0, h), 1.5, col);
    }
}
fn bubble_content(cx: &mut Cx, q: &Pill, r: Rect) {
    let c = cx.c;
    match &q.lead {
        Lead::Art(a, col) => art(cx, a, r.centered(24.0, 24.0), 12.0, *col),
        Lead::Ring(f, col) | Lead::Progress(f, col) => {
            c.arc(r.center(), 11.5, 0.0, 360.0, 2.6, col.alpha(0.22));
            c.arc(r.center(), 11.5, -90.0, (360.0 * f).max(1.0), 2.6, *col);
            c.icon(if matches!(q.lead, Lead::Ring(..)) { Icon::Timer } else { Icon::Convert }, r.centered(14.0, 14.0), *col);
        }
        Lead::Sky(w, day) => weather::sky(c, cx.p, *w, *day, r.centered(22.0, 22.0)),
        Lead::App(Some(i), _) => c.image(i, r.centered(22.0, 22.0), 6.0),
        Lead::App(None, col) => c.icon(Icon::Bell, r.centered(18.0, 18.0), *col),
        Lead::Icon(i, col) | Lead::Badge(i, col) => c.icon(*i, r.centered(18.0, 18.0), *col),
        Lead::Swatch(col) => c.circle(r.center(), 9.0, *col),
        Lead::None | Lead::Buddy { .. } => {}
        Lead::Dial(..) | Lead::Call(..) => crate::hub::view::bubble(cx, &q.lead, r),
    }
}
