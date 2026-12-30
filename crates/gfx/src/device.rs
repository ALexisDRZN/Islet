//! Dispositivos, ventana de composición y volcado a imagen.
use crate::{cache::Cache, canvas::{Bitmap, Canvas}, icons::Icon, path::Seg, text::Fonts};
use islet_core::Pixels;
use std::{cell::{Cell, RefCell}, collections::HashMap, path::Path, rc::Rc};
use windows::core::{Interface, Result, HRESULT, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Direct2D::Common::*, Direct2D::*, Direct3D::*, Direct3D11::*, DirectComposition::*, Dxgi::Common::*, Dxgi::*, Imaging::*};
use windows::Win32::System::Com::*;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};

/// Lo que se pierde si el controlador de video se reinicia.
pub(crate) struct Device {
    d3d: ID3D11Device,
    dxgi: IDXGIDevice1,
    d2d: ID2D1Device,
    ctx: ID2D1DeviceContext,
    dcomp: IDCompositionDevice,
    /// Contextos auxiliares para grabar listas (sombras y desenfoques) mientras el principal dibuja.
    pool: RefCell<Vec<ID2D1DeviceContext>>,
    pub brush: ID2D1SolidColorBrush,
    pub shadow: ID2D1Effect,
    pub blur: ID2D1Effect,
    pub bitmaps: RefCell<Cache<usize, Rc<Bitmap>>>,
    pub stops: RefCell<Cache<[u32; 8], ID2D1GradientStopCollection>>,
    warp: bool,
}

/// Lo que se traza y lo que se rellena.
pub(crate) type IconShapes = (Option<ID2D1Geometry>, Option<ID2D1Geometry>);

/// Lo que sobrevive a la pérdida del dispositivo.
pub(crate) struct Shared {
    factory: ID2D1Factory1,
    pub round: ID2D1StrokeStyle,
    pub fonts: Fonts,
    pub islands: RefCell<Cache<[u32; 8], ID2D1Geometry>>,
    pub icons: RefCell<HashMap<Icon, IconShapes>>,
    device: RefCell<Option<Rc<Device>>>,
    force_warp: bool,
    drawing: Cell<bool>,
    /// Solo para pruebas: el próximo cuadro finge que el dispositivo se perdió.
    fake_loss: Cell<bool>,
}

/// Punto de entrada. Barato de clonar; todos los clones comparten dispositivo y cachés. Un solo hilo.
#[derive(Clone)]
pub struct Gfx(Rc<Shared>);

pub(crate) fn is_lost(c: HRESULT) -> bool {
    [D2DERR_RECREATE_TARGET, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR].contains(&c)
}

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
/// Copias de imágenes en la tarjeta de video.
const BITMAP_BUDGET: usize = 64 << 20;

pub(crate) fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, ..Default::default() }
}

impl Device {
    unsafe fn new(factory: &ID2D1Factory1, force_warp: bool) -> Result<Self> {
        let make = |kind| -> Result<ID3D11Device> {
            let mut d = None;
            // Sin hilos propios del controlador: unos 20 MB menos y menos CPU por cuadro; aquí no hacen falta.
            D3D11CreateDevice(None::<&IDXGIAdapter>, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, None, D3D11_SDK_VERSION, Some(&mut d), None, None)?;
            d.ok_or_else(|| windows::core::Error::from(E_FAIL))
        };
        let (d3d, warp): (ID3D11Device, bool) = match if force_warp { Err(E_FAIL.into()) } else { make(D3D_DRIVER_TYPE_HARDWARE) } {
            Ok(d) => (d, false),
            Err(_) => (make(D3D_DRIVER_TYPE_WARP)?, true),
        };
        let dxgi: IDXGIDevice1 = d3d.cast()?;
        dxgi.SetMaximumFrameLatency(1)?;
        let d2d = factory.CreateDevice(&dxgi)?;
        let ctx = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        Ok(Self {
            dcomp: DCompositionCreateDevice(&dxgi)?,
            brush: ctx.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
            shadow: ctx.CreateEffect(&CLSID_D2D1Shadow)?,
            blur: ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?,
            pool: RefCell::default(),
            bitmaps: RefCell::new(Cache::new(BITMAP_BUDGET)),
            stops: RefCell::new(Cache::new(32)),
            d3d,
            dxgi,
            d2d,
            ctx,
            warp,
        })
    }
    /// Graba lo que dibuje `f` en una lista reutilizable como entrada de un efecto.
    pub unsafe fn record(&self, shared: &Shared, scale: f32, size: (f32, f32), f: impl FnOnce(&Canvas)) -> Result<ID2D1CommandList> {
        let free = self.pool.borrow_mut().pop();
        let ctx = match free {
            Some(c) => c,
            None => self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?,
        };
        let list = ctx.CreateCommandList()?;
        ctx.SetTarget(&list);
        let r = self.paint(shared, &ctx, scale, size, true, f);
        ctx.SetTarget(None::<&ID2D1Image>);
        self.pool.borrow_mut().push(ctx);
        r?;
        list.Close()?;
        Ok(list)
    }
    unsafe fn paint(&self, shared: &Shared, ctx: &ID2D1DeviceContext, scale: f32, size: (f32, f32), recording: bool, f: impl FnOnce(&Canvas)) -> Result<()> {
        ctx.SetDpi(96.0 * scale, 96.0 * scale);
        ctx.SetTransform(&Matrix3x2::identity());
        // ClearType necesita fondo opaco; sobre transparencia, escala de grises.
        ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        ctx.SetTextRenderingParams(shared.fonts.params.as_ref());
        ctx.BeginDraw();
        if !recording {
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
        }
        f(&Canvas::new(shared, self, ctx, scale, size, recording));
        ctx.EndDraw(None, None)
    }
}

