//! Los servicios de esta parte: cada uno vive solo mientras su función está activa o a la vista.
use super::{commands::Order, Found, HubNews, HubOut, Press};
use crate::services::{News, Post};
use islet_control::{power, Batteries, Brightness, Desktop, Mixer, Quiet, Radios, Vpns};
use islet_core::{Config, Modules};
use islet_plan::Plan;
use islet_watch::{App, Launcher, Observer, Watch};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, Arc}, thread::JoinHandle, time::{Duration, Instant}};

pub const NO_START: &str = "Esa función no pudo arrancar. Cierra Islet y vuelve a abrirlo.";
/// Al salir de su vista siguen un momento: volver enseguida no los reinicia, y una VPN que está marcando no se corta.
const LINGER: Duration = Duration::from_secs(8);
/// El buscador ya tiene leídos los programas y se vuelve a él a menudo.
const LINGER_SEARCH: Duration = Duration::from_secs(90);
const PEAKS: Duration = Duration::from_millis(48);
/// Cada cuánto se mira qué favoritos están abiertos, solo con Inicio a la vista.
const RUNNING: Duration = Duration::from_secs(4);

/// Lo que hace falta por lo que se está viendo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wants {
    pub mixer: bool,
    /// Niveles que se mueven con el sonido.
    pub peaks: bool,
    pub screens: bool,
    pub radios: bool,
    pub vpns: bool,
    pub devices: bool,
    pub launcher: bool,
    pub running: bool,
}

/// Un servicio que se enciende al necesitarlo y se apaga un rato después de dejar de hacerlo.
struct Slot<T> {
    on: Option<T>,
    unused: Option<Instant>,
}
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self { on: None, unused: None }
    }
}
impl<T> Slot<T> {
    /// Devuelve el que hay que soltar.
    fn keep(&mut self, want: bool, linger: Duration, now: Instant, start: impl FnOnce() -> T) -> Option<T> {
        if want {
            self.unused = None;
            self.on.get_or_insert_with(start);
        } else if self.on.is_some() && now - *self.unused.get_or_insert(now) >= linger {
            self.unused = None;
            return self.on.take();
        }
        None
    }
}

pub struct HubServices {
    post: Post,
    quiet: Option<Quiet>,
    desktop: Option<Desktop>,
    plan: Option<Plan>,
    watch: Option<Watch>,
    mixer: Slot<Mixer>,
    screens: Slot<Brightness>,
    radios: Slot<Radios>,
    vpns: Slot<Vpns>,
    devices: Slot<Batteries>,
    launcher: Slot<Launcher>,
    modules: Modules,
    offline: Option<bool>,
    wants: Wants,
    peaks_at: Instant,
    running_at: Option<Instant>,
    looking: Arc<AtomicBool>,
    leaving: Vec<JoinHandle<()>>,
}

