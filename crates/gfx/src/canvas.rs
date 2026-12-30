//! Lo que las vistas usan para dibujar. Todo en píxeles lógicos.
use crate::{device::{bitmap_props, Device, IconShapes, Shared}, geom::{Color, Rect}, icons::Icon, page::Page, path::{arc_center, parse, Island, Pt, Seg}, text::Text};
use islet_core::Pixels;
use std::{cell::Cell, mem::ManuallyDrop, rc::Rc, sync::{Arc, Weak}};
use windows::core::{Interface, Result, GUID};
use windows::Win32::Graphics::{Direct2D::Common::*, Direct2D::*};
use windows::Foundation::Numerics::{Matrix3x2, Vector2};

pub struct Canvas<'a> {
    shared: &'a Shared,
    dev: &'a Device,
    ctx: &'a ID2D1DeviceContext,
    scale: f32,
    size: (f32, f32),
    /// Dibujando dentro de una lista (sombra o desenfoque), no en la superficie.
    recording: bool,
    xf: Cell<Matrix3x2>,
}

/// Copia de una imagen en la tarjeta de video.
pub(crate) struct Bitmap {
    /// Mientras exista, la dirección del Arc no se puede reutilizar: sirve de clave segura.
    source: Weak<Pixels>,
    brush: ID2D1BitmapBrush1,
    w: u32,
    h: u32,
    reduced: bool,
}

