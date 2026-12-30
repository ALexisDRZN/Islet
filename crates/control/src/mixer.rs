//! Volumen por programa con las sesiones de WASAPI de todas las salidas activas.
//!
//! Los avisos de Windows solo mandan un mensaje: dentro de ellos está prohibido registrar, quitar o soltar
//! objetos de audio (se bloquearía), así que todo eso ocurre en el hilo del servicio.
use crate::apps::{App, Source};
use crate::util::{earliest, take_pwstr, Backoff, Debounce, Link, Mail, Worker};
use islet_core::Pixels;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use windows::core::{implement_decl, Interface, Ref, Result, BOOL, GUID, PCWSTR};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired, EDataFlow, ERole, IAudioSessionControl,
    IAudioSessionControl2, IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification, IAudioSessionNotification_Impl,
    IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const SYSTEM: &str = "system";

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Estable entre arranques; es lo que piden `set_volume` y `set_muted`.
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<Pixels>>,
    /// 0..1, aparte del volumen general.
    pub volume: f32,
    pub muted: bool,
    /// Tiene audio en marcha ahora mismo. Los demás abrieron el sonido, pero callan.
    pub active: bool,
    /// Los avisos y sonidos de Windows. No trae icono.
    pub system: bool,
}

#[derive(Clone, Debug)]
pub enum MixerEvent {
    /// Lista completa, por nombre y con los sonidos del sistema al final. Llega al empezar y cuando cambia algo: programas
    /// que aparecen o se van, volumen o silencio, venga de Islet o de fuera.
    Programs(Vec<Program>),
    /// Respuesta a `request_peaks`: nivel 0..1 de los programas que suenan.
    Peaks(Vec<(String, f32)>),
}
pub type MixerCallback = Arc<dyn Fn(MixerEvent) + Send + Sync>;

enum Msg { Levels, Sessions, Devices, Volume(String, f32), Muted(String, bool), Peaks }

pub struct Mixer(Worker<Msg>);
impl Mixer {
    pub fn start(callback: MixerCallback) -> Self { Self(Worker::spawn("mezclador", move |link| run(link, callback))) }
    /// También quita el silencio, salvo que el volumen sea 0. Windows recuerda el valor para la próxima vez.
    pub fn set_volume(&self, id: &str, volume: f32) { self.0.mail.send(Msg::Volume(id.into(), volume)); }
    pub fn set_muted(&self, id: &str, muted: bool) { self.0.mail.send(Msg::Muted(id.into(), muted)); }
    /// Pide una lectura del nivel; contesta con `Peaks`. Llamarlo una vez por cuadro solo mientras el mezclador se ve.
    pub fn request_peaks(&self) { self.0.mail.send(Msg::Peaks); }
}

fn run(link: Link<Msg>, callback: MixerCallback) {
    let mut audio = Audio { mail: link.mail.clone(), graph: None, known: HashMap::new() };
    let mut levels = Debounce::new(12, 40);
    // Un programa que abre varias sesiones seguidas cuenta como un solo cambio.
    let (mut sessions, mut devices) = (Debounce::new(80, 400), Debounce::new(150, 1_000));
    let mut backoff = Backoff::new(500, 30_000);
    let mut retry = Some(Instant::now());
    let mut sent: Option<Vec<Program>> = None;
    while let Some(batch) = link.next(earliest([levels.due(), sessions.due(), devices.due(), retry])) {
        // Al arrastrar llegan muchos seguidos; de cada programa solo importa el último.
        let mut volumes: Vec<(String, f32)> = Vec::new();
        let mut peaks = false;
        for msg in batch {
            match msg {
                Msg::Levels => levels.touch(),
                Msg::Sessions => sessions.touch(),
                Msg::Devices => devices.touch(),
                Msg::Volume(id, v) => { volumes.retain(|(i, _)| *i != id); volumes.push((id, v)); }
                Msg::Muted(id, muted) => {
                    for (id, v) in volumes.drain(..) { set_volume(audio.of(&id), v); }
                    set_muted(audio.of(&id), muted);
                    levels.touch();
                }
                Msg::Peaks => peaks = true,
            }
        }
        if !volumes.is_empty() { levels.touch(); }
        for (id, v) in volumes { set_volume(audio.of(&id), v); }
        if peaks { callback(MixerEvent::Peaks(audio.peaks())); }

        let mut read = levels.take();
        if devices.take() || retry.is_some_and(|r| Instant::now() >= r) {
            retry = match audio.rebuild() { Ok(()) => { backoff.reset(); None } Err(_) => Some(backoff.next()) };
            read = true;
        }
        if sessions.take() { audio.refresh(); read = true; }
        if read {
            let programs = group(&audio.tracks().map(|t| (t.app.clone(), t.level())).collect::<Vec<_>>());
            if sent.as_ref() != Some(&programs) {
                sent = Some(programs.clone());
                callback(MixerEvent::Programs(programs));
            }
        }
    }
}

