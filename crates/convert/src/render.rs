//! Páginas de PDF a PNG o JPG con el motor de PDF de Windows.
use crate::{err::{Ctx, Fail, Res}, out::{self, parallel, wide, Work}, pdf::page_name, wic::Wic, Target};
use std::{path::Path, sync::atomic::{AtomicUsize, Ordering}, time::Duration};
use windows::{core::PCWSTR, Data::Pdf::{PdfDocument, PdfPageRenderOptions}, Foundation::AsyncStatus, Storage::Streams::IRandomAccessStream, Win32::{
    Foundation::HGLOBAL,
    Graphics::Imaging::CLSID_WICBmpEncoder,
    System::{Com::{IStream, StructuredStorage::CreateStreamOnHGlobal, STGM_READ, STGM_SHARE_DENY_NONE, STREAM_SEEK_SET}, WinRT::{CreateRandomAccessStreamOverStream, BSOS_DEFAULT}},
    UI::Shell::SHCreateStreamOnFileEx,
}};

/// Tope por página para que un plano enorme no agote la memoria.
const MAX_PIXELS: f64 = 80e6;

/// Espera una operación de Windows sin dejar de atender la cancelación (`join` no se puede interrumpir).
fn wait(status: impl Fn() -> windows::core::Result<AsyncStatus>, cancel: impl Fn() -> windows::core::Result<()>, ctx: &Ctx) -> Res<()> {
    let mut pause = 1;
    while status()? == AsyncStatus::Started {
        if let Err(e) = ctx.check() { let _ = cancel(); return Err(e); }
        std::thread::sleep(Duration::from_millis(pause));
        pause = (pause + 1).min(15);
    }
    Ok(())
}
fn open(path: &Path, ctx: &Ctx) -> Res<PdfDocument> {
    let p = wide(path);
    // SAFETY: `p` termina en cero; el flujo lo conserva el documento.
    let s: IRandomAccessStream = unsafe {
        let s = SHCreateStreamOnFileEx(PCWSTR(p.as_ptr()), STGM_READ.0 | STGM_SHARE_DENY_NONE.0, 0, false, None)?;
        CreateRandomAccessStreamOverStream(&s, BSOS_DEFAULT)?
    };
    let load = PdfDocument::LoadFromStreamAsync(&s)?;
    wait(|| load.Status(), || load.Cancel(), ctx)?;
    load.GetResults().map_err(|e| match e.code().0 as u32 {
        0x80004005 | 0x80048014 => "El PDF está dañado o no se puede leer.".into(),
        _ => e.into(),
    })
}
/// Píxeles de salida para una página medida en 1/96 de pulgada, con el dpi real tras aplicar los topes.
fn pixels(w: f64, h: f64, dpi: u32) -> (u32, u32, f64) {
    let mut k = dpi.clamp(36, 600) as f64 / 96.0;
    k = k.min((MAX_PIXELS / (w * h)).sqrt()).min(16_384.0 / w.max(h));
    (((w * k).round() as u32).max(1), ((h * k).round() as u32).max(1), k * 96.0)
}

/// Devuelve el nombre de lo creado dentro de `work` y si es una carpeta.
pub(crate) fn images(file: &Path, work: &Work, target: Target, ctx: &Ctx) -> Res<(String, bool)> {
    let com = crate::wic::Com::new();
    let stem = out::stem(file);
    let (mut file, open_copy) = (file, work.path("abierto.pdf"));
    let first = open(file, ctx).or_else(|e| if e != Fail::Cancelled && crate::pdf::plain(file, &open_copy).is_ok() { file = &open_copy; open(file, ctx) } else { Err(e) })?;
    let count = first.PageCount()? as usize;
    drop(first);
    if count == 0 { return Err("El PDF no tiene páginas legibles.".into()); }
    let (ext, many) = (target.extension(), count > 1);
    if many { std::fs::create_dir(work.path("paginas"))?; }
    let (done, reduced) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    // Cada hilo abre su propio documento: las páginas de uno solo se dibujan en fila.
    parallel(count, threads, || Ok((Wic::new()?, open(file, ctx)?)), |(wic, doc), i| {
        ctx.check()?;
        let page = doc.GetPage(i as u32)?;
        let size = page.Size()?;
        let (w, h, dpi) = pixels(size.Width as f64, size.Height as f64, ctx.opts.dpi);
        if dpi + 1.0 < ctx.opts.dpi.clamp(36, 600) as f64 { reduced.fetch_add(1, Ordering::Relaxed); }
        let _mem = out::reserve(w as u64 * h as u64 * 8, &|| ctx.check())?;
        let o = PdfPageRenderOptions::new()?;
        o.SetDestinationWidth(w)?;
        o.SetDestinationHeight(h)?;
        o.SetIsIgnoringHighContrast(true)?;
        // BMP intermedio en memoria: evita comprimir dos veces.
        o.SetBitmapEncoderId(CLSID_WICBmpEncoder)?;
        // SAFETY: el flujo posee su memoria y la libera al soltarse.
        let mem: IStream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true)? };
        // SAFETY: adaptador COM sobre un flujo válido.
        let ras: IRandomAccessStream = unsafe { CreateRandomAccessStreamOverStream(&mem, BSOS_DEFAULT)? };
        let draw = page.RenderWithOptionsToStreamAsync(&ras, &o)?;
        wait(|| draw.Status(), || draw.Cancel(), ctx)?;
        draw.GetResults()?;
        ctx.check()?;
        // SAFETY: vuelve al inicio del flujo propio.
        unsafe { mem.Seek(0, STREAM_SEEK_SET, None)? };
        let (src, w, h) = wic.decode_stream(&mem)?;
        let to = if many { work.path("paginas").join(page_name(&stem, ext, i, count)) } else { work.path("pagina") };
        let quiet = Ctx { report: &|_| (), ..*ctx };
        wic.page(src, w, h, dpi, target, &to, &quiet)?;
        ctx.progress((done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / count as f32)
    })?;
    drop(com);
    if reduced.into_inner() > 0 { (ctx.note)("Algunas páginas son muy grandes y se guardaron con menos resolución.".into()); }
    Ok((if many { "paginas" } else { "pagina" }.into(), many))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tamano_en_pixeles() {
        assert_eq!(pixels(794.0, 1123.0, 96).0, 794);
        let (w, h, d) = pixels(794.0, 1123.0, 300);
        assert_eq!((w, h), (2481, 3509));
        assert!((d - 300.0).abs() < 1e-9);
        let (w, h, d) = pixels(3179.0, 4494.0, 600);
        assert!(w as f64 * h as f64 <= 80.1e6 && d < 600.0);
        assert!(pixels(1.0, 500_000.0, 72).1 <= 16_384);
    }
}
