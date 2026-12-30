//! Escritor MP4 (H.264 + AAC) sobre el Sink Writer de Media Foundation.
use super::sound::RATE;
use std::path::Path;
use windows::{core::{Interface, Result, GUID, HSTRING}, Win32::{Foundation::E_FAIL, Graphics::Direct3D11::ID3D11Device, Media::MediaFoundation::*, System::Variant::VARIANT}};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
}
impl Format {
    /// Bits por segundo: pantalla nítida sin archivos enormes. 1080p a 60 da unos 12 Mb/s.
    fn bitrate(&self) -> u32 {
        (self.w as u64 * self.h as u64 * self.fps as u64 / 10).clamp(2_000_000, 50_000_000) as u32
    }
    /// Tipo de los cuadros sin comprimir.
    pub fn nv12(&self) -> Result<IMFMediaType> {
        self.video(&MFVideoFormat_NV12)
    }
    fn video(&self, sub: &GUID) -> Result<IMFMediaType> {
        // SAFETY: objeto recién creado y constantes.
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pack(self.w, self.h))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pack(self.fps, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            // Sin esto cada reproductor adivina la matriz y los colores cambian.
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            Ok(t)
        }
    }
}
fn pack(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
fn sound_type(sub: &GUID) -> Result<IMFMediaType> {
    // SAFETY: como arriba.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        Ok(t)
    }
}

/// Algún codificador de H.264, de la tarjeta o de Windows.
pub fn has_encoder() -> bool {
    let out = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    // SAFETY: la lista es de quien la pide: se sueltan sus elementos y luego la memoria.
    unsafe {
        if MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE, None, Some(&out), &mut list, &mut n).is_err() {
            return false;
        }
        (0..n as usize).for_each(|i| drop((*list.add(i)).take()));
        windows::Win32::System::Com::CoTaskMemFree(Some(list as _));
    }
    n > 0
}

pub struct Mp4 {
    sink: IMFSinkWriter,
    video: u32,
    sound: Option<u32>,
    pub hardware: bool,
}

// SAFETY del bloque: Media Foundation iniciado por quien crea `Mp4`; todos los punteros son a variables locales.
impl Mp4 {
    pub fn create(path: &Path, d3d: &ID3D11Device, f: Format, sound: bool, hardware: bool) -> Result<Self> {
        unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or(E_FAIL)?;
            manager.ResetDevice(d3d, token)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 5)?;
            let a: IMFAttributes = a.ok_or(E_FAIL)?;
            a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
            // El freno propio es la reserva de cuadros: con el del escritor, una pista podría esperar a la otra para siempre.
            a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            a.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &a)?;

            let out = f.video(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, f.bitrate())?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            out.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, f.fps * 2)?;
            let video = sink.AddStream(&out)?;
            sink.SetInputMediaType(video, &f.nv12()?, None)?;
            let mut api = std::ptr::null_mut();
            if sink.GetServiceForStream(video, &GUID::zeroed(), &ICodecAPI::IID, &mut api).is_ok() && !api.is_null() {
                // Una pantalla quieta casi no gasta. Si el codificador no lo admite, sigue con lo suyo.
                let api = ICodecAPI::from_raw(api);
                let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &VARIANT::from(eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32));
                let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(f.bitrate()));
            }

            let sound = if sound {
                let out = sound_type(&MFAudioFormat_AAC)?;
                out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                let s = sink.AddStream(&out)?;
                let pcm = sound_type(&MFAudioFormat_PCM)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
                sink.SetInputMediaType(s, &pcm, None)?;
                Some(s)
            } else {
                None
            };
            sink.BeginWriting()?;
            let hardware = is_hardware(&sink, video);
            Ok(Self { sink, video, sound, hardware })
        }
    }
    pub fn frame(&self, s: &IMFSample, at: i64, len: i64) -> Result<()> {
        unsafe {
            s.SetSampleTime(at)?;
            s.SetSampleDuration(len)?;
            self.sink.WriteSample(self.video, s)
        }
    }
    /// PCM estéreo intercalado.
    pub fn sound(&self, pcm: &[i16], at: i64, len: i64) -> Result<()> {
        let Some(stream) = self.sound.filter(|_| !pcm.is_empty()) else { return Ok(()) };
        unsafe {
            let bytes = size_of_val(pcm) as u32;
            let b = MFCreateMemoryBuffer(bytes)?;
            let mut p = std::ptr::null_mut();
            b.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr().cast::<u8>(), p, bytes as usize);
            b.Unlock()?;
            b.SetCurrentLength(bytes)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime(at)?;
            s.SetSampleDuration(len)?;
            self.sink.WriteSample(stream, &s)
        }
    }
    /// Bytes ya comprimidos.
    pub fn bytes(&self) -> u64 {
        [Some(self.video), self.sound].into_iter().flatten().map(|i| {
            let mut s = MF_SINK_WRITER_STATISTICS { cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32, ..Default::default() };
            unsafe { self.sink.GetStatistics(i, &mut s) }.map_or(0, |()| s.qwByteCountProcessed)
        }).sum()
    }
    /// Escribe el índice: sin esto el archivo no se puede abrir.
    pub fn finish(self) -> Result<()> {
        unsafe { self.sink.Finalize() }
    }
}
unsafe fn is_hardware(sink: &IMFSinkWriter, stream: u32) -> bool {
    let Ok(ex) = sink.cast::<IMFSinkWriterEx>() else { return false };
    (0..8).any(|i| {
        let (mut kind, mut t) = (GUID::zeroed(), None);
        ex.GetTransformForStream(stream, i, Some(&mut kind), &mut t).is_ok()
            && kind == MFT_CATEGORY_VIDEO_ENCODER
            && t.and_then(|t: IMFTransform| t.GetAttributes().ok()).is_some_and(|a| a.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute).is_ok())
    })
}