impl Shared {
    fn device(&self) -> Result<Rc<Device>> {
        let mut slot = self.device.borrow_mut();
        if let Some(d) = slot.as_ref() {
            if unsafe { d.d3d.GetDeviceRemovedReason() }.is_ok() && !self.fake_loss.take() {
                return Ok(d.clone());
            }
            *slot = None;
        }
        let d = Rc::new(unsafe { Device::new(&self.factory, self.force_warp)? });
        *slot = Some(d.clone());
        Ok(d)
    }
    fn forget(&self, lost: &Rc<Device>) {
        let mut slot = self.device.borrow_mut();
        if slot.as_ref().is_some_and(|d| Rc::ptr_eq(d, lost)) {
            *slot = None;
        }
    }
    pub unsafe fn geometry(&self, segs: &[Seg]) -> Result<ID2D1Geometry> {
        let v = |p: (f32, f32)| Vector2 { x: p.0, y: p.1 };
        let g = self.factory.CreatePathGeometry()?;
        let s = g.Open()?;
        s.SetFillMode(D2D1_FILL_MODE_WINDING);
        let mut open = false;
        for seg in segs {
            match *seg {
                Seg::Move(p) => {
                    if open {
                        s.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    s.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                Seg::Line(p) if open => s.AddLine(v(p)),
                Seg::Cubic(a, b, c) if open => s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a), point2: v(b), point3: v(c) }),
                Seg::Close if open => {
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false;
                }
                _ => {}
            }
        }
        if open {
            s.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        s.Close()?;
        g.cast()
    }
    pub unsafe fn round_geometry(&self, r: &D2D1_ROUNDED_RECT) -> Result<ID2D1Geometry> {
        self.factory.CreateRoundedRectangleGeometry(r)?.cast()
    }
    /// D2D no admite dos `BeginDraw` a la vez en el mismo contexto.
    fn enter(&self) -> Result<Busy<'_>> {
        if self.drawing.replace(true) {
            return Err(windows::core::Error::new(E_ILLEGAL_METHOD_CALL, "ya se está dibujando"));
        }
        Ok(Busy(&self.drawing))
    }
}
struct Busy<'a>(&'a Cell<bool>);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl Gfx {
    /// Tarjeta de video y, si no se puede, WARP (dibujo por procesador).
    pub fn new() -> Result<Self> {
        Self::create(false)
    }
    /// Siempre por procesador: pruebas e imágenes idénticas en cualquier PC.
    pub fn new_warp() -> Result<Self> {
        Self::create(true)
    }
    fn create(force_warp: bool) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let round = <&ID2D1Factory>::from(&factory).CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, dashStyle: D2D1_DASH_STYLE_SOLID, dashOffset: 0.0 },
                None,
            )?;
            let s = Shared {
                factory,
                round,
                fonts: Fonts::new()?,
                islands: RefCell::new(Cache::new(24)),
                icons: RefCell::default(),
                device: RefCell::default(),
                force_warp,
                drawing: Cell::new(false),
                fake_loss: Cell::new(false),
            };
            s.device()?;
            Ok(Self(Rc::new(s)))
        }
    }
    /// ¿Dibuja por procesador?
    pub fn is_software(&self) -> bool {
        self.0.device.borrow().as_ref().is_some_and(|d| d.warp)
    }
    /// Suelta memoria: letra maquetada (incluye textos ya mostrados), imágenes y búferes. Llamar al quedar en reposo
    /// largo rato o al vaciar el portapapeles. El siguiente cuadro lo rehace todo.
    pub fn trim(&self) {
        if self.0.drawing.get() {
            return;
        }
        self.0.fonts.clear();
        self.0.islands.borrow_mut().clear();
        if let Some(d) = self.0.device.borrow().as_ref() {
            d.bitmaps.borrow_mut().clear();
            d.pool.borrow_mut().clear();
            unsafe {
                d.d2d.ClearResources(0);
                if let Ok(x) = d.dxgi.cast::<IDXGIDevice3>() {
                    x.Trim();
                }
            }
        }
    }
    #[doc(hidden)]
    pub fn simulate_device_loss(&self) {
        self.0.fake_loss.set(true);
    }

    /// Prepara `hwnd` (creada con `WS_EX_NOREDIRECTIONBITMAP`) para dibujar con transparencia por píxel.
    /// `w`, `h`: tamaño del área cliente en píxeles FÍSICOS.
    pub fn window_target(&self, hwnd: HWND, w: u32, h: u32) -> Result<WindowTarget> {
        let mut t = WindowTarget { shared: self.0.clone(), hwnd, w: w.max(1), h: h.max(1), surface: None };
        t.surface()?;
        Ok(t)
    }

    /// Dibuja fuera de pantalla. `w`, `h` en píxeles LÓGICOS: el resultado mide `w*scale` x `h*scale`.
    pub fn render_to_pixels(&self, w: u32, h: u32, scale: f32, f: impl FnOnce(&Canvas)) -> Result<Pixels> {
        let _busy = self.0.enter()?;
        let dev = self.0.device()?;
        let size = D2D_SIZE_U { width: ((w as f32 * scale).round() as u32).max(1), height: ((h as f32 * scale).round() as u32).max(1) };
        unsafe {
            let target = dev.ctx.CreateBitmap(size, None, 0, &bitmap_props(D2D1_BITMAP_OPTIONS_TARGET))?;
            dev.ctx.SetTarget(&target);
            let r = dev.paint(&self.0, &dev.ctx, scale, (w as f32, h as f32), false, f);
            dev.ctx.SetTarget(None::<&ID2D1Image>);
            r?;
            let copy = dev.ctx.CreateBitmap(size, None, 0, &bitmap_props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            copy.CopyFromBitmap(None, &target, None)?;
            let m = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = size.width as usize * 4;
            let mut data = Vec::with_capacity(row * size.height as usize);
            for y in 0..size.height as usize {
                data.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), row));
            }
            copy.Unmap()?;
            Ok(Pixels { width: size.width, height: size.height, data })
        }
    }
    /// Como `render_to_pixels`, guardado como PNG con transparencia.
    pub fn render_to_png(&self, w: u32, h: u32, scale: f32, path: &Path, f: impl FnOnce(&Canvas)) -> Result<()> {
        save_png(&self.render_to_pixels(w, h, scale, f)?, path)
    }
}

