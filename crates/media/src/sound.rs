//! Volumen, micrófono y salidas con WASAPI.
//!
//! Los avisos de Windows solo mandan un mensaje: dentro de ellos está prohibido registrar, quitar o soltar
//! objetos de audio (se bloquearía), así que todo eso ocurre en este hilo.
use crate::policy;
use crate::worker::{earliest, take_pwstr, Debounce, Link, Wakeup};
use islet_core::{AudioDevice, AudioState, Event, Sink};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::core::{implement_decl, Ref, Result, BOOL, GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eRender, AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired,
    EDataFlow, ERole, IAudioSessionControl, IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

pub enum Msg {
    Wake,
    /// Cambió un volumen o la actividad de una sesión: basta con releer.
    Levels,
    /// Apareció o terminó una sesión de captura.
    Sessions,
    Devices,
    SetVolume(f32), ToggleMute, ToggleMic, SetOutput(String),
}
impl Wakeup for Msg { const WAKE: Self = Msg::Wake; }

pub fn run(link: Link<Msg>, sink: Sink) {
    let mut audio = Audio { tx: link.tx.clone(), graph: None, failures: 0 };
    let mut levels = Debounce::new(Duration::from_millis(12), Duration::from_millis(40));
    let mut sessions = Debounce::new(Duration::from_millis(80), Duration::from_millis(400));
    let mut devices = Debounce::new(Duration::from_millis(150), Duration::from_millis(800));
    let mut retry = Some(Instant::now());
    let mut sent: Option<AudioState> = None;
    while !link.stop.is_set() {
        let due = earliest(levels.due(), earliest(sessions.due(), devices.due()));
        let batch = link.next_batch(earliest(due, retry));
        let mut volume = None;
        for msg in batch {
            if link.stop.is_set() { return; }
            // Con la rueda o la barra llegan muchos seguidos; solo importa el último.
            if let Msg::SetVolume(v) = msg { volume = Some(v); continue; }
            if matches!(msg, Msg::ToggleMute | Msg::SetOutput(_)) {
                if let Some(v) = volume.take() { audio.set_volume(v); }
            }
            let now = Instant::now();
            match msg {
                Msg::Levels => levels.touch(now),
                Msg::Sessions => sessions.touch(now),
                Msg::Devices => devices.touch(now),
                Msg::ToggleMute => audio.toggle_mute(),
                Msg::ToggleMic => audio.toggle_mic(),
                Msg::SetOutput(id) => audio.set_output(&id),
                Msg::SetVolume(_) | Msg::Wake => {}
            }
        }
        if let Some(v) = volume { audio.set_volume(v); }

        let now = Instant::now();
        let mut read = levels.take(now);
        let rebuild = devices.take(now) || retry.is_some_and(|r| now >= r);
        if rebuild {
            retry = audio.rebuild().err().map(|_| Instant::now() + audio.backoff());
            read = true;
        }
        if sessions.take(now) {
            if let Some(g) = &mut audio.graph { for w in &mut g.watches { w.refresh(&link.tx); } }
            read = true;
        }
        if read {
            match audio.read() {
                Some(state) => {
                    if audio.graph.is_some() { audio.failures = 0; }
                    if sent.as_ref() != Some(&state) {
                        sent = Some(state.clone());
                        sink(Event::Audio(state));
                    }
                }
                // El dispositivo desapareció bajo nuestros pies: reconstruir en un momento.
                None => if retry.is_none() { retry = Some(Instant::now() + audio.backoff()); }
            }
        }
    }
}

struct Audio { tx: Sender<Msg>, graph: Option<Graph>, failures: u32 }

/// Todo lo que depende de los dispositivos presentes; se rehace entero cuando cambian.
struct Graph {
    // Orden de liberación: primero los avisos de sesiones y volumen, al final el enumerador.
    watches: Vec<Watch>,
    speaker: Option<Endpoint>,
    /// Predeterminado y, si es otro, el de comunicaciones (el que usan las llamadas).
    mics: Vec<Endpoint>,
    outputs: Vec<AudioDevice>,
    _notifier: Notifier,
}

impl Audio {
    fn backoff(&mut self) -> Duration {
        self.failures = (self.failures + 1).min(7);
        Duration::from_millis(250 << self.failures)
    }

    fn rebuild(&mut self) -> Result<()> {
        self.graph = None;
        let notifier = Notifier::register(&self.tx)?;
        let devices = &notifier.devices;
        let default = |flow: EDataFlow, role: ERole| unsafe { devices.GetDefaultAudioEndpoint(flow, role) }.ok();
        let speaker = default(eRender, eConsole);
        let speaker_id = speaker.as_ref().and_then(device_id);
        let outputs = active(devices, eRender)?.iter().filter_map(|d| {
            let id = device_id(d)?;
            Some(AudioDevice { is_default: speaker_id.as_ref() == Some(&id), name: device_name(d), id })
        }).collect();
        let mut mics: Vec<Endpoint> = Vec::new();
        for mic in [eConsole, eCommunications].into_iter().filter_map(|role| default(eCapture, role)) {
            let id = device_id(&mic);
            if mics.iter().any(|m| m.id == id) { continue; }
            mics.extend(Endpoint::open(&mic, id, &self.tx).ok());
        }
        // Una app puede usar un micrófono que no es el predeterminado: se vigilan todos.
        let watches = active(devices, eCapture)?.iter().filter_map(|d| Watch::open(d, &self.tx).ok()).collect();
        let speaker = speaker.and_then(|d| Endpoint::open(&d, speaker_id, &self.tx).ok());
        self.graph = Some(Graph { watches, speaker, mics, outputs, _notifier: notifier });
        Ok(())
    }

    /// None si algún dispositivo dejó de responder.
    fn read(&self) -> Option<AudioState> {
        let Some(g) = &self.graph else { return Some(AudioState::default()) };
        let (volume, muted) = match &g.speaker { Some(s) => s.read().ok()?, None => (0.0, false) };
        let mics = g.mics.iter().map(|m| m.read().ok()).collect::<Option<Vec<_>>>()?;
        Some(AudioState {
            volume, muted,
            mic_present: !mics.is_empty(),
            mic_muted: all_muted(&mics),
            mic_volume: mics.first().map_or(0.0, |m| m.0),
            mic_in_use: g.watches.iter().any(Watch::active),
            outputs: g.outputs.clone(),
        })
    }

    // Tras cada cambio llega el aviso de Windows; el `Levels` propio cubre a los controladores que no avisan.
    fn set_volume(&self, volume: f32) {
        let (Some(v), Some(s)) = (clean_volume(volume), self.graph.as_ref().and_then(|g| g.speaker.as_ref())) else { return };
        let Ok((_, muted)) = s.read() else { return };
        unsafe {
            let _ = s.volume.SetMasterVolumeLevelScalar(v, std::ptr::null());
            // Elegir un volumen quita el silencio, sea mayor o menor que el guardado: solo llega por un gesto del usuario.
            if muted && v > 0.0 { let _ = s.volume.SetMute(false, std::ptr::null()); }
        }
        let _ = self.tx.send(Msg::Levels);
    }
    fn toggle_mute(&self) {
        let Some(s) = self.graph.as_ref().and_then(|g| g.speaker.as_ref()) else { return };
        if let Ok((_, muted)) = s.read() { let _ = unsafe { s.volume.SetMute(!muted, std::ptr::null()) }; }
        let _ = self.tx.send(Msg::Levels);
    }
    fn toggle_mic(&self) {
        let Some(g) = &self.graph else { return };
        let Some(mics) = g.mics.iter().map(|m| m.read().ok()).collect::<Option<Vec<_>>>() else { return };
        let mute = !all_muted(&mics);
        for m in &g.mics { let _ = unsafe { m.volume.SetMute(mute, std::ptr::null()) }; }
        let _ = self.tx.send(Msg::Levels);
    }
    fn set_output(&self, id: &str) {
        let known = self.graph.as_ref().is_some_and(|g| g.outputs.iter().any(|o| o.id == id && !o.is_default));
        // Si Windows no lo permite, no cambia nada y la lista sigue mostrando la salida real.
        if known && policy::set_default_output(id).is_ok() { let _ = self.tx.send(Msg::Devices); }
    }
}

/// Silenciado solo si lo están todos: con uno abierto, decir "silenciado" sería mentira.
fn all_muted(mics: &[(f32, bool)]) -> bool { !mics.is_empty() && mics.iter().all(|m| m.1) }
fn clean_volume(v: f32) -> Option<f32> { v.is_finite().then(|| v.clamp(0.0, 1.0)) }

fn active(devices: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<IMMDevice>> {
    unsafe {
        let list = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        Ok((0..list.GetCount()?).filter_map(|i| list.Item(i).ok()).collect())
    }
}
fn device_id(d: &IMMDevice) -> Option<String> { unsafe { d.GetId() }.ok().map(take_pwstr) }
fn device_name(d: &IMMDevice) -> String {
    let read = || -> Result<String> { unsafe {
        let value = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?;
        Ok(take_pwstr(PropVariantToStringAlloc(&value)?))
    } };
    read().ok().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Salida de audio".into())
}

struct Notifier { devices: IMMDeviceEnumerator, client: IMMNotificationClient }
impl Notifier {
    fn register(tx: &Sender<Msg>) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = DeviceEvents(tx.clone()).into();
            devices.RegisterEndpointNotificationCallback(&client)?;
            Ok(Self { devices, client })
        }
    }
}
impl Drop for Notifier {
    fn drop(&mut self) { let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.client) }; }
}