/// Lo que se puede leer y cambiar de una sesión de audio.
trait Session {
    fn volume(&self) -> Option<f32>;
    fn muted(&self) -> Option<bool>;
    fn set_volume(&self, v: f32);
    fn set_muted(&self, muted: bool);
}
fn set_volume<'a, S: Session + 'a>(sessions: impl Iterator<Item = &'a S>, volume: f32) {
    if !volume.is_finite() { return; }
    let volume = volume.clamp(0.0, 1.0);
    for s in sessions {
        if s.volume() != Some(volume) { s.set_volume(volume); }
        if volume > 0.0 && s.muted() == Some(true) { s.set_muted(false); }
    }
}
fn set_muted<'a, S: Session + 'a>(sessions: impl Iterator<Item = &'a S>, muted: bool) {
    for s in sessions { if s.muted() != Some(muted) { s.set_muted(muted); } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Level { volume: f32, muted: bool, active: bool }

/// Una fila por programa. Si sus sesiones difieren, manda la más alta de las que suenan; en silencio, solo si lo están todas.
fn group(sessions: &[(Arc<App>, Level)]) -> Vec<Program> {
    let mut list: Vec<Program> = Vec::new();
    for (app, level) in sessions {
        let Level { volume, muted, active } = *level;
        match list.iter_mut().find(|p| p.id == app.id) {
            Some(p) => {
                p.volume = match (p.active, active) { (false, true) => volume, (true, false) => p.volume, _ => p.volume.max(volume) };
                p.active |= active;
                p.muted &= muted;
            }
            None => list.push(Program { id: app.id.clone(), name: app.name.clone(), icon: app.icon.clone(), volume, muted, active, system: app.id == SYSTEM }),
        }
    }
    list.sort_by_cached_key(|p| (p.system, p.name.to_lowercase(), p.id.clone()));
    list
}

struct Audio { mail: Mail<Msg>, graph: Option<Graph>, known: HashMap<String, Arc<App>> }
/// Todo lo que depende de las salidas presentes; se rehace entero cuando cambian.
struct Graph {
    // Orden de liberación: primero los avisos de sesiones, al final el enumerador.
    outputs: Vec<Output>,
    _notifier: Notifier,
}

impl Audio {
    fn rebuild(&mut self) -> Result<()> {
        self.graph = None;
        let notifier = Notifier::register(&self.mail)?;
        let list = unsafe { notifier.devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
        let outputs = (0..unsafe { list.GetCount()? }).filter_map(|i| Output::open(&unsafe { list.Item(i) }.ok()?, &self.mail).ok()).collect();
        self.graph = Some(Graph { outputs, _notifier: notifier });
        self.refresh();
        Ok(())
    }
    fn refresh(&mut self) {
        let Some(graph) = &mut self.graph else { return };
        for output in &mut graph.outputs { let _ = output.refresh(&self.mail, &mut self.known); }
        // Los iconos de lo que ya no suena no se guardan.
        self.known.retain(|_, app| Arc::strong_count(app) > 1);
    }
    fn tracks(&self) -> impl Iterator<Item = &Track> { self.graph.iter().flat_map(|g| &g.outputs).flat_map(|o| &o.tracks) }
    fn of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Track> { self.tracks().filter(move |t| t.app.id == id) }
    fn peaks(&self) -> Vec<(String, f32)> {
        let mut list: Vec<(String, f32)> = Vec::new();
        for t in self.tracks().filter(|t| t.active()) {
            let peak = t.meter.as_ref().and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0).clamp(0.0, 1.0);
            match list.iter_mut().find(|(id, _)| *id == t.app.id) { Some((_, p)) => *p = p.max(peak), None => list.push((t.app.id.clone(), peak)) }
        }
        list
    }
}

struct Notifier { devices: IMMDeviceEnumerator, client: IMMNotificationClient }
impl Notifier {
    fn register(mail: &Mail<Msg>) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = DeviceEvents(mail.clone()).into();
            devices.RegisterEndpointNotificationCallback(&client)?;
            Ok(Self { devices, client })
        }
    }
}
impl Drop for Notifier { fn drop(&mut self) { let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.client) }; } }

