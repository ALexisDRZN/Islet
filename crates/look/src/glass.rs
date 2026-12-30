//! Vidrio: lo que hay detrás de la isla, desenfocado, y en su variante líquida doblado en el borde.
//!
//! Lo compone Windows (`CreateHostBackdropBrush`), no Islet: no se toma ninguna captura, así que no hay imagen que
//! guardar ni enviar, la isla sigue saliendo en las capturas del usuario y solo se rehace cuando la pantalla cambia.
//! El desenfoque lo pone el propio sistema y no se puede quitar: por eso la refracción es suave.
//!
//! Va en la misma ventana que dibuja la isla, por debajo de lo dibujado: Windows admite dos árboles por ventana y
//! `WindowTarget` usa el de arriba.
use crate::{effect::{self, Fixed}, theme::Palette};
use islet_core::Spring;
use islet_gfx::{Canvas, Color, Island, Rect};
use std::sync::{Arc, Mutex, PoisonError};
use windows::core::{h, implement_decl, Interface, Ref, Result, BOOL, HSTRING};
use windows::Foundation::{Collections::{IIterable, IVectorView}, Numerics::{Matrix3x2, Vector2, Vector3}};
use windows::Graphics::{Effects::{IGraphicsEffect, IGraphicsEffectSource}, IGeometrySource2D, IGeometrySource2D_Impl};
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::Win32::Foundation::{E_NOTIMPL, HWND};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::WinRT::{Composition::ICompositorDesktopInterop, CreateDispatcherQueueController, DispatcherQueueOptions, Graphics::Direct2D::{IGeometrySource2DInterop, IGeometrySource2DInterop_Impl}, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT};
use windows::UI::Composition::{Desktop::DesktopWindowTarget, *};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Material {
    /// Fondo opaco.
    #[default]
    Solid,
    /// Vidrio esmerilado.
    Frost,
    /// Esmerilado, con el borde que dobla lo de atrás como una lente.
    Liquid,
}
impl Material {
    pub const ALL: [Self; 3] = [Self::Solid, Self::Frost, Self::Liquid];
    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Sólido",
            Self::Frost => "Esmerilado",
            Self::Liquid => "Líquido",
        }
    }
}

/// Escalones del borde líquido: cada uno desplaza un poco menos que el de fuera.
const RINGS: usize = 7;
/// Ancho del borde que dobla y cuánto desplaza en la orilla, en píxeles lógicos.
const RIM: f32 = 24.0;
const PUSH: f32 = 40.0;
const VIVID: f32 = 1.45;

/// Ancho del borde y empuje para una isla de alto `h`: en una baja se encogen juntos.
fn rim(h: f32) -> (f32, f32) {
    let rim = RIM.min(h * 0.4);
    (rim, PUSH * rim / RIM)
}
/// Cuánto agranda el escalón `k` en un eje cuya mitad mide `half`: en la orilla se ve lo que está `push` más adentro.
fn bend(k: usize, half: f32, push: f32) -> f32 {
    let t = 1.0 - (k as f32 + 0.5) / RINGS as f32;
    // En una isla baja no debe pasar del centro.
    1.0 / (1.0 - (push * t * t / half.max(1.0)).min(0.6))
}