/// Guarda como PNG. Sobrescribe el archivo si ya existe.
pub fn save_png(p: &Pixels, path: &Path) -> Result<()> {
    unsafe {
        // Puede que quien llama ya tenga COM en otro modo; en ese caso se usa el suyo.
        let own = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = write_png(p, path);
        if own {
            CoUninitialize();
        }
        r
    }
}

unsafe fn write_png(p: &Pixels, path: &Path) -> Result<()> {
    let mut data = p.data.clone();
    for px in data.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = wic.CreateStream()?;
    stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let (mut frame, mut opts) = (None, None);
    enc.CreateNewFrame(&mut frame, &mut opts)?;
    let frame: IWICBitmapFrameEncode = frame.ok_or(E_FAIL)?;
    frame.Initialize(opts.as_ref())?;
    frame.SetSize(p.width, p.height)?;
    let mut format = GUID_WICPixelFormat32bppBGRA;
    frame.SetPixelFormat(&mut format)?;
    if format != GUID_WICPixelFormat32bppBGRA {
        return Err(E_FAIL.into());
    }
    frame.WritePixels(p.height, p.width * 4, &data)?;
    frame.Commit()?;
    enc.Commit()
}

/// Superficie de una ventana. Al soltarla, la ventana queda vacía.
pub struct WindowTarget {
    shared: Rc<Shared>,
    hwnd: HWND,
    w: u32,
    h: u32,
    surface: Option<Surface>,
}
struct Surface {
    dev: Rc<Device>,
    chain: IDXGISwapChain1,
    /// Se suelta antes de cambiar el tamaño de los búferes.
    bitmap: Option<ID2D1Bitmap1>,
    cap: (u32, u32),
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            // Libera la ventana ya: DComp no deja componerla dos veces.
            let _ = self._target.SetRoot(None::<&IDCompositionVisual>);
            let _ = self.dev.dcomp.Commit();
        }
    }
}