fn v(p: Pt) -> Vector2 {
    Vector2 { x: p.0, y: p.1 }
}
fn color_f(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}
fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}
fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let q = radius.clamp(0.0, (r.w.min(r.h) / 2.0).max(0.0));
    D2D1_ROUNDED_RECT { rect: rect_f(r), radiusX: q, radiusY: q }
}
/// Extremos de un degradado que cubre `r` justo de esquina a esquina. 0° = izquierda a derecha, 90° = arriba a abajo.
fn gradient_line(r: Rect, angle: f32) -> (Pt, Pt) {
    let (s, c) = angle.to_radians().sin_cos();
    let half = (r.w * c.abs() + r.h * s.abs()) / 2.0;
    let (cx, cy) = r.center();
    ((cx - c * half, cy - s * half), (cx + c * half, cy + s * half))
}
/// Mitad de tamaño promediando de a 2x2 (premultiplicado, así que no ensucia los bordes).
fn halve(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (w, h) = (w as usize, h as usize);
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        let (a, b) = (2 * y * w * 4, (2 * y + 1).min(h - 1) * w * 4);
        for x in 0..nw {
            let (l, r) = (2 * x * 4, (2 * x + 1).min(w - 1) * 4);
            for c in 0..4 {
                let sum = [a + l, a + r, b + l, b + r].iter().map(|i| src[i + c] as u32).sum::<u32>();
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (out, nw as u32, nh as u32)
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(shared: &'a Shared, dev: &'a Device, ctx: &'a ID2D1DeviceContext, scale: f32, size: (f32, f32), recording: bool) -> Self {
        Self { shared, dev, ctx, scale, size, recording, xf: Cell::new(Matrix3x2::identity()) }
    }
    /// Píxeles físicos por píxel lógico.
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// Toda la superficie.
    pub fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.0, self.size.1)
    }
    /// Lleva una coordenada al píxel físico más cercano: bordes nítidos en 125 % o 150 %.
    pub fn snap(&self, n: f32) -> f32 {
        (n * self.scale).round() / self.scale
    }
    /// `snap` en los cuatro bordes.
    pub fn snap_rect(&self, r: Rect) -> Rect {
        let (x, y) = (self.snap(r.x), self.snap(r.y));
        Rect::new(x, y, self.snap(r.right()) - x, self.snap(r.bottom()) - y)
    }
    /// Un píxel físico, en lógicos: grosor de las líneas finas.
    pub fn hairline(&self) -> f32 {
        self.scale.round().max(1.0) / self.scale
    }

    fn solid(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.dev.brush.SetColor(&color_f(c)) };
        &self.dev.brush
    }
    fn stops(&self, from: Color, to: Color) -> Result<ID2D1GradientStopCollection> {
        let key = [from.r, from.g, from.b, from.a, to.r, to.g, to.b, to.a].map(f32::to_bits);
        if let Some(s) = self.dev.stops.borrow_mut().get(&key) {
            return Ok(s);
        }
        let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: color_f(from) }, D2D1_GRADIENT_STOP { position: 1.0, color: color_f(to) }];
        let s: ID2D1GradientStopCollection = unsafe { self.ctx.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_16BPC_FLOAT, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)? }.cast()?;
        self.dev.stops.borrow_mut().put(key, s.clone(), 1);
        Ok(s)
    }
    fn linear(&self, (a, b): (Pt, Pt), from: Color, to: Color) -> Result<ID2D1LinearGradientBrush> {
        let s = self.stops(from, to)?;
        unsafe { self.ctx.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v(a), endPoint: v(b) }, None, &s) }
    }

    // --- Formas ---

    pub fn fill_round(&self, r: Rect, radius: f32, c: Color) {
        if r.w > 0.0 && r.h > 0.0 && c.a > 0.0 {
            unsafe { self.ctx.FillRoundedRectangle(&rounded(r, radius), self.solid(c)) }
        }
    }
    /// El trazo queda por dentro de `r`, así no se corta ni se sale.
    pub fn stroke_round(&self, r: Rect, radius: f32, width: f32, c: Color) {
        if r.w > width && r.h > width && width > 0.0 {
            let d = width / 2.0;
            unsafe { self.ctx.DrawRoundedRectangle(&rounded(r.inset(d), radius - d), self.solid(c), width, None::<&ID2D1StrokeStyle>) }
        }
    }
    /// `angle` en grados: 0 = izquierda a derecha, 90 = arriba a abajo.
    pub fn fill_gradient(&self, r: Rect, radius: f32, from: Color, to: Color, angle: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Ok(b) = self.linear(gradient_line(r, angle), from, to) {
            unsafe { self.ctx.FillRoundedRectangle(&rounded(r, radius), &b) }
        }
    }
    pub fn circle(&self, center: Pt, r: f32, c: Color) {
        if r > 0.0 {
            unsafe { self.ctx.FillEllipse(&D2D1_ELLIPSE { point: v(center), radiusX: r, radiusY: r }, self.solid(c)) }
        }
    }
    /// Mancha de luz que se desvanece del centro hacia fuera.
    pub fn glow(&self, center: Pt, r: f32, c: Color) {
        if r <= 0.0 {
            return;
        }
        if let Ok(s) = self.stops(c, c.alpha(0.0)) {
            unsafe {
                let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: v(center), gradientOriginOffset: Vector2::default(), radiusX: r, radiusY: r };
                if let Ok(b) = self.ctx.CreateRadialGradientBrush(&p, None, &s) {
                    self.ctx.FillEllipse(&D2D1_ELLIPSE { point: v(center), radiusX: r, radiusY: r }, &b);
                }
            }
        }
    }
    /// Arco con puntas redondas. 0° = derecha, -90° = arriba; `sweep` positivo = horario. `r` va al centro del trazo.
    pub fn arc(&self, center: Pt, r: f32, from_deg: f32, sweep_deg: f32, width: f32, c: Color) {
        if r <= 0.0 || sweep_deg == 0.0 {
            return;
        }
        if sweep_deg.abs() >= 360.0 {
            unsafe { self.ctx.DrawEllipse(&D2D1_ELLIPSE { point: v(center), radiusX: r, radiusY: r }, self.solid(c), width, None::<&ID2D1StrokeStyle>) }
            return;
        }
        let a = from_deg.to_radians();
        let mut p = vec![Seg::Move((center.0 + r * a.cos(), center.1 + r * a.sin()))];
        arc_center(&mut p, center, r, a, sweep_deg.to_radians());
        self.stroke_path(&p, width, c);
    }
    pub fn line(&self, a: Pt, b: Pt, width: f32, c: Color) {
        unsafe { self.ctx.DrawLine(v(a), v(b), self.solid(c), width, &self.shared.round) }
    }
    pub fn polyline(&self, points: &[Pt], width: f32, c: Color) {
        if let [first, rest @ ..] = points {
            if !rest.is_empty() {
                let p: Vec<Seg> = std::iter::once(Seg::Move(*first)).chain(rest.iter().map(|q| Seg::Line(*q))).collect();
                self.stroke_path(&p, width, c);
            }
        }
    }
    /// Rellena entre los puntos y `base_y`: `from` en el punto más alto, `to` en la base.
    pub fn area(&self, points: &[Pt], base_y: f32, from: Color, to: Color) {
        let (Some(first), Some(last), true) = (points.first(), points.last(), points.len() > 1) else { return };
        let top = points.iter().fold(base_y, |m, p| m.min(p.1));
        if base_y - top < 0.01 {
            return;
        }
        let mut p = vec![Seg::Move((first.0, base_y))];
        p.extend(points.iter().map(|q| Seg::Line(*q)));
        p.extend([Seg::Line((last.0, base_y)), Seg::Close]);
        if let (Ok(g), Ok(b)) = (unsafe { self.shared.geometry(&p) }, self.linear(((0.0, top), (0.0, base_y)), from, to)) {
            unsafe { self.ctx.FillGeometry(&g, &b, None::<&ID2D1Brush>) }
        }
    }
    fn stroke_path(&self, p: &[Seg], width: f32, c: Color) {
        unsafe {
            if let Ok(g) = self.shared.geometry(p) {
                self.ctx.DrawGeometry(&g, self.solid(c), width, &self.shared.round);
            }
        }
    }

    // --- Isla ---

    fn island_geometry(&self, i: &Island, open: bool) -> Result<ID2D1Geometry> {
        let r = i.rect;
        let key = [r.x, r.y, r.w, r.h, i.r_top, i.r_bottom, i.ears, open as u32 as f32].map(f32::to_bits);
        if let Some(g) = self.shared.islands.borrow_mut().get(&key) {
            return Ok(g);
        }
        let g = unsafe { self.shared.geometry(&i.path(open))? };
        self.shared.islands.borrow_mut().put(key, g.clone(), 1);
        Ok(g)
    }
    /// Silueta principal. Ver [`Island`] para el significado de los radios y las orejas.
    pub fn island(&self, rect: Rect, r_top: f32, r_bottom: f32, ears: f32, c: Color) {
        self.island_fill(&Island::new(rect, r_top, r_bottom, ears), c);
    }
    pub fn island_fill(&self, i: &Island, c: Color) {
        if let Ok(g) = self.island_geometry(i, false) {
            unsafe { self.ctx.FillGeometry(&g, self.solid(c), None::<&ID2D1Brush>) }
        }
    }
    pub fn island_gradient(&self, i: &Island, from: Color, to: Color, angle: f32) {
        if let (Ok(g), Ok(b)) = (self.island_geometry(i, false), self.linear(gradient_line(i.rect, angle), from, to)) {
            unsafe { self.ctx.FillGeometry(&g, &b, None::<&ID2D1Brush>) }
        }
    }
    /// Borde interior. Con orejas no se traza el lado pegado a la pantalla.
    pub fn island_stroke(&self, i: &Island, width: f32, c: Color) {
        if i.rect.w > width && i.rect.h > width {
            if let Ok(g) = self.island_geometry(&i.inset(width / 2.0), true) {
                unsafe { self.ctx.DrawGeometry(&g, self.solid(c), width, None::<&ID2D1StrokeStyle>) }
            }
        }
    }
    /// Sombra de la silueta, desplazada `dy` hacia abajo. Dibujar antes que la isla.
    pub fn island_shadow(&self, i: &Island, blur: f32, dy: f32, c: Color) {
        let i = Island { rect: i.rect.offset(0.0, dy), ..*i };
        self.shadow_of(blur, c, |k| k.island_fill(&i, Color::WHITE));
    }
    /// Borra lo dibujado dentro de la silueta. Con vidrio debajo, la sombra no debe oscurecer lo que se ve a través.
    pub fn erase_island(&self, i: &Island) {
        if let Ok(g) = self.island_geometry(i, false) {
            unsafe {
                self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                self.ctx.FillGeometry(&g, self.solid(Color::CLEAR), None::<&ID2D1Brush>);
                self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
        }
    }
    /// Recorta al interior de la silueta, con bordes suaves.
    pub fn clip_island(&self, i: &Island, f: impl FnOnce(&Canvas)) {
        match self.island_geometry(i, false) {
            Ok(g) => self.layered(Some(g), 1.0, None, f),
            Err(_) => f(self),
        }
    }

    // --- Efectos ---

    /// Sombra de un rectángulo redondeado. `blur` como en CSS: se desvanece en unos `blur` px por fuera.
    pub fn shadow(&self, r: Rect, radius: f32, blur: f32, c: Color) {
        self.shadow_of(blur, c, |k| k.fill_round(r, radius, Color::WHITE));
    }
    fn shadow_of(&self, blur: f32, c: Color, f: impl FnOnce(&Canvas)) {
        if c.a <= 0.0 {
            return;
        }
        let col: Vec<u8> = [c.r, c.g, c.b, c.a].iter().flat_map(|n| n.to_ne_bytes()).collect();
        self.effect(&CLSID_D2D1Shadow, &self.dev.shadow, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, blur, Some(&col), f);
    }
    /// Dibuja `f` desenfocado; con `radius` casi 0, normal. Útil para entradas de contenido.
    pub fn blur(&self, radius: f32, f: impl FnOnce(&Canvas)) {
        if radius < 0.1 {
            return f(self);
        }
        self.effect(&CLSID_D2D1GaussianBlur, &self.dev.blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, radius, None, f)
    }
    fn effect(&self, id: &GUID, shared: &ID2D1Effect, prop: u32, blur: f32, shadow: Option<&[u8]>, f: impl FnOnce(&Canvas)) {
        unsafe {
            // Grabar primero: `f` puede usar este mismo efecto por dentro.
            let Ok(list) = self.dev.record(self.shared, self.scale, self.size, f) else { return };
            // Una lista guarda el efecto por referencia, no su estado: ahí cada uso necesita el suyo.
            let own = if self.recording { self.ctx.CreateEffect(id).ok() } else { None };
            let e = own.as_ref().unwrap_or(shared);
            if let Some(c) = shadow {
                let _ = e.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, c);
            }
            let _ = e.SetValue(prop, D2D1_PROPERTY_TYPE_FLOAT, &(blur.max(0.0) / 2.0).min(250.0).to_ne_bytes());
            e.SetInput(0, &list, true);
            if let Ok(out) = e.GetOutput() {
                self.ctx.DrawImage(&out, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            }
            if own.is_none() {
                e.SetInput(0, None::<&ID2D1Image>, false);
            }
        }
    }

    /// Recorta a un rectángulo redondeado. Con radio 0 es mucho más barato (sirve para listas con desplazamiento).
    pub fn clip_round(&self, r: Rect, radius: f32, f: impl FnOnce(&Canvas)) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if radius <= 0.0 {
            unsafe { self.ctx.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            f(self);
            unsafe { self.ctx.PopAxisAlignedClip() };
            return;
        }
        match unsafe { self.shared.round_geometry(&rounded(r, radius)) } {
            Ok(g) => self.layered(Some(g), 1.0, None, f),
            Err(_) => f(self),
        }
    }
    /// Recorta a `r` desvaneciendo lo de dentro hacia sus bordes de arriba y de abajo, a lo largo de `deep`. `top` y
    /// `bottom`: 0 sin desvanecer, 1 hasta desaparecer. Al ser una máscara sirve sobre cualquier fondo.
    pub fn clip_fade(&self, r: Rect, deep: f32, top: f32, bottom: f32, f: impl FnOnce(&Canvas)) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if top < 0.004 && bottom < 0.004 {
            return self.clip_round(r, 0.0, f);
        }
        let mask = |a: f32| D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 - a.clamp(0.0, 1.0) };
        let k = (deep / r.h).clamp(0.0, 0.5);
        let stops = [(0.0, top), (k, 0.0), (1.0 - k, 0.0), (1.0, bottom)].map(|(p, a)| D2D1_GRADIENT_STOP { position: p, color: mask(a) });
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v((r.x, r.y)), endPoint: v((r.x, r.bottom())) };
        let brush = unsafe {
            <&ID2D1RenderTarget>::from(self.ctx).CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).and_then(|s| self.ctx.CreateLinearGradientBrush(&line, None, &s))
        };
        match brush {
            Ok(b) => self.clip_round(r, 0.0, |c| c.layered(None, 1.0, b.cast().ok(), f)),
            Err(_) => self.clip_round(r, 0.0, f),
        }
    }
    /// Opacidad de grupo: lo que se encima dentro no se transparenta entre sí. Con 0 ni siquiera llama a `f`.
    pub fn layer(&self, opacity: f32, f: impl FnOnce(&Canvas)) {
        if opacity >= 0.999 {
            f(self)
        } else if opacity > 0.001 {
            self.layered(None, opacity, None, f)
        }
    }
    fn layered(&self, mask: Option<ID2D1Geometry>, opacity: f32, brush: Option<ID2D1Brush>, f: impl FnOnce(&Canvas)) {
        const BIG: f32 = 1e6;
        let mut p = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: -BIG, top: -BIG, right: BIG, bottom: BIG },
            geometricMask: ManuallyDrop::new(mask),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity,
            opacityBrush: ManuallyDrop::new(brush),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.ctx.PushLayer(&p, None::<&ID2D1Layer>);
            ManuallyDrop::drop(&mut p.geometricMask);
            ManuallyDrop::drop(&mut p.opacityBrush);
        }
        f(self);
        unsafe { self.ctx.PopLayer() };
    }
    /// Escala alrededor de `origin` y luego desplaza. Se acumula con las de fuera.
    pub fn transform(&self, scale: f32, origin: Pt, dx: f32, dy: f32, f: impl FnOnce(&Canvas)) {
        let outer = self.xf.get();
        let m = Matrix3x2::scale_around(scale, scale, v(origin)) * Matrix3x2::translation(dx, dy) * outer;
        self.set_xf(m);
        f(self);
        self.set_xf(outer);
    }
    fn set_xf(&self, m: Matrix3x2) {
        self.xf.set(m);
        unsafe { self.ctx.SetTransform(&m) };
    }
    /// Sin escala y movido un número entero de píxeles físicos: se puede ajustar a la rejilla.
    fn on_grid(&self) -> bool {
        let m = self.xf.get();
        let whole = |n: f32| (n * self.scale - (n * self.scale).round()).abs() < 0.02;
        m.m11 == 1.0 && whole(m.m31) && whole(m.m32)
    }

    // --- Texto, imágenes, iconos ---

    /// Texto dentro de `r`: centrado en vertical (o arriba con `top`), un renglón salvo que `lines` diga otra cosa.
    pub fn text(&self, s: &str, r: Rect, t: &Text) {
        if s.is_empty() || r.w <= 0.0 || t.color.a <= 0.0 {
            return;
        }
        let Ok(l) = self.shared.fonts.layout(s, r.w, t) else { return };
        let y = if t.top { r.y } else { r.y + (r.h - l.height) / 2.0 };
        // En movimiento, sin ajustar a la rejilla: si no, la letra avanza a saltos.
        let mut o = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        if !self.on_grid() {
            o |= D2D1_DRAW_TEXT_OPTIONS_NO_SNAP;
        }
        unsafe { <&ID2D1RenderTarget>::from(self.ctx).DrawTextLayout(v((r.x, y)), &l.layout, self.solid(t.color), o) }
    }
    /// Ancho y alto que ocupa el texto con ese máximo de ancho (`f32::INFINITY` = sin límite).
    /// El ancho va redondeado hacia arriba al píxel: sirve tal cual como ancho del rectángulo de `text`.
    pub fn measure(&self, s: &str, max_w: f32, t: &Text) -> (f32, f32) {
        let t = Text { align: Default::default(), ..*t };
        self.shared.fonts.layout(s, max_w, &t).map_or((0.0, 0.0), |l| (((l.width * self.scale).ceil() / self.scale).min(max_w), l.height))
    }

    /// Texto entero, en los renglones que haga falta y sin recortar, del que se puede saber dónde cae cada letra. No pasa
    /// por la caché: es para lo que se está editando.
    pub fn page(&self, s: &str, w: f32, t: &Text) -> Option<Page> {
        self.shared.fonts.page(s, w, t).ok()
    }
    pub fn draw_page(&self, p: &Page, at: Pt, c: Color) {
        let mut o = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        if !self.on_grid() {
            o |= D2D1_DRAW_TEXT_OPTIONS_NO_SNAP;
        }
        unsafe { <&ID2D1RenderTarget>::from(self.ctx).DrawTextLayout(v(at), p.layout(), self.solid(c), o) }
    }

    /// Imagen que cubre `r` (recorta lo que sobra, sin deformar). Para verla entera: `r.contain(ancho, alto)`.
    pub fn image(&self, p: &Arc<Pixels>, r: Rect, radius: f32) {
        if r.w <= 0.0 || r.h <= 0.0 || p.width == 0 || p.height == 0 {
            return;
        }
        let k = (r.w / p.width as f32).max(r.h / p.height as f32);
        let zoom = k * self.scale * self.xf.get().m11.abs().max(0.01);
        let need = ((p.width as f32 * zoom).ceil() as u32, (p.height as f32 * zoom).ceil() as u32);
        let Ok(b) = self.bitmap(p, need) else { return };
        let k = (r.w / b.w as f32).max(r.h / b.h as f32);
        let (cx, cy) = r.center();
        unsafe {
            b.brush.SetTransform(&(Matrix3x2::scale(k, k) * Matrix3x2::translation(cx - b.w as f32 * k / 2.0, cy - b.h as f32 * k / 2.0)));
            self.ctx.FillRoundedRectangle(&rounded(r, radius), &b.brush);
        }
    }
    fn bitmap(&self, p: &Arc<Pixels>, need: (u32, u32)) -> Result<Rc<Bitmap>> {
        let key = Arc::as_ptr(p) as usize;
        if let Some(b) = self.dev.bitmaps.borrow_mut().get(&key) {
            if !b.reduced || (b.w >= need.0 && b.h >= need.1) {
                return Ok(b);
            }
        }
        if p.data.len() < p.width as usize * p.height as usize * 4 {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        // Una captura 4K vista en 60 px: reducirla una vez aquí se ve mejor y ocupa cientos de veces menos.
        let max = unsafe { self.ctx.GetMaximumBitmapSize() };
        let (mut small, mut w, mut h) = (None::<Vec<u8>>, p.width, p.height);
        while (w / 2 >= need.0.max(1) && h / 2 >= need.1.max(1)) || w > max || h > max {
            let r = halve(small.as_deref().unwrap_or(&p.data), w, h);
            (small, w, h) = (Some(r.0), r.1, r.2);
        }
        let data = small.as_deref().unwrap_or(&p.data);
        let brush = unsafe {
            let bmp = self.ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(data.as_ptr().cast()), w * 4, &bitmap_props(D2D1_BITMAP_OPTIONS_NONE))?;
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
            self.ctx.CreateBitmapBrush(&bmp, Some(&props), None)?
        };
        let b = Rc::new(Bitmap { source: Arc::downgrade(p), brush, w, h, reduced: small.is_some() });
        let mut cache = self.dev.bitmaps.borrow_mut();
        cache.retain(|_, b| b.source.strong_count() > 0);
        cache.put(key, b.clone(), w as usize * h as usize * 4);
        Ok(b)
    }

    /// Icono centrado en `r`, al mayor tamaño cuadrado que quepa. A 24 px el trazo mide 1.6.
    pub fn icon(&self, i: Icon, r: Rect, c: Color) {
        let side = r.w.min(r.h);
        if side <= 0.0 || c.a <= 0.0 {
            return;
        }
        let Some((stroke, fill)) = self.icon_geometry(i) else { return };
        let k = side / 24.0;
        // Que en tamaños chicos el trazo no se deslave.
        let width = 1.6f32.max(1.2 / (k * self.scale));
        let (mut cx, mut cy) = r.center();
        if self.on_grid() {
            // El eje del dibujo cae en el centro de un píxel si el trazo mide un número impar de ellos, o en la unión
            // si es par: las rectas centrales salen nítidas en vez de repartidas en dos grises.
            let half = if (width * k * self.scale - 0.1).round() as u32 % 2 == 1 { 0.5 } else { 0.0 };
            let grid = |n: f32| ((n * self.scale - half).round() + half) / self.scale;
            (cx, cy) = (grid(cx), grid(cy));
        }
        let (x, y) = (cx - side / 2.0, cy - side / 2.0);
        let outer = self.xf.get();
        self.set_xf(Matrix3x2::scale(k, k) * Matrix3x2::translation(x, y) * outer);
        unsafe {
            if let Some(g) = fill {
                self.ctx.FillGeometry(&g, self.solid(c), None::<&ID2D1Brush>);
            }
            if let Some(g) = stroke {
                self.ctx.DrawGeometry(&g, self.solid(c), width, &self.shared.round);
            }
        }
        self.set_xf(outer);
    }
    fn icon_geometry(&self, i: Icon) -> Option<IconShapes> {
        if let Some(g) = self.shared.icons.borrow().get(&i) {
            return Some(g.clone());
        }
        let make = |d: &str| {
            if d.is_empty() {
                return Some(None);
            }
            unsafe { self.shared.geometry(&parse(d)?) }.ok().map(Some)
        };
        let d = i.data();
        let g = (make(d.s)?, make(d.f)?);
        self.shared.icons.borrow_mut().insert(i, g.clone());
        Some(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mitades() {
        let src: Vec<u8> = (0..3 * 2).flat_map(|i| [i * 10, 0, 0, 255]).collect();
        let (d, w, h) = halve(&src, 3, 2);
        assert_eq!((w, h, d.len()), (1, 1, 4));
        assert_eq!(d, vec![20, 0, 0, 255]); // (0 + 10 + 30 + 40) / 4
        assert_eq!(halve(&[7, 7, 7, 7], 1, 1), (vec![7, 7, 7, 7], 1, 1));
    }
    #[test]
    fn linea_de_degradado() {
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        let (a, b) = gradient_line(r, 0.0);
        assert!((a.0).abs() < 1e-3 && (b.0 - 100.0).abs() < 1e-3 && (a.1 - 20.0).abs() < 1e-3);
        let (a, b) = gradient_line(r, 90.0);
        assert!((a.1).abs() < 1e-3 && (b.1 - 40.0).abs() < 1e-3);
    }
}