struct Outline(Fixed<ID2D1Geometry>);
implement_decl! { impl Outline as Outline_Impl: [IGeometrySource2D, IGeometrySource2DInterop] }
impl IGeometrySource2D_Impl for Outline_Impl {}
impl IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0 .0.clone())
    }
    fn TryGetGeometryUsingFactory(&self, _: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

struct Ring {
    visual: Visual,
    hole: CompositionRoundedRectangleGeometry,
    lens: Option<CompositionPropertySet>,
}
/// El vidrio de una silueta.
struct Pane {
    root: ContainerVisual,
    outline: CompositionPathGeometry,
    rings: Vec<Ring>,
    drawn: Option<(Island, f32)>,
    /// La silueta anterior.
    last: Option<Island>,
}

/// Cuántos cuadros tarda el vidrio en alcanzar en pantalla a lo dibujado.
const LATE: f32 = 2.0;
/// La silueta que le toca al vidrio, y si ya es la definitiva. Como llega tarde, al encogerse la isla asomaría por
/// fuera: se le da la parte que seguirá cubierta cuando llegue.
fn inside(now: Island, before: Option<Island>) -> (Island, bool) {
    let (n, Some(b)) = (now.rect, before.map(|b| b.rect)) else { return (now, true) };
    let step = [n.x - b.x, n.y - b.y, n.right() - b.right(), n.bottom() - b.bottom()];
    if step.iter().all(|d| d.abs() < 0.25) {
        return (now, true);
    }
    let [l, t, r, d] = step.map(|d| d * LATE);
    let (x, y) = (n.x + l.max(0.0), n.y + t.max(0.0));
    let q = Rect::new(x, y, n.right() + r.min(0.0) - x, n.bottom() + d.min(0.0) - y);
    // Un salto de golpe no se puede adelantar.
    (if q.w > n.w / 2.0 && q.h > n.h / 2.0 { Island { rect: q, ..now } } else { now }, false)
}

/// Un solo hilo: el de la ventana, que además debe atender mensajes (con ellos salen los cambios).
pub struct Glass {
    // El orden importa: la cola se suelta al final.
    target: DesktopWindowTarget,
    root: ContainerVisual,
    panes: Vec<Pane>,
    material: Material,
    amount: f32,
    settled: bool,
    compositor: Compositor,
    d2d: ID2D1Factory,
    _queue: Option<DispatcherQueueController>,
}

impl Glass {
    /// `hwnd`: la ventana en la que dibuja `WindowTarget`. Nace apagado.
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let queue = match DispatcherQueue::GetForCurrentThread() {
                Ok(_) => None,
                Err(_) => Some(CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE })?),
            };
            // Falla en Windows 10, donde no hace falta pedirlo.
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of::<BOOL>() as u32);
            let compositor = Compositor::new()?;
            let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
            let root = compositor.CreateContainerVisual()?;
            root.SetIsVisible(false)?;
            target.SetRoot(&root)?;
            let d2d = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            Ok(Self { target, root, panes: Vec::new(), material: Material::Solid, amount: 0.0, settled: true, compositor, d2d, _queue: queue })
        }
    }
    /// Llamar tras cada cuadro con las siluetas dibujadas, en píxeles lógicos. `amount`: 0 apagado (no cuesta nada),
    /// 1 encendido. Si no cambió nada, no hace nada.
    pub fn update(&mut self, shapes: &[Island], scale: f32, material: Material, amount: f32) -> Result<()> {
        let amount = if material == Material::Solid || shapes.is_empty() { 0.0 } else { amount.clamp(0.0, 1.0) };
        if amount != self.amount {
            if (amount > 0.0) != (self.amount > 0.0) {
                self.root.SetIsVisible(amount > 0.0)?;
            }
            self.root.SetOpacity(amount)?;
            self.amount = amount;
        }
        self.settled = true;
        if amount == 0.0 {
            self.panes.iter_mut().for_each(|p| p.last = None);
            return Ok(());
        }
        if material != self.material {
            self.root.Children()?.RemoveAll()?;
            self.panes.clear();
            self.material = material;
        }
        while self.panes.len() < shapes.len() {
            let p = self.pane()?;
            self.root.Children()?.InsertAtTop(&p.root)?;
            self.panes.push(p);
        }
        for (n, p) in self.panes.iter_mut().enumerate() {
            let new = shapes.get(n).map(|i| {
                let (seen, same) = inside(*i, p.last);
                self.settled &= same;
                (seen, scale)
            });
            p.last = shapes.get(n).copied();
            if new == p.drawn {
                continue;
            }
            p.root.SetIsVisible(new.is_some())?;
            if let Some((i, scale)) = new {
                p.fit(&self.d2d, &i, scale)?;
            }
            p.drawn = new;
        }
        Ok(())
    }
    pub fn is_on(&self) -> bool {
        self.amount > 0.0
    }
    /// `false`: el vidrio aún no tiene la silueta definitiva y falta otro `update`, aunque ya no se mueva nada.
    pub fn settled(&self) -> bool {
        self.settled
    }
    fn pane(&self) -> Result<Pane> {
        let c = &self.compositor;
        let root = c.CreateContainerVisual()?;
        let outline = c.CreatePathGeometry()?;
        root.SetClip(&c.CreateGeometricClipWithGeometry(&outline)?)?;
        root.SetBorderMode(CompositionBorderMode::Soft)?;
        let input = || CompositionEffectSourceParameter::Create(h!("fondo"))?.cast::<IGraphicsEffectSource>();
        let factory = |fx: IGraphicsEffectSource, live: Vec<HSTRING>| {
            let live: IVectorView<HSTRING> = live.into();
            c.CreateEffectFactoryWithProperties(&fx.cast::<IGraphicsEffect>()?, &live.cast::<IIterable<HSTRING>>()?)
        };
        let mut rings: Vec<(Visual, Option<CompositionPropertySet>)> = Vec::new();
        if self.material == Material::Liquid {
            let lens = factory(effect::saturation(effect::affine("lente", input()?), VIVID), vec![h!("lente.TransformMatrix").clone()])?;
            for _ in 0..RINGS {
                // Al fondo de otra ventana no se le puede aplicar una transformación; a una capa que lo contiene, sí.
                let back = c.CreateSpriteVisual()?;
                back.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
                back.SetBrush(&c.CreateHostBackdropBrush()?)?;
                let layer = c.CreateLayerVisual()?;
                layer.Children()?.InsertAtTop(&back)?;
                let brush = lens.CreateBrush()?;
                layer.SetEffect(&brush)?;
                rings.push((layer.cast()?, Some(brush.Properties()?)));
            }
        }
        let flat = c.CreateSpriteVisual()?;
        let brush = factory(effect::saturation(input()?, VIVID), Vec::new())?.CreateBrush()?;
        brush.SetSourceParameter(h!("fondo"), &c.CreateHostBackdropBrush()?)?;
        flat.SetBrush(&brush)?;
        rings.push((flat.cast()?, None));
        let rings = rings.into_iter().enumerate().map(|(k, (visual, lens))| {
            let hole = c.CreateRoundedRectangleGeometry()?;
            // Al de más afuera ya lo recorta la silueta.
            if k > 0 {
                visual.SetClip(&c.CreateGeometricClipWithGeometry(&hole)?)?;
                visual.SetBorderMode(CompositionBorderMode::Soft)?;
            }
            root.Children()?.InsertAtTop(&visual)?;
            Ok(Ring { visual, hole, lens })
        });
        Ok(Pane { root: root.clone(), outline, rings: rings.collect::<Result<_>>()?, drawn: None, last: None })
    }
}
impl Drop for Glass {
    fn drop(&mut self) {
        let _ = self.target.Close();
    }
}