/// Holgura para que una animación de tamaño no recree búferes en cada cuadro.
fn round_up(n: u32) -> u32 {
    n.max(1).div_ceil(64) * 64
}

impl WindowTarget {
    /// Tamaño del área cliente, en píxeles FÍSICOS. Barato: los búferes solo crecen, y a saltos; lo que sobra
    /// lo recorta la propia ventana. Hay que volver a dibujar después.
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        (self.w, self.h) = (w.max(1), h.max(1));
        Ok(())
    }
    /// Tamaño en píxeles físicos.
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    /// ¿Se perdió el dispositivo desde el último cuadro? Entonces hay que volver a dibujar para que la isla
    /// no desaparezca. Barato; conviene mirarlo al despertar del reposo y en `WM_DISPLAYCHANGE`.
    pub fn needs_redraw(&self) -> bool {
        self.surface.as_ref().is_none_or(|s| self.shared.fake_loss.get() || unsafe { s.dev.d3d.GetDeviceRemovedReason() }.is_err())
    }
    /// Dibuja un cuadro (empieza transparente) y lo presenta; espera como mucho un refresco del monitor.
    /// `scale` = DPI / 96. Si el dispositivo se perdió, lo recrea y llama a `f` otra vez: `f` debe poder repetirse
    /// (por ejemplo, vaciar al empezar su lista de zonas de clic).
    pub fn draw(&mut self, scale: f32, mut f: impl FnMut(&Canvas)) -> Result<()> {
        let mut left = 2;
        loop {
            match self.try_draw(scale, &mut f) {
                Err(e) if is_lost(e.code()) && left > 0 => {
                    left -= 1;
                    if let Some(s) = self.surface.take() {
                        self.shared.forget(&s.dev);
                    }
                }
                r => return r,
            }
        }
    }
    fn try_draw(&mut self, scale: f32, f: &mut impl FnMut(&Canvas)) -> Result<()> {
        let shared = self.shared.clone();
        let _busy = shared.enter()?;
        let size = (self.w as f32 / scale, self.h as f32 / scale);
        let s = self.surface()?;
        unsafe {
            let bitmap = match &s.bitmap {
                Some(b) => b.clone(),
                None => {
                    let b = s.dev.ctx.CreateBitmapFromDxgiSurface(&s.chain.GetBuffer::<IDXGISurface>(0)?, Some(&bitmap_props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
                    s.bitmap.insert(b).clone()
                }
            };
            s.dev.ctx.SetTarget(&bitmap);
            let r = s.dev.paint(&shared, &s.dev.ctx, scale, size, false, f);
            s.dev.ctx.SetTarget(None::<&ID2D1Image>);
            r?;
            s.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
    /// La superficie al día: mismo dispositivo que `Gfx` y con sitio para el tamaño actual.
    fn surface(&mut self) -> Result<&mut Surface> {
        let dev = self.shared.device()?;
        let need = (self.w, self.h);
        if self.surface.as_ref().is_some_and(|s| !Rc::ptr_eq(&s.dev, &dev)) {
            self.surface = None;
        }
        if let Some(s) = &mut self.surface {
            if need.0 > s.cap.0 || need.1 > s.cap.1 {
                let cap = (round_up(need.0).max(s.cap.0), round_up(need.1).max(s.cap.1));
                s.bitmap = None;
                let r = unsafe { s.chain.ResizeBuffers(0, cap.0, cap.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)) };
                match r {
                    Ok(()) => s.cap = cap,
                    Err(e) if is_lost(e.code()) => return Err(e),
                    Err(_) => self.surface = None,
                }
            }
        }
        let s = match self.surface.take() {
            Some(s) => s,
            None => unsafe { Surface::new(dev, self.hwnd, (round_up(need.0), round_up(need.1)))? },
        };
        Ok(self.surface.insert(s))
    }
}

impl Surface {
    unsafe fn new(dev: Rc<Device>, hwnd: HWND, cap: (u32, u32)) -> Result<Self> {
        let factory: IDXGIFactory2 = dev.dxgi.GetAdapter()?.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: cap.0,
            Height: cap.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let chain = factory.CreateSwapChainForComposition(&dev.d3d, &desc, None::<&IDXGIOutput>)?;
        let target = dev.dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dev.dcomp.CreateVisual()?;
        visual.SetContent(&chain)?;
        target.SetRoot(&visual)?;
        dev.dcomp.Commit()?;
        Ok(Self { dev, chain, bitmap: None, cap, _target: target, _visual: visual })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Island, Rect, Text};
    use std::sync::Arc;

    fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width + x) * 4) as usize;
        [p.data[i], p.data[i + 1], p.data[i + 2], p.data[i + 3]]
    }
    fn close(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
    }

    #[test]
    fn dibuja_con_alfa_premultiplicado() {
        let g = Gfx::new_warp().unwrap();
        assert!(g.is_software());
        let p = g.render_to_pixels(40, 20, 1.5, |c| c.fill_round(Rect::new(10.0, 0.0, 20.0, 20.0), 0.0, Color::hex(0xFF0000).alpha(0.5))).unwrap();
        assert_eq!((p.width, p.height, p.data.len()), (60, 30, 60 * 30 * 4));
        assert_eq!(at(&p, 2, 15), [0; 4]);
        assert!(close(at(&p, 30, 15), [0, 0, 128, 128]), "{:?}", at(&p, 30, 15));
    }
    #[test]
    fn capas_recortes_y_transformaciones() {
        let g = Gfx::new_warp().unwrap();
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        let p = g
            .render_to_pixels(80, 40, 1.0, |c| {
                c.clip_round(r, 20.0, |c| c.layer(0.5, |c| { c.fill_round(r, 0.0, Color::WHITE); c.fill_round(r, 0.0, Color::WHITE) }));
                c.transform(0.5, (0.0, 0.0), 40.0, 0.0, |c| c.fill_round(r, 0.0, Color::BLACK));
                c.layer(0.0, |_| panic!("no se dibuja lo invisible"));
            })
            .unwrap();
        assert_eq!(at(&p, 1, 1), [0; 4], "esquina recortada");
        assert!(close(at(&p, 20, 20), [128; 4]), "opacidad de grupo {:?}", at(&p, 20, 20));
        assert_eq!((at(&p, 50, 10), at(&p, 70, 10), at(&p, 50, 30)), ([0, 0, 0, 255], [0; 4], [0; 4]));
    }
    #[test]
    fn mascara_que_desvanece_los_bordes() {
        let g = Gfx::new_warp().unwrap();
        let r = Rect::new(0.0, 0.0, 20.0, 40.0);
        let p = g
            .render_to_pixels(60, 60, 1.0, |c| {
                let paint = |c: &Canvas| c.fill_round(Rect::new(-50.0, -50.0, 200.0, 200.0), 0.0, Color::WHITE);
                c.clip_fade(r, 10.0, 1.0, 0.5, paint);
                c.transform(1.0, (0.0, 0.0), 30.0, 10.0, |c| c.clip_fade(r, 10.0, 0.0, 1.0, paint));
            })
            .unwrap();
        let a = |x, y| at(&p, x, y)[3] as i32;
        assert!(a(5, 0) < 20 && (a(5, 5) - 140).abs() < 12 && a(5, 20) == 255 && (a(5, 39) - 134).abs() < 12, "{} {} {}", a(5, 0), a(5, 5), a(5, 39));
        // La máscara acompaña a la transformación y nada se sale del rectángulo.
        assert!(a(35, 10) == 255 && a(35, 30) == 255 && a(35, 49) < 20 && a(35, 9) == 0 && a(35, 50) == 0 && a(5, 41) == 0);
    }
    #[test]
    fn silueta_y_contains_coinciden() {
        let g = Gfx::new_warp().unwrap();
        for i in [Island::new(Rect::new(20.0, 4.0, 120.0, 40.0), 18.0, 18.0, 0.0), Island::new(Rect::new(20.0, 0.0, 120.0, 40.0), 0.0, 14.0, 12.0)] {
            let p = g.render_to_pixels(160, 60, 1.0, |c| c.island_fill(&i, Color::WHITE)).unwrap();
            for y in 0..60 {
                for x in 0..160 {
                    let a = at(&p, x, y)[3];
                    // Los píxeles del borde son parciales; los demás deben coincidir.
                    if !(60..=195).contains(&a) {
                        assert_eq!(i.contains(x as f32 + 0.5, y as f32 + 0.5), a > 128, "{x},{y} alfa {a}");
                    }
                }
            }
        }
    }
    #[test]
    fn imagenes_cubren_y_se_liberan() {
        let g = Gfx::new_warp().unwrap();
        // Mitad azul y mitad roja, muy ancha: al cubrir un cuadrado solo se ve el centro.
        let data = (0..800 * 200).flat_map(|i| if i % 800 < 400 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let foto = Arc::new(Pixels { width: 800, height: 200, data });
        let p = g.render_to_pixels(40, 40, 1.0, |c| c.image(&foto, c.bounds(), 0.0)).unwrap();
        assert!(close(at(&p, 5, 20), [255, 0, 0, 255]) && close(at(&p, 35, 20), [0, 0, 255, 255]));
        let cached = |g: &Gfx| g.0.device.borrow().as_ref().unwrap().bitmaps.borrow().len();
        assert_eq!(cached(&g), 1);
        drop(foto);
        let otra = Arc::new(Pixels { width: 1, height: 1, data: vec![9, 9, 9, 255] });
        let rota = Arc::new(Pixels { width: 9, height: 9, data: vec![1] });
        g.render_to_pixels(4, 4, 1.0, |c| { c.image(&otra, c.bounds(), 0.0); c.image(&rota, c.bounds(), 0.0) }).unwrap();
        assert_eq!(cached(&g), 1, "la soltada sale; la dañada no entra");
    }
    #[test]
    fn sobrevive_a_perder_el_dispositivo_y_a_trim() {
        let g = Gfx::new_warp().unwrap();
        let f = |c: &Canvas| {
            c.shadow(Rect::new(8.0, 8.0, 40.0, 16.0), 4.0, 6.0, Color::BLACK);
            c.blur(3.0, |c| c.shadow(Rect::new(8.0, 8.0, 40.0, 16.0), 4.0, 6.0, Color::BLACK));
            c.icon(crate::Icon::Bell, Rect::new(0.0, 0.0, 24.0, 24.0), Color::WHITE);
            c.text("Señal", c.bounds(), &Text::default());
        };
        let a = g.render_to_pixels(60, 32, 1.25, f).unwrap();
        // Débil y no un puntero: la dirección liberada se puede repetir.
        let antes = Rc::downgrade(g.0.device.borrow().as_ref().unwrap());
        g.simulate_device_loss();
        assert!(a == g.render_to_pixels(60, 32, 1.25, f).unwrap());
        assert!(antes.upgrade().is_none(), "el dispositivo perdido se suelta");
        g.trim();
        assert!(a == g.render_to_pixels(60, 32, 1.25, f).unwrap());
    }
    #[test]
    fn efectos_anidados_no_se_pisan() {
        let g = Gfx::new_warp().unwrap();
        let (a, b) = (Rect::new(10.0, 10.0, 30.0, 30.0), Rect::new(60.0, 10.0, 30.0, 30.0));
        let p = g
            .render_to_pixels(100, 50, 1.0, |c| {
                c.blur(1.0, |c| c.shadow(a, 0.0, 2.0, Color::hex(0xFF0000)));
                c.shadow(b, 0.0, 2.0, Color::hex(0x0000FF));
            })
            .unwrap();
        assert!(close(at(&p, 25, 25), [0, 0, 255, 255]) && close(at(&p, 75, 25), [255, 0, 0, 255]), "{:?} {:?}", at(&p, 25, 25), at(&p, 75, 25));
    }
    #[test]
    fn no_se_dibuja_dentro_de_un_dibujo() {
        let g = Gfx::new_warp().unwrap();
        let mut interior = None;
        g.render_to_pixels(4, 4, 1.0, |_| interior = Some(g.render_to_pixels(4, 4, 1.0, |_| {}).is_err())).unwrap();
        assert_eq!(interior, Some(true));
        assert!(g.render_to_pixels(4, 4, 1.0, |_| {}).is_ok());
    }
    #[test]
    fn png_se_guarda() {
        let path = std::env::temp_dir().join(format!("islet-gfx-{}.png", std::process::id()));
        let g = Gfx::new_warp().unwrap();
        g.render_to_png(10, 10, 2.0, &path, |c| c.circle((5.0, 5.0), 4.0, Color::WHITE)).unwrap();
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(b.starts_with(b"\x89PNG") && b[16..24] == [0, 0, 0, 20, 0, 0, 0, 20]);
    }
}