struct Endpoint { id: Option<String>, volume: IAudioEndpointVolume, callback: IAudioEndpointVolumeCallback }
impl Endpoint {
    fn open(device: &IMMDevice, id: Option<String>, tx: &Sender<Msg>) -> Result<Self> {
        unsafe {
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = VolumeEvents(tx.clone()).into();
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Self { id, volume, callback })
        }
    }
    fn read(&self) -> Result<(f32, bool)> {
        unsafe { Ok((self.volume.GetMasterVolumeLevelScalar()?.clamp(0.0, 1.0), self.volume.GetMute()?.as_bool())) }
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) { let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) }; }
}

/// Sesiones de captura de un micrófono. Consultarlas no lo abre: no enciende el indicador de Windows.
struct Watch { manager: IAudioSessionManager2, created: IAudioSessionNotification, sessions: Vec<Capture> }
struct Capture { control: IAudioSessionControl, events: IAudioSessionEvents }
impl Watch {
    fn open(device: &IMMDevice, tx: &Sender<Msg>) -> Result<Self> {
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let created: IAudioSessionNotification = NewSession(tx.clone()).into();
            manager.RegisterSessionNotification(&created)?;
            let mut this = Self { manager, created, sessions: Vec::new() };
            // Además de listar, pedir el enumerador es lo que activa los avisos de sesiones nuevas.
            this.refresh(tx);
            Ok(this)
        }
    }
    fn refresh(&mut self, tx: &Sender<Msg>) {
        self.sessions = self.list(tx).unwrap_or_default();
    }
    fn list(&self, tx: &Sender<Msg>) -> Result<Vec<Capture>> {
        unsafe {
            let all = self.manager.GetSessionEnumerator()?;
            Ok((0..all.GetCount()?).filter_map(|i| {
                let control = all.GetSession(i).ok()?;
                if control.GetState().ok()? == AudioSessionStateExpired { return None; }
                let events: IAudioSessionEvents = SessionEvents(tx.clone()).into();
                control.RegisterAudioSessionNotification(&events).ok()?;
                Some(Capture { control, events })
            }).collect())
        }
    }
    fn active(&self) -> bool {
        self.sessions.iter().any(|s| unsafe { s.control.GetState() }.is_ok_and(|st| st == AudioSessionStateActive))
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.sessions.clear();
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.created) };
    }
}
impl Drop for Capture {
    fn drop(&mut self) { let _ = unsafe { self.control.UnregisterAudioSessionNotification(&self.events) }; }
}