impl HubServices {
    pub fn new(post: Post) -> Self {
        Self {
            post,
            quiet: None,
            desktop: None,
            plan: None,
            watch: None,
            mixer: Slot::default(),
            screens: Slot::default(),
            radios: Slot::default(),
            vpns: Slot::default(),
            devices: Slot::default(),
            launcher: Slot::default(),
            // Hasta la primera configuración no se vigila nada.
            modules: Modules { levels: false, downloads: false, jobs: false, caps_lock: false, layout: false, privacy: false, calls: false, devices: false, ready: false },
            offline: None,
            wants: Wants::default(),
            peaks_at: Instant::now(),
            running_at: None,
            looking: Arc::default(),
            leaving: Vec::new(),
        }
    }
    fn discard<T: Send + 'static>(&mut self, t: Option<T>) {
        let Some(t) = t else { return };
        self.leaving.retain(|h| !h.is_finished());
        self.leaving.extend(std::thread::Builder::new().name("islet-cierre".into()).spawn(move || drop(t)).ok());
    }
    fn to<E: 'static>(&self, f: fn(E) -> HubNews) -> Arc<dyn Fn(E) + Send + Sync> {
        let post = self.post.clone();
        Arc::new(move |e| post(News::Hub(f(e))))
    }

    /// Deja los servicios como dice la configuración. `islet_net::set_offline` ya tiene que estar puesto.
    pub fn sync(&mut self, c: &Config) {
        // Siempre: si Islet se cerró de golpe, son los que devuelven No molestar y los iconos a como estaban.
        if self.quiet.is_none() {
            self.quiet = Some(Quiet::start(self.to(HubNews::Quiet)));
        }
        if self.desktop.is_none() {
            self.desktop = Some(Desktop::start(self.to(HubNews::Desktop)));
        }
        if self.plan.is_none() {
            self.plan = Plan::start(self.to(HubNews::Plan)).ok();
        } else if self.offline == Some(true) && !c.offline {
            self.plan.iter().for_each(Plan::refresh_calendar);
        }
        self.offline = Some(c.offline);
        self.modules = c.modules;
        let m = &c.modules;
        let observers = [(Observer::Downloads, m.downloads), (Observer::Jobs, m.jobs), (Observer::CapsLock, m.caps_lock), (Observer::Layout, m.layout), (Observer::Privacy, m.privacy), (Observer::DiscordCall, m.calls)];
        if observers.iter().any(|o| o.1) {
            if self.watch.is_none() {
                self.watch = Some(Watch::start(self.to(HubNews::Watch)));
            }
            for (o, on) in observers {
                self.watch.iter().for_each(|w| w.set(o, on));
            }
        } else {
            let old = self.watch.take();
            self.discard(old);
        }
    }

    /// Enciende y apaga según lo que se está viendo. true: se apagó el del brillo, y con él lo que sabía de los monitores.
    pub fn attend(&mut self, w: Wants, favorites: &[PathBuf]) -> bool {
        let now = Instant::now();
        let was = std::mem::replace(&mut self.wants, w);
        let (mixer, screens, radios, vpns, devices, launcher) = (self.to(HubNews::Mixer), self.to(HubNews::Screens), self.to(HubNews::Radios), self.to(HubNews::Vpn), self.to(HubNews::Devices), self.to(HubNews::Launcher));
        let known = (self.screens.on.is_some(), self.vpns.on.is_some());
        let old = self.mixer.keep(w.mixer, LINGER, now, || Mixer::start(mixer));
        self.discard(old);
        let old = self.screens.keep(w.screens || self.modules.levels, LINGER, now, || Brightness::start(screens));
        let blind = old.is_some();
        self.discard(old);
        let old = self.radios.keep(w.radios, LINGER, now, || Radios::start(radios));
        self.discard(old);
        let old = self.vpns.keep(w.vpns, LINGER, now, || Vpns::start(vpns));
        self.discard(old);
        let old = self.devices.keep(w.devices || self.modules.devices, LINGER, now, || Batteries::start(devices));
        self.discard(old);
        let old = self.launcher.keep(w.launcher, LINGER_SEARCH, now, || Launcher::start(launcher));
        self.discard(old);
        // Al llegar a la vista, lo que no avisa de sus cambios se vuelve a preguntar.
        if (w.radios && !was.radios) || (w.launcher && !was.launcher) {
            (self.post)(News::Hub(HubNews::IconsOff(islet_control::icons_hidden_by_user())));
        }
        if w.screens && !was.screens && known.0 {
            self.screens.on.iter().for_each(Brightness::refresh);
        }
        if w.vpns && !was.vpns && known.1 {
            self.vpns.on.iter().for_each(Vpns::refresh);
        }
        if w.peaks && now - self.peaks_at >= PEAKS {
            self.peaks_at = now;
            self.mixer.on.iter().for_each(Mixer::request_peaks);
        }
        if !w.running {
            self.running_at = None;
        } else if self.running_at.is_none_or(|t| now - t >= RUNNING) && !self.looking.swap(true, Ordering::SeqCst) {
            self.running_at = Some(now);
            let (post, busy, list) = (self.post.clone(), self.looking.clone(), favorites.to_vec());
            let _ = std::thread::Builder::new().name("islet-abiertos".into()).spawn(move || {
                let open = running(&list);
                busy.store(false, Ordering::SeqCst);
                post(News::Hub(HubNews::Running(open)));
            });
        }
        blind
    }

    /// Los programas de esta PC, si el buscador está encendido y ya los leyó.
    pub fn programs(&self) -> Option<Arc<Vec<App>>> {
        self.launcher.on.as_ref().map(Launcher::apps)
    }
    /// Lo que se puede responder ya; los iconos que falten llegan después.
    pub fn answers(&self, text: &str, orders: &[Order], limit: usize) -> Vec<Found> {
        let Some(l) = &self.launcher.on else { return Vec::new() };
        let commands: Vec<_> = orders.iter().map(Order::to_command).collect();
        l.query(text, &commands, self.offline != Some(true), limit)
            .into_iter()
            .map(|a| {
                let icon = if let islet_watch::Kind::App { id } = &a.kind { l.icon(id) } else { None };
                (a, icon)
            })
            .collect()
    }
    pub fn new_note(&self, text: String) -> Option<u64> {
        self.plan.as_ref().map(|p| p.create_note(text))
    }
    pub fn paste_link(&self, link: &str) -> Result<(), String> {
        let p = self.plan.as_ref().ok_or("La agenda no pudo arrancar. Cierra Islet y vuelve a abrirlo.")?;
        p.add_calendar_link(link).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Err: lo que hay que contarle al usuario.
    pub fn obey(&mut self, o: HubOut) -> Result<(), String> {
        if let HubOut::Power(order) = o {
            let post = self.post.clone();
            power(order, move |m| post(News::Hub(HubNews::Power(m))));
            return Ok(());
        }
        let (quiet, desktop, plan) = (self.quiet.as_ref(), self.desktop.as_ref(), self.plan.as_ref());
        let done = match o {
            HubOut::ProgramVolume(id, v) => self.mixer.on.as_ref().map(|m| m.set_volume(&id, v)),
            HubOut::ProgramMute(id, on) => self.mixer.on.as_ref().map(|m| m.set_muted(&id, on)),
            HubOut::Level(id, v) => self.screens.on.as_ref().map(|s| s.set(&id, v)),
            HubOut::ScanScreens => self.screens.on.as_ref().map(Brightness::scan_external),
            HubOut::Wifi(on) => self.radios.on.as_ref().map(|r| r.set_wifi(on)),
            HubOut::Bluetooth(on) => self.radios.on.as_ref().map(|r| r.set_bluetooth(on)),
            HubOut::Airplane(on) => self.radios.on.as_ref().map(|r| r.set_airplane(on)),
            HubOut::Vpn(id, on) => self.vpns.on.as_ref().map(|v| if on { v.connect(&id) } else { v.disconnect(&id) }),
            HubOut::RadioSettings => {
                islet_control::open_radio_settings();
                Some(())
            }
            HubOut::VpnSettings => {
                islet_control::open_vpn_settings();
                Some(())
            }
            HubOut::Quiet(span) => quiet.map(|q| q.on(span)),
            HubOut::QuietOff => quiet.map(Quiet::off),
            HubOut::Clean(on) => desktop.map(|d| d.set_clean(on)),

            HubOut::EditNote(id, text) => plan.map(|p| p.edit_note(id, text)),
            HubOut::PinNote(id, on) => plan.map(|p| p.pin_note(id, on)),
            HubOut::DeleteNote(id) => plan.map(|p| p.delete_note(id)),
            HubOut::UndoNote(id) => plan.map(|p| p.undo_delete_note(id)),
            HubOut::Pomodoro(b) => plan.map(|p| match b {
                Press::Start => p.start_pomodoro(),
                Press::Pause => p.pause_pomodoro(),
                Press::Next => p.skip_pomodoro(),
                Press::Reset => p.reset_pomodoro(),
            }),
            HubOut::PomodoroSettings(s) => plan.map(|p| p.set_pomodoro(s)),
            HubOut::Stopwatch(b) => plan.map(|p| match b {
                Press::Start => p.start_stopwatch(),
                Press::Pause => p.pause_stopwatch(),
                Press::Next => p.lap_stopwatch(),
                Press::Reset => p.reset_stopwatch(),
            }),
            HubOut::AddAlarm(s) => plan.map(|p| _ = p.add_alarm(s)),
            HubOut::ChangeAlarm(id, s) => plan.map(|p| p.change_alarm(id, s)),
            HubOut::EnableAlarm(id, on) => plan.map(|p| p.enable_alarm(id, on)),
            HubOut::DeleteAlarm(id) => plan.map(|p| p.delete_alarm(id)),
            HubOut::SnoozeAlarm(id) => plan.map(|p| p.snooze_alarm(id, 5)),
            HubOut::DismissAlarm(id) => plan.map(|p| p.dismiss_alarm(id)),
            HubOut::Ring(on) => {
                ring(on);
                Some(())
            }
            HubOut::AddCalendar(path) => plan.map(|p| _ = p.add_calendar_file(path)),
            HubOut::RemoveCalendar(id) => plan.map(|p| p.remove_calendar(id)),
            HubOut::RefreshCalendar => plan.map(Plan::refresh_calendar),

            HubOut::OpenApp(id) => self.launcher.on.as_ref().map(|l| l.open(&id)),
            HubOut::Shell(c) => return c.run().map_err(Into::into),
            HubOut::ForgetUsage => {
                // Vale igual sin haber abierto la barra: se arranca, lo olvida y se apaga solo.
                let cb = self.to(HubNews::Launcher);
                self.launcher.on.get_or_insert_with(|| Launcher::start(cb)).forget_usage();
                Some(())
            }
            HubOut::Join(url) => {
                crate::os::launch(&url);
                Some(())
            }
            HubOut::Bring(w) => return if islet_watch::front::bring(w) { Ok(()) } else { Err("Esa ventana ya no está.".into()) },
            HubOut::Discord => return islet_watch::privacy::show_discord().map_err(Into::into),
            // Estas necesitan contestarle a la app: las atiende la ventana.
            HubOut::Power(_) | HubOut::NewNote(_) | HubOut::WidgetNote { .. } | HubOut::PasteLink | HubOut::Ask(_) => Some(()),
        };
        done.ok_or_else(|| NO_START.into())
    }

    /// Se cierra la sesión de Windows: lo que hay que deshacer o guardar se hace ya, en este hilo.
    pub fn let_go(&mut self) {
        (self.quiet, self.desktop, self.plan) = (None, None, None);
    }
    pub fn close(&mut self) -> Vec<JoinHandle<()>> {
        ring(false);
        let (a, b, c, d) = (self.quiet.take(), self.desktop.take(), self.plan.take(), self.watch.take());
        self.discard(a);
        self.discard(b);
        self.discard(c);
        self.discard(d);
        let (a, b, c, d, e, f) = (self.mixer.on.take(), self.screens.on.take(), self.radios.on.take(), self.vpns.on.take(), self.devices.on.take(), self.launcher.on.take());
        self.discard(a);
        self.discard(b);
        self.discard(c);
        self.discard(d);
        self.discard(e);
        self.discard(f);
        std::mem::take(&mut self.leaving)
    }
}

