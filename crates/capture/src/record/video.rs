//! Imagen de la grabación: Windows.Graphics.Capture y conversión a NV12 en la tarjeta de video (recorte, escala y color de
//! una sola pasada). Los cuadros nunca pasan por el procesador.
use super::mp4::Format;
use crate::Zone;
use std::mem::ManuallyDrop;
use windows::{
    core::{factory, Interface, Result, BOOL},
    Foundation::TimeSpan,
    Graphics::{Capture::*, DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat}, SizeInt32},
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND, RECT},
        Graphics::{Direct3D::*, Direct3D11::*, Dxgi::{Common::*, IDXGIDevice}, Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO}},
        Media::MediaFoundation::*,
        System::WinRT::{Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess}, Graphics::Capture::IGraphicsCaptureItemInterop},
        UI::WindowsAndMessaging::IsWindow,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Monitor(isize),
    Window(isize),
}

pub fn device() -> Result<ID3D11Device> {
    let mut d = None;
    // SAFETY: puntero a una variable local.
    unsafe {
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, None)?;
        let d: ID3D11Device = d.ok_or(E_FAIL)?;
        // El codificador la usa desde sus propios hilos.
        let _ = d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        Ok(d)
    }
}

/// Copia siempre al día de la ventana o el monitor.
pub struct Feed {
    d3d: ID3D11Device,
    ctx: ID3D11DeviceContext,
    wrapped: IDirect3DDevice,
    source: Source,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pub size: (u32, u32),
    pub last: Option<ID3D11Texture2D>,
}

const BGRA: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