impl Pane {
    fn fit(&self, d2d: &ID2D1Factory, i: &Island, scale: f32) -> Result<()> {
        let b = i.bounds();
        let (ox, oy) = ((b.x * scale).floor(), (b.y * scale).floor());
        let v = |x: f32, y: f32| Vector2 { x, y };
        let size = v((b.right() * scale).ceil() - ox, (b.bottom() * scale).ceil() - oy);
        self.root.SetOffset(Vector3 { x: ox, y: oy, z: 0.0 })?;
        self.root.SetSize(size)?;
        let points: Vec<Vector2> = i.polygon().iter().map(|p| v(p.0 * scale - ox, p.1 * scale - oy)).collect();
        let Some((first, rest)) = points.split_first() else { return Ok(()) };
        let g: ID2D1Geometry = unsafe {
            let g = d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            s.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
            s.AddLines(rest);
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            g.cast()?
        };
        self.outline.SetPath(&CompositionPath::Create(&IGeometrySource2D::from(Outline(Fixed(g))))?)?;
        let (x, y, w, h) = (i.rect.x * scale - ox, i.rect.y * scale - oy, i.rect.w * scale, i.rect.h * scale);
        let (rim, push) = rim(i.rect.h);
        let (rim, push) = (rim * scale, push * scale);
        for (k, r) in self.rings.iter().enumerate() {
            r.visual.SetSize(size)?;
            let d = rim * k as f32 / RINGS as f32;
            if k > 0 {
                let radius = (i.r_bottom * scale - d).max(0.0);
                r.hole.SetOffset(v(x + d, y + d))?;
                r.hole.SetSize(v((w - 2.0 * d).max(0.0), (h - 2.0 * d).max(0.0)))?;
                r.hole.SetCornerRadius(v(radius, radius))?;
            }
            if let Some(p) = &r.lens {
                let (sx, sy) = (bend(k, w / 2.0, push), bend(k, h / 2.0, push));
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                p.InsertMatrix3x2(h!("lente.TransformMatrix"), Matrix3x2 { m11: sx, m12: 0.0, m21: 0.0, m22: sy, m31: cx * (1.0 - sx), m32: cy * (1.0 - sy) })?;
            }
        }
        Ok(())
    }
}