struct Output { manager: IAudioSessionManager2, created: IAudioSessionNotification, tracks: Vec<Track> }
impl Output {
    fn open(device: &IMMDevice, mail: &Mail<Msg>) -> Result<Self> {
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let created: IAudioSessionNotification = NewSession(mail.clone()).into();
            manager.RegisterSessionNotification(&created)?;
            Ok(Self { manager, created, tracks: Vec::new() })
        }
    }
    /// Además de listar, pedir el enumerador es lo que activa los avisos de sesiones nuevas.
    fn refresh(&mut self, mail: &Mail<Msg>, known: &mut HashMap<String, Arc<App>>) -> Result<()> {
        let all = unsafe { self.manager.GetSessionEnumerator()? };
        let mut old = std::mem::take(&mut self.tracks);
        for i in 0..unsafe { all.GetCount()? } {
            let Ok(control) = unsafe { all.GetSession(i) }.and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
            if unsafe { control.GetState() }.map_or(true, |s| s == AudioSessionStateExpired) { continue; }
            let Ok(key) = unsafe { control.GetSessionInstanceIdentifier() }.map(take_pwstr) else { continue };
            // Las conocidas conservan su aviso: volver a registrarlo en cada cambio sería gastar de más.
            let track = match old.iter().position(|t| t.key == key) {
                Some(at) => Ok(old.swap_remove(at)),
                None => Track::open(control, key, mail, known),
            };
            self.tracks.extend(track.ok());
        }
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.tracks.clear();
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.created) };
    }
}

struct Track { key: String, app: Arc<App>, control: IAudioSessionControl2, volume: ISimpleAudioVolume, meter: Option<IAudioMeterInformation>, events: IAudioSessionEvents }
impl Track {
    fn open(control: IAudioSessionControl2, key: String, mail: &Mail<Msg>, known: &mut HashMap<String, Arc<App>>) -> Result<Self> {
        unsafe {
            let app = identify(&control, known);
            let volume: ISimpleAudioVolume = control.cast()?;
            let meter = control.cast().ok();
            let events: IAudioSessionEvents = SessionEvents(mail.clone()).into();
            control.RegisterAudioSessionNotification(&events)?;
            Ok(Self { key, app, control, volume, meter, events })
        }
    }
    fn active(&self) -> bool { unsafe { self.control.GetState() }.is_ok_and(|s| s == AudioSessionStateActive) }
    fn level(&self) -> Level { Level { volume: Session::volume(self).unwrap_or(1.0), muted: self.muted().unwrap_or(false), active: self.active() } }
}
impl Drop for Track { fn drop(&mut self) { let _ = unsafe { self.control.UnregisterAudioSessionNotification(&self.events) }; } }
impl Session for Track {
    fn volume(&self) -> Option<f32> { unsafe { self.volume.GetMasterVolume() }.ok().map(|v| v.clamp(0.0, 1.0)) }
    fn muted(&self) -> Option<bool> { unsafe { self.volume.GetMute() }.ok().map(|m| m.as_bool()) }
    fn set_volume(&self, v: f32) { let _ = unsafe { self.volume.SetMasterVolume(v, std::ptr::null()) }; }
    fn set_muted(&self, muted: bool) { let _ = unsafe { self.volume.SetMute(muted, std::ptr::null()) }; }
}

