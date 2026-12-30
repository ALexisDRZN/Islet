//! Portada: de la miniatura que da la app a `Pixels` de 256 px como máximo.
use crate::worker::{wait, Stop};
use islet_core::Pixels;
use std::time::Duration;
use windows::core::{Error, Result};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Storage::Streams::IRandomAccessStreamReference;
use windows::Win32::Foundation::E_FAIL;

pub const MAX_SIDE: u32 = 256;
const LIMIT: Duration = Duration::from_secs(2);
/// Más que esto no es una miniatura; mejor no cargarla.
const MAX_BYTES: u64 = 32 << 20;

pub fn load(source: &IRandomAccessStreamReference, stop: &Stop) -> Result<Pixels> {
    let stream = wait(source.OpenReadAsync()?, LIMIT, stop)?;
    let result = decode(&stream, stop);
    // El flujo puede ser de la otra app: cerrarlo ya, sin esperar a que se libere la referencia.
    let _ = stream.Close();
    result
}

fn decode(stream: &windows::Storage::Streams::IRandomAccessStreamWithContentType, stop: &Stop) -> Result<Pixels> {
    if !(1..=MAX_BYTES).contains(&stream.Size()?) { return Err(Error::from_hresult(E_FAIL)); }
    let decoder = wait(BitmapDecoder::CreateAsync(stream)?, LIMIT, stop)?;
    let (width, height) = fit(decoder.PixelWidth()?, decoder.PixelHeight()?, MAX_SIDE).ok_or_else(|| Error::from_hresult(E_FAIL))?;
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let pixels = wait(decoder.GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &transform,
        ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::ColorManageToSRgb)?, LIMIT, stop)?;
    let data = pixels.DetachPixelData()?.to_vec();
    if data.len() != width as usize * height as usize * 4 { return Err(Error::from_hresult(E_FAIL)); }
    Ok(Pixels { width, height, data })
}

/// Tamaño que cabe en `max` conservando la proporción. Nunca agranda.
fn fit(w: u32, h: u32, max: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 { return None; }
    let long = w.max(h);
    if long <= max { return Some((w, h)); }
    let scale = |v: u32| ((v as u64 * max as u64 + long as u64 / 2) / long as u64).max(1) as u32;
    Some((scale(w), scale(h)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduce_sin_deformar() {
        assert_eq!(fit(640, 640, 256), Some((256, 256)));
        assert_eq!(fit(1280, 720, 256), Some((256, 144)));
        assert_eq!(fit(100, 60, 256), Some((100, 60)));
        assert_eq!(fit(u32::MAX, 1, 256), Some((256, 1)));
        assert_eq!(fit(0, 10, 256), None);
    }
}