/// El cuerpo de la isla sobre el vidrio: el tinte que garantiza el texto y, en el líquido, el brillo del canto.
/// Con `amount` 0 es el fondo opaco de siempre. Debajo no debe quedar sombra: oscurecería lo que se ve a través.
pub fn paint(c: &Canvas, i: &Island, p: &Palette, material: Material, amount: f32) {
    let a = 1.0 - (1.0 - p.density) * amount;
    c.island_gradient(i, p.bg.alpha(a), p.bg2.alpha(a), 90.0);
    if material != Material::Liquid || amount <= 0.0 || p.density >= 1.0 {
        return;
    }
    let (b, shine) = (i.bounds(), |a: f32| Color::WHITE.alpha(a * amount));
    c.clip_fade(b, b.h, 0.0, 1.0, |c| {
        c.island_stroke(i, 3.5, shine(0.09));
        c.island_stroke(i, 1.4, shine(0.55));
    });
    c.clip_fade(b, b.h, 1.0, 0.0, |c| c.island_stroke(i, 1.4, shine(0.24)));
}

/// Por qué no hay vidrio aunque el usuario lo haya elegido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// "Efectos de transparencia" apagado en Windows.
    Transparency,
    /// Ahorro de batería, o batería baja sin cargador.
    Battery,
    /// Windows no dejó crearlo.
    Unsupported,
}
impl Blocked {
    pub fn text(self) -> &'static str {
        match self {
            Self::Transparency => "Windows tiene apagados los efectos de transparencia",
            Self::Battery => "En pausa para ahorrar batería",
            Self::Unsupported => "Esta versión de Windows no permite el vidrio",
        }
    }
}
const LOW_BATTERY: i32 = 20;

fn verdict(transparency: bool, saver: bool, unplugged: bool, percent: i32) -> Option<Blocked> {
    match () {
        _ if !transparency => Some(Blocked::Transparency),
        _ if saver || (unplugged && percent <= LOW_BATTERY) => Some(Blocked::Battery),
        _ => None,
    }
}

/// Vigila si Windows permite el vidrio. Todo por avisos del sistema, sin sondear.
pub struct Permit {
    settings: windows::UI::ViewManagement::UISettings,
    effects: i64,
    saver: Option<i64>,
    charge: Option<i64>,
    supply: Option<i64>,
}
impl Permit {
    /// `changed` llega desde otro hilo, solo cuando la respuesta cambia, y una vez al empezar.
    pub fn start(changed: impl Fn(Option<Blocked>) + Send + Sync + 'static) -> Result<Self> {
        use windows::System::Power::PowerManager;
        use windows::UI::ViewManagement::UISettings;
        let settings = UISettings::new()?;
        let last = Mutex::new(None);
        let agile = settings.clone();
        let look: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let now = Self::read(&agile);
            let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.replace(now) != Some(now) {
                changed(now);
            }
        });
        look();
        let f = look.clone();
        let effects = settings.AdvancedEffectsEnabledChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            f();
            Ok(())
        }))?;
        let on = |look: &Arc<dyn Fn() + Send + Sync>| {
            let f = look.clone();
            windows::Foundation::EventHandler::<windows::core::IInspectable>::new(move |_, _| {
                f();
                Ok(())
            })
        };
        // Sin batería alguno puede no existir: entonces no hay nada que vigilar.
        Ok(Self {
            effects,
            saver: PowerManager::EnergySaverStatusChanged(&on(&look)).ok(),
            charge: PowerManager::RemainingChargePercentChanged(&on(&look)).ok(),
            supply: PowerManager::PowerSupplyStatusChanged(&on(&look)).ok(),
            settings,
        })
    }
    pub fn now(&self) -> Option<Blocked> {
        Self::read(&self.settings)
    }
    fn read(s: &windows::UI::ViewManagement::UISettings) -> Option<Blocked> {
        use windows::System::Power::*;
        verdict(
            s.AdvancedEffectsEnabled().unwrap_or(true),
            PowerManager::EnergySaverStatus().is_ok_and(|e| e == EnergySaverStatus::On),
            PowerManager::PowerSupplyStatus().is_ok_and(|p| p != PowerSupplyStatus::Adequate),
            PowerManager::RemainingChargePercent().unwrap_or(100),
        )
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        use windows::System::Power::PowerManager;
        let _ = self.settings.RemoveAdvancedEffectsEnabledChanged(self.effects);
        self.saver.map(PowerManager::RemoveEnergySaverStatusChanged);
        self.charge.map(PowerManager::RemoveRemainingChargePercentChanged);
        self.supply.map(PowerManager::RemovePowerSupplyStatusChanged);
    }
}