fn identify(control: &IAudioSessionControl2, known: &mut HashMap<String, Arc<App>>) -> Arc<App> {
    let system = unsafe { control.IsSystemSoundsSession() } == S_OK;
    let source = if system { None } else { unsafe { control.GetProcessId() }.ok().and_then(Source::of) };
    let id = match &source {
        Some(source) => source.id(),
        None if system => SYSTEM.into(),
        // Un proceso que no se deja consultar: Windows incluye su ejecutable en el nombre de la sesión.
        None => unsafe { control.GetSessionIdentifier() }.map(take_pwstr).ok().and_then(|s| exe_in(&s)).unwrap_or_default(),
    };
    known.entry(id.clone()).or_insert_with(|| Arc::new(match source {
        Some(source) => source.describe(),
        None if system => App { id, name: "Sonidos del sistema".into(), icon: None },
        None => App { name: if id.is_empty() { "Programa".into() } else { id.trim_end_matches(".exe").into() }, id, icon: None },
    })).clone()
}
/// `{dispositivo}|\Device\HarddiskVolume3\ruta\programa.exe%b{...}` -> `programa.exe`.
fn exe_in(identifier: &str) -> Option<String> {
    let path = identifier.split_once('|')?.1.split("%b").next()?;
    path.rsplit('\\').next().filter(|n| !n.is_empty()).map(str::to_lowercase)
}

struct DeviceEvents(Mail<Msg>);
implement_decl! { impl DeviceEvents as DeviceEvents_Impl: [IMMNotificationClient] }
impl DeviceEvents { fn changed(&self) -> Result<()> { self.0.send(Msg::Devices); Ok(()) } }
impl IMMNotificationClient_Impl for DeviceEvents_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { self.changed() }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    // Se vigilan todas las salidas, así que cuál sea la predeterminada no cambia nada.
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}

struct NewSession(Mail<Msg>);
implement_decl! { impl NewSession as NewSession_Impl: [IAudioSessionNotification] }
impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> { self.0.send(Msg::Sessions); Ok(()) }
}

