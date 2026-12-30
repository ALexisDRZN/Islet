//! Micrófono con WASAPI, abierto solo mientras dura la pulsación.
use super::{
    engine::{format, RATE},
    VoiceError,
};
use std::time::{Duration, Instant};
use windows::{
    core::Error,
    Win32::{
        Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE},
        Media::Audio::{
            eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        },
        System::{
            Com::{CoCreateInstance, CLSCTX_ALL},
            Threading::{CreateEventW, WaitForSingleObject},
        },
    },
};

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: es nuestro y se cierra una vez, ya con el cliente soltado.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn why(e: Error) -> VoiceError {
    if e.code() == E_ACCESSDENIED { VoiceError::Denied } else { VoiceError::NoMicrophone }
}

/// Graba del micrófono predeterminado mientras `on` diga que sí, hasta `max`. `ready` se llama en cuanto escucha.
/// Si ya se soltó cuando iba a abrirse, no se abre: devuelve vacío. Nunca cambia el volumen ni el silencio del micrófono.
pub fn record(on: &dyn Fn() -> bool, ready: &dyn Fn(), max: Duration) -> Result<Vec<i16>, VoiceError> {
    // SAFETY: COM está iniciado en este hilo; los punteros de WASAPI solo se usan entre GetBuffer y ReleaseBuffer.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(why)?;
        let device = devices.GetDefaultAudioEndpoint(eCapture, eConsole).map_err(why)?;
        let event = Event(CreateEventW(None, false, false, None).map_err(why)?);
        if !on() {
            return Ok(Vec::new());
        }
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(why)?;
        // Windows convierte al formato del reconocedor.
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &format(), None).map_err(why)?;
        client.SetEventHandle(event.0).map_err(why)?;
        let capture: IAudioCaptureClient = client.GetService().map_err(why)?;
        // Prepararlo tarda; el micrófono se enciende justo aquí.
        if !on() {
            return Ok(Vec::new());
        }
        client.Start().map_err(why)?;
        ready();
        let mut out = Vec::with_capacity(RATE as usize * 3);
        let end = Instant::now() + max;
        let mut read = || -> windows::core::Result<()> {
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.resize(out.len() + frames as usize, 0);
                } else {
                    out.extend_from_slice(std::slice::from_raw_parts(data.cast::<i16>(), frames as usize));
                }
                capture.ReleaseBuffer(frames)?;
            }
            Ok(())
        };
        let mut result = Ok(());
        while result.is_ok() && on() && Instant::now() < end {
            WaitForSingleObject(event.0, 50);
            result = read();
        }
        // Lo dicho justo al soltar todavía está en el búfer.
        let last = read();
        let _ = client.Stop();
        result.and(last).map_err(why)?;
        Ok(out)
    }
}