/// El sonido de alarma de Windows, repetido hasta que se apague.
fn ring(on: bool) {
    use windows::{core::HSTRING, Win32::{Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT}, System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_ICONEXCLAMATION}};
    static RINGING: AtomicBool = AtomicBool::new(false);
    unsafe {
        if on {
            let dir = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            let file = Path::new(&dir).join(r"Media\Alarm01.wav");
            RINGING.store(true, Ordering::SeqCst);
            if !PlaySoundW(&HSTRING::from(file.as_os_str()), None, SND_FILENAME | SND_ASYNC | SND_LOOP | SND_NODEFAULT).as_bool() {
                let _ = MessageBeep(MB_ICONEXCLAMATION);
            }
        } else if RINGING.swap(false, Ordering::SeqCst) {
            let _ = PlaySoundW(None, None, SND_ASYNC);
        }
    }
}

/// Los favoritos que tienen un proceso abierto.
fn running(list: &[PathBuf]) -> HashSet<PathBuf> {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let wanted: HashMap<String, &PathBuf> = list.iter().map(|p| (low(&target(p)), p)).collect();
    let names: HashSet<String> = wanted.keys().map(|p| low(Path::new(Path::new(p).file_name().unwrap_or_default()))).collect();
    // Abrir un proceso cuesta más que leer su nombre: solo los que podrían ser.
    let alive = islet_watch::programs::processes().into_iter().filter(|p| names.contains(&p.1.to_lowercase()));
    alive.filter_map(|p| islet_watch::programs::identity(p.0)).filter_map(|i| wanted.get(&i.0.to_lowercase()).map(|p| (*p).clone())).collect()
}
/// A dónde lleva un acceso directo.
fn target(p: &Path) -> PathBuf {
    use windows::{core::{Interface, HSTRING}, Win32::{System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ}, UI::Shell::{IShellLinkW, ShellLink}}};
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
        return p.into();
    }
    let read = || -> windows::core::Result<PathBuf> {
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.cast::<IPersistFile>()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ)?;
            let mut b = [0u16; 1024];
            l.GetPath(&mut b, std::ptr::null_mut(), 0)?;
            let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
            Ok(String::from_utf16_lossy(&b[..n]).into())
        }
    };
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let r = read();
        if com {
            CoUninitialize();
        }
        r.unwrap_or_else(|_| p.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn un_servicio_se_queda_un_rato() {
        let (mut s, t) = (Slot::<u8>::default(), Instant::now());
        let at = |n| t + Duration::from_secs(n);
        assert_eq!((s.keep(true, LINGER, at(0), || 1), s.on), (None, Some(1)));
        assert_eq!(s.keep(false, LINGER, at(1), || 2), None);
        assert_eq!(s.keep(true, LINGER, at(5), || 3), None);
        assert_eq!(s.on, Some(1), "volver enseguida no lo reinicia");
        assert_eq!(s.keep(false, LINGER, at(6), || 4), None);
        assert_eq!(s.keep(false, LINGER, at(15), || 5), Some(1));
        assert!(s.on.is_none() && s.keep(false, LINGER, at(16), || 6).is_none());
    }
    #[test]
    fn favoritos_abiertos() {
        let me = std::env::current_exe().unwrap();
        let other = me.with_file_name("no-esta-abierto.exe");
        assert_eq!(running(&[me.clone(), other]), HashSet::from([me]));
    }
}