struct DeviceEvents(Sender<Msg>);
implement_decl! { impl DeviceEvents as DeviceEvents_Impl: [IMMNotificationClient] }
impl DeviceEvents {
    fn changed(&self) -> Result<()> { let _ = self.0.send(Msg::Devices); Ok(()) }
}
impl IMMNotificationClient_Impl for DeviceEvents_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { self.changed() }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { self.changed() }
    // Se dispara mucho y por propiedades internas; solo interesa que el usuario le cambie el nombre.
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        if *key == PKEY_Device_FriendlyName || *key == PKEY_Device_DeviceDesc { self.changed() } else { Ok(()) }
    }
}

struct VolumeEvents(Sender<Msg>);
implement_decl! { impl VolumeEvents as VolumeEvents_Impl: [IAudioEndpointVolumeCallback] }
impl IAudioEndpointVolumeCallback_Impl for VolumeEvents_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> { let _ = self.0.send(Msg::Levels); Ok(()) }
}

struct NewSession(Sender<Msg>);
implement_decl! { impl NewSession as NewSession_Impl: [IAudioSessionNotification] }
impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> { let _ = self.0.send(Msg::Sessions); Ok(()) }
}

struct SessionEvents(Sender<Msg>);
implement_decl! { impl SessionEvents as SessionEvents_Impl: [IAudioSessionEvents] }
impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnStateChanged(&self, state: AudioSessionState) -> Result<()> {
        let _ = self.0.send(if state == AudioSessionStateExpired { Msg::Sessions } else { Msg::Levels });
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> { let _ = self.0.send(Msg::Sessions); Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volumen_saneado() {
        assert_eq!(clean_volume(0.4), Some(0.4));
        assert_eq!((clean_volume(-3.0), clean_volume(9.0)), (Some(0.0), Some(1.0)));
        assert_eq!((clean_volume(f32::NAN), clean_volume(f32::INFINITY)), (None, None));
    }
    #[test]
    fn silenciado_solo_si_lo_estan_todos() {
        assert!(!all_muted(&[]));
        assert!(all_muted(&[(0.5, true), (0.2, true)]));
        assert!(!all_muted(&[(0.5, true), (0.2, false)]));
    }
}