// SAFETY del bloque: objetos propios del hilo de la grabación; los punteros son a variables locales.
impl Feed {
    pub fn open(d3d: &ID3D11Device, source: Source, cursor: bool, fps: u32) -> Result<Self> {
        unsafe {
            let make = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = match source {
                Source::Monitor(m) => make.CreateForMonitor(HMONITOR(m as _))?,
                Source::Window(w) => make.CreateForWindow(HWND(w as _))?,
            };
            let size = item.Size()?;
            let wrapped: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&d3d.cast::<IDXGIDevice>()?)?.cast()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&wrapped, BGRA, 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            // Según la versión de Windows, alguno no existe: se graba igual, con cursor o con el borde amarillo.
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(TimeSpan { duration: 10_000_000 / fps as i64 * 9 / 10 });
            session.StartCapture()?;
            Ok(Self { d3d: d3d.clone(), ctx: d3d.GetImmediateContext()?, wrapped, source, pool, session, size: dims(size), last: None })
        }
    }
    /// La ventana se cerró o el monitor se desconectó. El aviso `Closed` de Windows no llega a un hilo sin mensajes.
    pub fn is_closed(&self) -> bool {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            !match self.source {
                Source::Window(w) => IsWindow(Some(HWND(w as _))).as_bool(),
                Source::Monitor(m) => GetMonitorInfoW(HMONITOR(m as _), &mut i).as_bool(),
            }
        }
    }
    /// Toma el cuadro más nuevo, si lo hay. Devuelve true si cambió el tamaño de lo grabado.
    pub fn refresh(&mut self) -> Result<bool> {
        let mut newest = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            newest = Some(f);
        }
        let Some(f) = newest else { return Ok(false) };
        unsafe {
            let texture: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut d);
            let fresh = self.last.is_none();
            if fresh {
                let d = D3D11_TEXTURE2D_DESC { MipLevels: 1, ArraySize: 1, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, CPUAccessFlags: 0, MiscFlags: 0, ..d };
                self.d3d.CreateTexture2D(&d, None, Some(&mut self.last))?;
            }
            self.ctx.CopyResource(self.last.as_ref().ok_or(E_FAIL)?, &texture);
            let now = f.ContentSize()?;
            if dims(now) != self.size && now.Width > 0 && now.Height > 0 {
                // El próximo cuadro llega ya con el tamaño nuevo; este sirve mientras tanto.
                f.Close()?;
                self.pool.Recreate(&self.wrapped, BGRA, 2, now)?;
                self.size = dims(now);
                self.last = None;
            }
            // Con dos cambios seguidos todavía no hay imagen nueva: la del próximo cuadro avisará.
            Ok(fresh && self.last.is_some())
        }
    }
}
impl Drop for Feed {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
fn dims(s: SizeInt32) -> (u32, u32) {
    (s.Width.max(1) as u32, s.Height.max(1) as u32)
}

/// Con menos, ningún codificador H.264 de Windows arranca.
const MIN: i32 = 64;
/// La zona pedida dentro del origen, agrandada hasta el mínimo si hace falta.
pub fn roomy(c: Zone, whole: &Zone) -> Zone {
    let axis = |at: i32, len: i32, max: i32| {
        let len = len.max(MIN).min(max);
        (at.clamp(0, max - len), len)
    };
    let c = c.intersect(whole);
    let ((x, w), (y, h)) = (axis(c.x, c.w, whole.w), axis(c.y, c.h, whole.h));
    Zone::new(x, y, w, h)
}
/// Tamaño del video para `(w, h)`: par, y dentro de lo que admite H.264.
pub fn output_size(w: u32, h: u32) -> (u32, u32) {
    const MAX: f32 = 4096.0;
    let k = (MAX / w.max(h) as f32).min(1.0);
    let even = |n: u32| ((n as f32 * k) as u32 / 2 * 2).max(MIN as u32);
    (even(w), even(h))
}
/// El mayor hueco de proporción `(w, h)` dentro de `(ow, oh)`, centrado y sobre píxeles pares.
fn fit((w, h): (u32, u32), (ow, oh): (u32, u32)) -> RECT {
    let k = (ow as f32 / w as f32).min(oh as f32 / h as f32);
    let side = |n: u32, max: u32| (((n as f32 * k).round() as u32).div_ceil(2) * 2).min(max);
    let (rw, rh) = (side(w, ow).max(2), side(h, oh).max(2));
    let (x, y) = ((ow - rw) / 4 * 2, (oh - rh) / 4 * 2);
    RECT { left: x as i32, top: y as i32, right: (x + rw) as i32, bottom: (y + rh) as i32 }
}

/// De BGRA a NV12 (BT.709, rango limitado) dentro de una muestra lista para el codificador.
pub struct Convert {
    device: ID3D11VideoDevice,
    ctx: ID3D11VideoContext1,
    list: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    view: Option<ID3D11VideoProcessorInputView>,
    pool: IMFVideoSampleAllocatorEx,
    out: (u32, u32),
}

// SAFETY del bloque: igual que en `Feed`.
impl Convert {
    pub fn new(d3d: &ID3D11Device, input: (u32, u32), f: Format) -> Result<Self> {
        unsafe {
            let device: ID3D11VideoDevice = d3d.cast()?;
            let ctx: ID3D11VideoContext1 = d3d.GetImmediateContext()?.cast()?;
            let rate = DXGI_RATIONAL { Numerator: f.fps, Denominator: 1 };
            let list = device.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: input.0,
                InputHeight: input.1,
                OutputFrameRate: rate,
                OutputWidth: f.w,
                OutputHeight: f.h,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
            })?;
            let processor = device.CreateVideoProcessor(&list, 0)?;
            ctx.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Sin "mejoras" del controlador: la pantalla debe verse tal cual.
            ctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            ctx.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            ctx.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            Ok(Self { device, ctx, list, processor, view: None, pool: pool(d3d, f)?, out: (f.w, f.h) })
        }
    }
    /// Qué textura se lee y qué parte de ella.
    pub fn set_input(&mut self, t: &ID3D11Texture2D, crop: Option<Zone>) -> Result<()> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            let all = Zone::new(0, 0, d.Width as i32, d.Height as i32);
            let mut part = crop.map_or(all, |c| c.intersect(&all)).max_one();
            // Un lado impar pierde un píxel: mejor que reescalar y emborronar todo.
            part.w -= (part.w == self.out.0 as i32 + 1) as i32;
            part.h -= (part.h == self.out.1 as i32 + 1) as i32;
            let from = RECT { left: part.x, top: part.y, right: part.right(), bottom: part.bottom() };
            let to = fit((part.w as u32, part.h as u32), self.out);
            self.ctx.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&from));
            self.ctx.VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&to));
            let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            self.device.CreateVideoProcessorInputView(t, &self.list, &desc, Some(&mut self.view))
        }
    }
    /// `None`: el codificador aún no devolvió ningún cuadro de la reserva; este se salta.
    pub fn sample(&self) -> Result<Option<IMFSample>> {
        unsafe {
            let sample = match self.pool.AllocateSample() {
                Ok(s) => s,
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => return Ok(None),
                Err(e) => return Err(e),
            };
            let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut raw = std::ptr::null_mut();
            buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let texture = ID3D11Texture2D::from_raw(raw);
            let slice = buffer.GetSubresourceIndex()?;
            let mut desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC::default();
            if slice == 0 {
                desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
            } else {
                desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2DARRAY;
                desc.Anonymous.Texture2DArray = D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: slice, ArraySize: 1 };
            }
            let mut to = None;
            self.device.CreateVideoProcessorOutputView(&texture, &self.list, &desc, Some(&mut to))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: BOOL(1), pInputSurface: ManuallyDrop::new(self.view.clone()), ..Default::default() };
            let r = self.ctx.VideoProcessorBlt(&self.processor, &to.ok_or(E_FAIL)?, 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            r?;
            let b = sample.GetBufferByIndex(0)?;
            b.SetCurrentLength(b.GetMaxLength()?)?;
            Ok(Some(sample))
        }
    }
}
/// Reserva de cuadros NV12: cuando el codificador suelta uno, se reutiliza.
fn pool(d3d: &ID3D11Device, f: Format) -> Result<IMFVideoSampleAllocatorEx> {
    let make = |bind: i32| -> Result<IMFVideoSampleAllocatorEx> {
        // SAFETY: como arriba.
        unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or(E_FAIL)?;
            manager.ResetDevice(d3d, token)?;
            let mut raw = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
            let pool = IMFVideoSampleAllocatorEx::from_raw(raw);
            pool.SetDirectXManager(&manager)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a: IMFAttributes = a.ok_or(E_FAIL)?;
            a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, bind as u32)?;
            a.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            pool.InitializeSampleAllocatorEx(4, 16, &a, &f.nv12()?)?;
            Ok(pool)
        }
    };
    make(D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0).or_else(|_| make(D3D11_BIND_RENDER_TARGET.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tamanos_pares_y_dentro_del_limite() {
        assert_eq!(output_size(1921, 1081), (1920, 1080));
        assert_eq!(output_size(1, 1), (64, 64));
        assert_eq!(output_size(5120, 1440), (4096, 1152));
        for (w, h) in [(7680, 4320), (333, 777), (4097, 2)] {
            let (a, b) = output_size(w, h);
            assert!(a % 2 == 0 && b % 2 == 0 && a <= 4096 && b <= 4096, "{a}x{b}");
        }
    }
    #[test]
    fn una_zona_minima_crece() {
        let whole = Zone::new(0, 0, 400, 50);
        assert_eq!(roomy(Zone::new(390, 10, 5, 5), &whole), Zone::new(336, 0, 64, 50));
        assert_eq!(roomy(Zone::new(-20, 0, 220, 50), &whole), Zone::new(0, 0, 200, 50));
    }
    #[test]
    fn encaja_sin_deformar() {
        let r = fit((1921, 1081), (1920, 1080));
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 1920, 1080));
        let r = fit((100, 100), (400, 200)); // la ventana cambió de forma: barras a los lados
        assert_eq!((r.left, r.top, r.right, r.bottom), (100, 0, 300, 200));
    }
}