/// Cuánto vidrio se ve ahora. Se apaga solo cuando la isla lleva un rato quieta: mientras está encendido, Windows
/// rehace el desenfoque en cada cuadro que cambia algo en la pantalla.
#[derive(Clone, Debug)]
pub struct Presence {
    level: Spring,
    idle: f32,
}
impl Default for Presence {
    fn default() -> Self {
        Self { level: Spring::new(0.0, 0.35, 1.0), idle: LINGER }
    }
}
/// Segundos que aguanta tras el último movimiento.
const LINGER: f32 = 4.0;
impl Presence {
    /// `busy`: abierta, con el puntero encima o moviéndose. `allowed`: elegido por el usuario y sin `Blocked`.
    /// `dt`: tiempo real desde la llamada anterior.
    pub fn step(&mut self, dt: f32, busy: bool, allowed: bool, instant: bool) {
        self.idle = if busy { 0.0 } else { self.idle + dt };
        self.level.to((allowed && self.idle < LINGER) as u32 as f32);
        if instant {
            self.level.snap(self.level.target);
        }
        self.level.step(dt);
    }
    pub fn amount(&self) -> f32 {
        self.level.value.clamp(0.0, 1.0)
    }
    pub fn moving(&self) -> bool {
        !self.level.at_rest()
    }
    /// Cuándo hay que volver a llamar a `step`; `None`: no hace falta hasta que algo cambie.
    pub fn next(&self) -> Option<std::time::Duration> {
        if self.moving() {
            return Some(std::time::Duration::from_millis(16));
        }
        (self.level.target > 0.0 && self.idle > 0.0).then(|| std::time::Duration::from_secs_f32((LINGER - self.idle).max(0.001)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permisos() {
        assert_eq!(verdict(true, false, false, 100), None);
        assert_eq!(verdict(true, false, true, 21), None);
        assert_eq!(verdict(true, false, true, 20), Some(Blocked::Battery));
        assert_eq!(verdict(true, false, false, 5), None, "cargando no importa");
        assert_eq!(verdict(true, true, false, 90), Some(Blocked::Battery));
        assert_eq!(verdict(false, true, true, 5), Some(Blocked::Transparency));
    }
    #[test]
    fn la_lente_se_apaga_hacia_dentro() {
        for half in [18.0, 160.0, 280.0] {
            let s: Vec<f32> = (0..RINGS).map(|k| bend(k, half, rim(half * 2.0).1)).collect();
            assert!(s.windows(2).all(|w| w[1] <= w[0]) && s.iter().all(|k| (1.0..2.51).contains(k)), "{s:?}");
            assert!(s[RINGS - 1] < 1.02, "sin escalón al llegar al centro");
        }
    }
    #[test]
    fn el_vidrio_nunca_asoma() {
        let i = |w: f32| Island::new(Rect::new(300.0 - w / 2.0, 10.0, w, 40.0), 20.0, 20.0, 0.0);
        assert_eq!(inside(i(200.0), None), (i(200.0), true));
        assert_eq!(inside(i(260.0), Some(i(230.0))), (i(260.0), false), "al abrirse ya llega por dentro");
        assert_eq!(inside(i(200.0), Some(i(220.0))), (i(160.0), false), "al cerrarse se adelanta");
        assert_eq!(inside(i(200.0), Some(i(200.2))), (i(200.0), true), "al llegar queda exacto");
        assert_eq!(inside(i(200.0), Some(i(600.0))), (i(200.0), false), "sin animaciones, de golpe");
    }
    #[test]
    fn se_apaga_con_la_isla_quieta() {
        let mut p = Presence::default();
        assert!(p.next().is_none() && p.amount() == 0.0);
        for _ in 0..90 {
            p.step(1.0 / 60.0, true, true, false);
        }
        assert_eq!(p.amount(), 1.0);
        assert!(p.next().is_none(), "abierta y quieta no pide cuadros");
        p.step(0.1, false, true, false);
        assert!(p.next().unwrap().as_secs_f32() > 3.0);
        p.step(LINGER, false, true, false);
        for _ in 0..90 {
            p.step(1.0 / 60.0, false, true, false);
        }
        assert!(p.amount() == 0.0 && p.next().is_none());
        p.step(0.0, true, false, true);
        assert_eq!(p.amount(), 0.0, "sin permiso no aparece");
    }
}
