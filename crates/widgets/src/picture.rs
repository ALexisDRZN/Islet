//! Leer una imagen del disco ya reducida al tamaño que hace falta: una foto de 24 megapíxeles nunca entra entera en memoria.
use islet_core::Pixels;
use std::{ffi::OsStr, path::{Path, PathBuf}};
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};

/// COM iniciado mientras viva, en el hilo que lo crea.
pub struct Com(bool, std::marker::PhantomData<*const ()>);
impl Com {
    pub fn new() -> Self {
        // SAFETY: cada inicio correcto se empareja con un CoUninitialize en Drop, en el mismo hilo.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(), std::marker::PhantomData)
    }
    /// Para los diálogos de Windows, que piden un hilo de un solo apartamento.
    pub fn apartment() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok(), std::marker::PhantomData)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

const MAX_SIDE: u32 = 60_000;

/// `size`: de las medidas originales (ya giradas) a las que se quieren. COM debe estar iniciado.
pub fn load(path: &Path, size: impl FnOnce(u32, u32) -> (u32, u32)) -> Result<Pixels> {
    // SAFETY: interfaces COM válidas y búferes del tamaño que se declara.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w.max(h) > MAX_SIDE {
            return Err(E_FAIL.into());
        }
        let turn = orientation(&frame);
        let swap = turn == WICBitmapTransformRotate90 || turn == WICBitmapTransformRotate270;
        let (tw, th) = if swap { size(h, w) } else { size(w, h) };
        let (tw, th) = (tw.clamp(1, 8192), th.clamp(1, 8192));
        let (sw, sh) = if swap { (th, tw) } else { (tw, th) };
        let raw = if dec.GetContainerFormat()? == GUID_ContainerFormatWebp { webp(&wic, &frame, w, h)? } else { frame.cast::<IWICBitmapSource>()? };
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&raw, sw, sh, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        // Se gira ya reducida y en memoria: girar pide leer salteado.
        let small = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
        let rot = wic.CreateBitmapFlipRotator()?;
        rot.Initialize(&small, turn)?;
        let mut data = vec![0u8; tw as usize * th as usize * 4];
        rot.CopyPixels(std::ptr::null(), tw * 4, &mut data)?;
        Ok(Pixels { width: tw, height: th, data })
    }
}
/// El códec WebP de Microsoft anuncia 24 bits, pero desde la segunda lectura escribe 32 y desborda el búfer (ver `convert`):
/// se lee una sola vez, entero y con espacio de sobra.
unsafe fn webp(wic: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, w: u32, h: u32) -> Result<IWICBitmapSource> {
    let pixel = frame.GetPixelFormat()?;
    let bytes = if pixel == GUID_WICPixelFormat24bppBGR { 3 } else if pixel == GUID_WICPixelFormat32bppBGRA { 4 } else { return Err(E_FAIL.into()) };
    if w as u64 * h as u64 > 80_000_000 {
        return Err(E_FAIL.into());
    }
    let mut buf = vec![0u8; w as usize * (h as usize + 1) * 4 + 4096];
    frame.CopyPixels(std::ptr::null(), w * bytes, &mut buf)?;
    wic.CreateBitmapFromMemory(w, h, &pixel, w * bytes, &buf[..w as usize * h as usize * bytes as usize])?.cast()
}
unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let read = || {
        let mut v = PROPVARIANT::default();
        frame.GetMetadataQueryReader().ok()?.GetMetadataByName(w!("System.Photo.Orientation"), &mut v).ok()?;
        u16::try_from(&v).ok()
    };
    let flip = |a: WICBitmapTransformOptions, b: WICBitmapTransformOptions| WICBitmapTransformOptions(a.0 | b.0);
    match read() {
        Some(2) => WICBitmapTransformFlipHorizontal,
        Some(3) => WICBitmapTransformRotate180,
        Some(4) => WICBitmapTransformFlipVertical,
        Some(5) => flip(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal),
        Some(6) => WICBitmapTransformRotate90,
        Some(7) => flip(WICBitmapTransformRotate270, WICBitmapTransformFlipHorizontal),
        Some(8) => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// Medidas para que la imagen cubra `w`x`h` sin agrandarla.
pub fn cover(iw: u32, ih: u32, w: u32, h: u32) -> (u32, u32) {
    let k = (w as f64 / iw as f64).max(h as f64 / ih as f64).min(1.0);
    (((iw as f64 * k).round() as u32).max(1), ((ih as f64 * k).round() as u32).max(1))
}

const MAX_PHOTOS: usize = 4000;
/// Las fotos de una carpeta (o la única elegida), en orden de nombre.
pub fn list(path: &Path) -> Vec<PathBuf> {
    let is_photo = |p: &Path| p.extension().and_then(OsStr::to_str).is_some_and(|e| ["jpg", "jpeg", "png", "webp", "bmp", "heic", "heif", "tif", "tiff"].contains(&e.to_lowercase().as_str()));
    if path.is_file() {
        return vec![path.to_owned()];
    }
    let Ok(dir) = std::fs::read_dir(path) else { return Vec::new() };
    let mut v: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| is_photo(p)).take(MAX_PHOTOS).collect();
    v.sort();
    v
}

/// Generador pequeño para barajar (xorshift): no hace falta más.
pub struct Dice(u64);
impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cubre_sin_agrandar() {
        assert_eq!(cover(4000, 3000, 400, 400), (533, 400));
        assert_eq!(cover(100, 50, 400, 400), (100, 50));
        assert_eq!(cover(9000, 10, 100, 100), (9000, 10));
    }
    #[test]
    fn carpeta_y_lectura() {
        let _com = Com::new();
        let dir = std::env::temp_dir().join(format!("islet-fotos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Pixels { width: 40, height: 20, data: (0..800).flat_map(|i| if i % 40 < 20 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect() };
        for n in ["b.PNG", "a.png"] {
            islet_gfx::save_png(&p, &dir.join(n)).unwrap();
        }
        std::fs::write(dir.join("rota.jpg"), b"nada").unwrap();
        std::fs::write(dir.join("notas.txt"), b"nada").unwrap();
        let names: Vec<_> = list(&dir).iter().map(|p| p.file_name().unwrap().to_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["a.png", "b.PNG", "rota.jpg"]);
        let q = load(&dir.join("a.png"), |w, h| { assert_eq!((w, h), (40, 20)); (10, 5) }).unwrap();
        assert_eq!((q.width, q.height, &q.data[4..8], &q.data[32..36]), (10, 5, &[0, 0, 255, 255][..], &[255, 0, 0, 255][..]));
        assert!(load(&dir.join("rota.jpg"), |w, h| (w, h)).is_err());
        assert_eq!(list(&dir.join("a.png")).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn baraja() {
        let mut v: Vec<u32> = (0..50).collect();
        Dice::new(77).shuffle(&mut v);
        assert_ne!(v, (0..50).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
    }
}