struct SessionEvents(Mail<Msg>);
implement_decl! { impl SessionEvents as SessionEvents_Impl: [IAudioSessionEvents] }
impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> { self.0.send(Msg::Levels); Ok(()) }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnStateChanged(&self, state: AudioSessionState) -> Result<()> {
        self.0.send(if state == AudioSessionStateExpired { Msg::Sessions } else { Msg::Levels });
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> { self.0.send(Msg::Sessions); Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn app(id: &str, name: &str) -> Arc<App> { Arc::new(App { id: id.into(), name: name.into(), icon: None }) }
    fn level(volume: f32, muted: bool, active: bool) -> Level { Level { volume, muted, active } }

    #[test]
    fn agrupa_por_programa_y_ordena() {
        let (web, game, sys) = (app("web.exe", "web"), app("juego.exe", "Juego"), app(SYSTEM, "Avisos"));
        let list = group(&[(sys, level(1.0, false, false)), (web.clone(), level(0.9, true, false)), (web.clone(), level(0.4, false, true)), (game, level(0.5, true, false)), (web, level(0.3, false, true))]);
        assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["juego.exe", "web.exe", SYSTEM]);
        assert_eq!((list[1].volume, list[1].muted, list[1].active), (0.4, false, true), "cuentan las que suenan");
        assert!(list[0].muted && !list[0].active && list[2].system);
        assert!(group(&[]).is_empty());
    }

    struct Fake { volume: Cell<f32>, muted: Cell<bool>, calls: RefCell<Vec<&'static str>> }
    impl Fake { fn new(volume: f32, muted: bool) -> Self { Self { volume: Cell::new(volume), muted: Cell::new(muted), calls: RefCell::default() } } }
    impl Session for Fake {
        fn volume(&self) -> Option<f32> { Some(self.volume.get()) }
        fn muted(&self) -> Option<bool> { Some(self.muted.get()) }
        fn set_volume(&self, v: f32) { self.volume.set(v); self.calls.borrow_mut().push("volumen"); }
        fn set_muted(&self, m: bool) { self.muted.set(m); self.calls.borrow_mut().push("silencio"); }
    }
    #[test]
    fn el_volumen_llega_a_todas_las_sesiones_y_quita_el_silencio() {
        let s = [Fake::new(0.2, true), Fake::new(0.8, false)];
        set_volume(s.iter(), 1.7);
        assert!(s.iter().all(|s| s.volume.get() == 1.0 && !s.muted.get()));
        s[0].muted.set(true);
        set_volume(s.iter(), 0.0);
        assert!(s[0].muted.get(), "bajar a cero no quita el silencio");
        set_volume(s.iter(), f32::NAN);
        assert_eq!(s[0].volume.get(), 0.0);
    }
    #[test]
    fn no_escribe_lo_que_ya_esta() {
        let s = [Fake::new(0.5, true)];
        set_muted(s.iter(), true);
        assert!(s[0].calls.borrow().is_empty());
        set_muted(s.iter(), false);
        set_volume(s.iter(), 0.5);
        assert_eq!(*s[0].calls.borrow(), ["silencio"]);
    }
    #[test]
    fn ejecutable_en_el_identificador() {
        assert_eq!(exe_in(r"{0.0.0}.{ab}|\Device\HarddiskVolume3\Juegos\Mi Juego.EXE%b{000}").as_deref(), Some("mi juego.exe"));
        assert_eq!(exe_in("raro"), None);
    }

    /// De punta a punta con la sesión muda de un proceso hijo; no toca la de ningún otro programa.
    /// `cargo test -- --ignored`, necesita una salida de audio.
    #[test]
    #[ignore]
    fn sigue_una_sesion_ajena() {
        use std::process::Command;
        use std::sync::mpsc::channel;
        use std::time::Duration;
        if std::env::var_os("ISLET_PRUEBA_MUDA").is_some() { return silent_child(); }
        let exe = std::env::current_exe().unwrap();
        let me = Source::File(exe.to_string_lossy().into()).id();
        let (tx, rx) = channel();
        let mixer = Mixer::start(Arc::new(move |e| { let _ = tx.send(e); }));
        let wait = |what: &str, ok: &dyn Fn(&MixerEvent) -> bool| {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                if rx.recv_timeout(Duration::from_secs(1)).is_ok_and(|e| ok(&e)) { println!("{what}: {} ms", start.elapsed().as_millis()); return; }
            }
            panic!("no llegó: {what}");
        };
        let mine = |e: &MixerEvent| match e { MixerEvent::Programs(l) => Some(l.iter().find(|p| p.id == me).cloned()), _ => None };
        wait("lista inicial", &|e| mine(e) == Some(None));
        let mut child = Command::new(exe).args(["sigue_una_sesion_ajena", "--ignored"]).env("ISLET_PRUEBA_MUDA", "1").spawn().unwrap();
        wait("aparece y suena", &|e| mine(e).flatten().is_some_and(|p| p.active));
        mixer.set_volume(&me, 0.5);
        wait("volumen propio", &|e| mine(e).flatten().is_some_and(|p| p.volume == 0.5));
        mixer.request_peaks();
        wait("nivel", &|e| matches!(e, MixerEvent::Peaks(l) if l.iter().any(|(id, _)| *id == me)));
        wait("silencio puesto desde fuera", &|e| mine(e).flatten().is_some_and(|p| p.muted));
        // Windows recuerda el volumen de cada programa: queda como estaba.
        mixer.set_volume(&me, 1.0);
        wait("quita el silencio", &|e| mine(e).flatten().is_some_and(|p| !p.muted && p.volume == 1.0));
        wait("calla", &|e| mine(e).flatten().is_some_and(|p| !p.active));
        wait("desaparece", &|e| mine(e) == Some(None));
        child.wait().unwrap();
    }
    /// Suena en silencio, se silencia al segundo, calla a los dos y termina a los tres.
    fn silent_child() {
        use windows::Win32::Media::Audio::{eConsole, IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED};
        let _com = crate::util::Com::enter(windows::Win32::System::Com::COINIT_MULTITHREADED);
        let pause = || std::thread::sleep(std::time::Duration::from_secs(1));
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole).unwrap().Activate(CLSCTX_ALL, None).unwrap();
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, client.GetMixFormat().unwrap(), None).unwrap();
            let render: IAudioRenderClient = client.GetService().unwrap();
            let frames = client.GetBufferSize().unwrap();
            render.GetBuffer(frames).unwrap();
            render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32).unwrap();
            client.Start().unwrap();
            pause();
            client.GetService::<ISimpleAudioVolume>().unwrap().SetMute(true, std::ptr::null()).unwrap();
            pause();
            client.Stop().unwrap();
            pause();
        }
    }
}
