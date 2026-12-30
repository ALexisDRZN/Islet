//! Notificaciones de Windows con `UserNotificationListener`, desde un .exe sin empaquetar.
//!
//! `NotificationChanged` exige identidad de paquete (falla con 0x80070490) y pedir la lista cuesta unos 25 ms de
//! CPU, demasiado para repetirlo cada segundo. Windows anota en el registro la hora de la última notificación de
//! cada app: ese cambio avisa sin sondeo. Como no está documentado, solo es una pista: también se consulta cada
//! 10 s y, si la pista falla, cada 2 s. Solo se lee el contenido de las que son nuevas.
//! El texto vive en memoria: nada se escribe en disco y `Debug` no lo muestra.
use crate::util::{event, join, signal, wait, Com, Handle};
use islet_core::Pixels;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::ApplicationModel::AppInfo;
use windows::Foundation::{Size, TypedEventHandler};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Win32::Foundation::{ERROR_SUCCESS, E_FAIL, HANDLE, SIZE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::System::Com::{CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{ResetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, ToastNotificationManager, ToastNotificationManagerForUser, ToastNotificationMode, UserNotification};

const LIMIT: Duration = Duration::from_secs(3);
/// Mientras no hay permiso, cada cuánto se mira si el usuario ya lo dio.
const NO_ACCESS: Duration = Duration::from_secs(5);
/// Sin tocar teclado ni ratón durante este tiempo, se consulta más despacio.
const IDLE_AFTER: Duration = Duration::from_secs(60);
/// Separación mínima entre consultas por la pista: una app que manda avisos en ráfaga no debe gastar CPU.
const GAP: Duration = Duration::from_millis(500);
const ICON: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Nunca se ha preguntado: ofrecer un botón que llame a `request_access`.
    NotAsked,
    Allowed,
    /// Solo se cambia en Configuración: ofrecer `open_settings`.
    Denied,
    /// Este Windows no tiene la función.
    Unavailable,
}

#[derive(Clone, PartialEq)]
pub struct Notification {
    pub id: u32,
    /// Identificador de la app (AUMID); vacío si Windows no lo da.
    pub aumid: String,
    pub app: String,
    pub icon: Option<Arc<Pixels>>,
    pub title: String,
    pub body: String,
    pub at: SystemTime,
}
impl std::fmt::Debug for Notification {
    /// Sin app ni texto, para que no acaben en un registro por descuido.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Notification({})", self.id) }
}

#[derive(Clone, Debug)]
pub enum NotificationEvent {
    Access(Access),
    /// Lista completa, la más nueva primero. Llega al empezar y cuando cambia.
    List(Vec<Arc<Notification>>),
    /// Una recién llegada, para el aviso temporal. No se manda en No molestar ni por las que ya estaban.
    Arrived(Arc<Notification>),
    /// No molestar o concentración activos.
    Quiet(bool),
}
pub type NotificationCallback = Arc<dyn Fn(NotificationEvent) + Send + Sync>;

enum Command { Dismiss(u32), Clear, Launch(u32) }

pub struct Notifications { tx: Sender<Command>, wake: Option<Arc<Handle>>, stop: Arc<AtomicBool>, thread: Option<JoinHandle<()>> }

impl Notifications {
    pub fn start(callback: NotificationCallback) -> Self {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let wake = event().ok().map(Arc::new);
        let thread = wake.clone().and_then(|wake| {
            let stop = stop.clone();
            thread::Builder::new().name("islet-notif".into()).spawn(move || {
                let _com = Com::enter(COINIT_MULTITHREADED);
                match UserNotificationListener::Current() {
                    Ok(listener) => Service::new(listener, callback, stop, wake).run(&rx),
                    Err(_) => callback(NotificationEvent::Access(Access::Unavailable)),
                }
            }).ok()
        });
        Self { tx, wake, stop, thread }
    }

    /// Pide permiso a Windows. **Solo tras un clic del usuario**, desde el hilo de la interfaz. No bloquea:
    /// la respuesta llega como `Access`.
    pub fn request_access(&self) -> Result<()> {
        let operation = UserNotificationListener::Current()?.RequestAccessAsync()?;
        let wake = self.wake.clone();
        thread::Builder::new().name("islet-permiso".into()).spawn(move || {
            // Puede tardar lo que tarde el usuario; el servicio también lo revisa por su cuenta.
            let _ = operation.join();
            if let Some(wake) = wake { signal(&wake); }
        }).map(|_| ()).map_err(|_| Error::from_hresult(E_FAIL))
    }
    /// La quita también del centro de notificaciones de Windows.
    pub fn dismiss(&self, id: u32) { self.send(Command::Dismiss(id)); }
    /// Vacía también el centro de notificaciones de Windows.
    pub fn clear(&self) { self.send(Command::Clear); }
    /// Abre la app que la envió. Windows no deja activar la notificación en sí, así que no va al mensaje concreto.
    pub fn launch(&self, id: u32) { self.send(Command::Launch(id)); }
    fn send(&self, command: Command) {
        let _ = self.tx.send(command);
        self.wake();
    }
    fn wake(&self) { if let Some(wake) = &self.wake { signal(wake); } }
}
impl Drop for Notifications {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
        join(&mut self.thread);
    }
}

/// Configuración > Privacidad > Notificaciones, donde se da o se quita el permiso.
pub fn open_settings() {
    in_shell_thread(|| shell_open(w!("ms-settings:privacy-notifications"), std::ptr::null_mut()));
}

/// Cada cuánto consultar.
#[derive(Default)]
struct Pace { hint_ready: bool, retries: u8, misses: u8 }
impl Pace {
    /// La pista puede llegar antes que la notificación: se mira enseguida y, si no está, una vez más.
    fn hinted(&mut self) { self.retries = 2; self.misses = 0; }
    fn refreshed(&mut self, arrived: bool) {
        if self.retries > 0 { self.retries = if arrived { 0 } else { self.retries - 1 }; }
        // Llegó algo sin pista. Una vez puede ser coincidencia; tres seguidas, que la pista ya no funciona.
        else if arrived { self.misses = self.misses.saturating_add(1); }
    }
    fn pause(&self, idle: Duration) -> Duration {
        let trust = self.hint_ready && self.misses < 3;
        Duration::from_millis(match (self.retries, trust, idle >= IDLE_AFTER) {
            (2.., _, _) => 150,
            (1, _, _) => 1_000,
            (_, true, false) => 10_000,
            (_, true, true) => 60_000,
            (_, false, false) => 2_000,
            (_, false, true) => 10_000,
        })
    }
}

/// Avisa cuando Windows anota la hora de una notificación. Solo se sabe que algo cambió; no se lee ningún valor.
struct Hint { key: HKEY, changed: Handle }
impl Hint {
    fn open() -> Option<Self> {
        let mut key = HKEY::default();
        let path = w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings");
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_NOTIFY, &mut key) } != ERROR_SUCCESS { return None; }
        let hint = match event() {
            Ok(changed) => Self { key, changed },
            Err(_) => { unsafe { let _ = RegCloseKey(key); } return None }
        };
        hint.arm().then_some(hint)
    }
    /// Cada aviso es de un solo uso.
    fn arm(&self) -> bool {
        unsafe {
            let _ = ResetEvent(self.changed.0);
            RegNotifyChangeKeyValue(self.key, true, REG_NOTIFY_CHANGE_LAST_SET, Some(self.changed.0), true) == ERROR_SUCCESS
        }
    }
}
impl Drop for Hint {
    fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.key); } }
}

struct Service {
    listener: UserNotificationListener,
    manager: Option<ToastNotificationManagerForUser>,
    mode_token: Option<i64>,
    callback: NotificationCallback,
    stop: Arc<AtomicBool>,
    wake: Arc<Handle>,
    access: Option<Access>,
    quiet: Option<bool>,
    list: Option<Vec<Arc<Notification>>>,
    apps: HashMap<String, (String, Option<Arc<Pixels>>)>,
    own: Option<String>,
}

impl Service {
    fn new(listener: UserNotificationListener, callback: NotificationCallback, stop: Arc<AtomicBool>, wake: Arc<Handle>) -> Self {
        let manager = ToastNotificationManager::GetDefault().ok();
        let handler = wake.clone();
        let mode_token = manager.as_ref().and_then(|m| m.NotificationModeChanged(&TypedEventHandler::new(move |_, _| { signal(&handler); Ok(()) })).ok());
        Self { listener, manager, mode_token, callback, stop, wake, access: None, quiet: None, list: None, apps: HashMap::new(), own: own_aumid() }
    }
    fn run(mut self, rx: &Receiver<Command>) {
        let mut hint = Hint::open();
        let mut pace = Pace { hint_ready: hint.is_some(), ..Default::default() };
        while !self.stop.load(Ordering::Acquire) {
            let arrived = self.refresh();
            let last = Instant::now();
            pace.refreshed(arrived);
            let pause = if self.access == Some(Access::Allowed) { pace.pause(idle_for()) } else { NO_ACCESS };
            let handles: Vec<HANDLE> = [self.wake.0].into_iter().chain(hint.as_ref().map(|h| h.changed.0)).collect();
            let waited = unsafe { WaitForMultipleObjects(&handles, false, pause.as_millis() as u32) };
            if waited == WAIT_FAILED { thread::sleep(Duration::from_secs(1)); }
            if waited.0 == WAIT_OBJECT_0.0 + 1 {
                pace.hinted();
                if !hint.as_ref().is_some_and(Hint::arm) { hint = None; pace.hint_ready = false; }
                // Ya rearmada, así que no se pierde nada. Una orden o el cierre cortan la espera.
                let left = GAP.saturating_sub(last.elapsed());
                if !left.is_zero() { unsafe { WaitForSingleObject(self.wake.0, left.as_millis() as u32); } }
            }
            // Antes de vaciar la cola: una orden que entre después vuelve a despertar.
            unsafe { let _ = ResetEvent(self.wake.0); }
            for command in rx.try_iter() { self.apply(command); }
        }
    }
    fn apply(&mut self, command: Command) {
        // Quitar de la lista solo si Windows lo aceptó; `refresh` informa el cambio enseguida.
        match command {
            Command::Dismiss(id) => { let _ = self.listener.RemoveNotification(id); }
            Command::Clear => { let _ = self.listener.ClearNotifications(); }
            Command::Launch(id) => {
                let aumid = self.list.iter().flatten().find(|n| n.id == id).map(|n| n.aumid.clone()).filter(|a| !a.is_empty());
                if let Some(aumid) = aumid { in_shell_thread(move || launch_app(&aumid)); }
            }
        }
    }
    /// True si llegó alguna nueva.
    fn refresh(&mut self) -> bool {
        let access = match self.listener.GetAccessStatus() {
            Ok(UserNotificationListenerAccessStatus::Allowed) => Access::Allowed,
            Ok(UserNotificationListenerAccessStatus::Denied) => Access::Denied,
            Ok(_) => Access::NotAsked,
            Err(_) => Access::Unavailable,
        };
        if self.access != Some(access) {
            self.access = Some(access);
            (self.callback)(NotificationEvent::Access(access));
        }
        if access != Access::Allowed {
            // Permiso retirado: se olvida todo.
            self.apps.clear();
            if self.list.take().is_some_and(|l| !l.is_empty()) { (self.callback)(NotificationEvent::List(Vec::new())); }
            return false;
        }
        let quiet = self.is_quiet();
        if self.quiet != Some(quiet) {
            self.quiet = Some(quiet);
            (self.callback)(NotificationEvent::Quiet(quiet));
        }
        // Un fallo pasajero conserva la lista anterior.
        let Ok(raw) = self.fetch() else { return false };
        let keys: Vec<Key> = raw.iter().map(|(key, _)| *key).collect();
        let known = self.list.as_deref().unwrap_or_default();
        let Some(plan) = diff(&known.iter().map(|n| (n.id, n.at)).collect::<Vec<_>>(), &keys, self.list.is_none()) else { return false };
        let known = known.to_vec();
        let any_new = self.list.is_some() && plan.iter().any(|s| matches!(s, Step::Read { .. }));
        let mut list = Vec::with_capacity(raw.len());
        let mut arrived = Vec::new();
        for ((key, notification), step) in raw.iter().zip(plan) {
            // Cada icono puede tardar: al cerrar no se espera por todos.
            if self.stop.load(Ordering::Acquire) { return false; }
            match step {
                Step::Keep(i) => list.push(known[i].clone()),
                Step::Read { announce } => {
                    let n = Arc::new(self.read(*key, notification));
                    if announce && !is_own(&n.aumid, self.own.as_deref()) { arrived.push(n.clone()); }
                    list.push(n);
                }
            }
        }
        // Las propias se quedan guardadas para no volver a leerlas, pero no se enseñan.
        let mut shown: Vec<_> = list.iter().filter(|n| !is_own(&n.aumid, self.own.as_deref())).cloned().collect();
        shown.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        self.list = Some(list);
        self.apps.retain(|aumid, _| self.list.iter().flatten().any(|n| n.aumid == *aumid));
        (self.callback)(NotificationEvent::List(shown));
        if !quiet { for n in arrived { (self.callback)(NotificationEvent::Arrived(n)); } }
        any_new
    }
    fn fetch(&self) -> Result<Vec<(Key, UserNotification)>> {
        let view = wait(self.listener.GetNotificationsAsync(NotificationKinds::Toast)?, LIMIT, &self.stop)?;
        Ok((0..view.Size()?).filter_map(|i| {
            let n = view.GetAt(i).ok()?;
            Some(((n.Id().ok()?, from_ticks(n.CreationTime().ok()?.universal_time)), n))
        }).collect())
    }
    fn is_quiet(&self) -> bool {
        let mode = self.manager.as_ref().and_then(|m| m.NotificationMode().ok());
        // Además: juego a pantalla completa o modo presentación.
        let shell = unsafe { SHQueryUserNotificationState() }.ok();
        mode.is_some_and(|m| m != ToastNotificationMode::Unrestricted) || matches!(shell, Some(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_QUIET_TIME))
    }
    fn read(&mut self, (id, at): Key, n: &UserNotification) -> Notification {
        let info = n.AppInfo().ok();
        let aumid = info.as_ref().and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string_lossy()).unwrap_or_default();
        let (app, icon) = match self.apps.get(&aumid) {
            Some(app) => app.clone(),
            None => {
                let app = self.describe(info.as_ref(), &aumid);
                // Sin identificador no se sabe si la próxima es de la misma app.
                if !aumid.is_empty() { self.apps.insert(aumid.clone(), app.clone()); }
                app
            }
        };
        let (title, body) = split(texts(n).unwrap_or_default());
        Notification { id, aumid, app, icon, title, body, at }
    }
    /// Nombre e icono. El Shell los tiene para apps de la Tienda y de escritorio; `AppInfo` queda de respaldo.
    fn describe(&self, info: Option<&AppInfo>, aumid: &str) -> (String, Option<Arc<Pixels>>) {
        let display = info.and_then(|i| i.DisplayInfo().ok());
        let item = shell_item(aumid).ok();
        let name = display.as_ref().and_then(|d| d.DisplayName().ok()).map(|s| s.to_string_lossy()).filter(|s| !s.trim().is_empty())
            .or_else(|| shell_name(item.as_ref()?).ok()).unwrap_or_default();
        let icon = item.and_then(|i| shell_icon(&i).ok()).or_else(|| self.logo(&display?).ok());
        (name, icon.map(Arc::new))
    }
    fn logo(&self, display: &windows::ApplicationModel::AppDisplayInfo) -> Result<Pixels> {
        let side = ICON as f32;
        let stream = wait(display.GetLogo(Size { Width: side, Height: side })?.OpenReadAsync()?, LIMIT, &self.stop)?;
        let decoder = wait(BitmapDecoder::CreateAsync(&stream)?, LIMIT, &self.stop)?;
        let transform = BitmapTransform::new()?;
        transform.SetScaledWidth(ICON)?;
        transform.SetScaledHeight(ICON)?;
        transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
        let pixels = wait(decoder.GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &transform,
            ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::ColorManageToSRgb)?, LIMIT, &self.stop)?;
        let data = pixels.DetachPixelData()?.to_vec();
        if data.len() != (ICON * ICON * 4) as usize { return Err(Error::from_hresult(E_FAIL)); }
        Ok(Pixels { width: ICON, height: ICON, data })
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let (Some(m), Some(token)) = (&self.manager, self.mode_token) { let _ = m.RemoveNotificationModeChanged(token); }
    }
}

/// Un identificador podría reutilizarse; con la hora de creación ya no hay duda.
type Key = (u32, SystemTime);
#[derive(Debug, PartialEq)]
enum Step { Keep(usize), Read { announce: bool } }

/// Qué hacer con cada notificación de ahora. None si nada cambió.
fn diff(known: &[Key], now: &[Key], first: bool) -> Option<Vec<Step>> {
    let steps: Vec<Step> = now.iter().map(|key| known.iter().position(|k| k == key).map_or(Step::Read { announce: !first }, Step::Keep)).collect();
    let same = !first && known.len() == now.len() && steps.iter().all(|s| matches!(s, Step::Keep(_)));
    (!same).then_some(steps)
}

fn texts(n: &UserNotification) -> Result<Vec<String>> {
    let visual = n.Notification()?.Visual()?;
    let binding = visual.GetBinding(&KnownNotificationBindings::ToastGeneric()?).or_else(|_| visual.Bindings()?.GetAt(0))?;
    let elements = binding.GetTextElements()?;
    Ok((0..elements.Size()?).filter_map(|i| elements.GetAt(i).ok()?.Text().ok()).map(|s| s.to_string_lossy()).collect())
}
/// El primer texto es el título; el resto, el cuerpo. Se recorta: es para una isla, no para leer un correo entero.
fn split(texts: Vec<String>) -> (String, String) {
    let mut texts = texts.iter().map(|t| t.trim()).filter(|t| !t.is_empty());
    let title = texts.next().unwrap_or_default().chars().take(200).collect();
    let body = texts.collect::<Vec<_>>().join("\n").chars().take(1000).collect();
    (title, body)
}
/// Intervalos de 100 ns desde 1601.
fn from_ticks(ticks: i64) -> SystemTime {
    const TO_UNIX: i64 = 116_444_736_000_000_000;
    SystemTime::UNIX_EPOCH + Duration::from_nanos((ticks.saturating_sub(TO_UNIX).max(0) as u64).saturating_mul(100))
}
fn is_own(aumid: &str, own: Option<&str>) -> bool {
    let islet = aumid.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("islet")) && matches!(aumid.as_bytes().get(5), None | Some(b'.' | b'_'));
    islet || own.is_some_and(|o| !o.is_empty() && o.eq_ignore_ascii_case(aumid))
}
fn own_aumid() -> Option<String> {
    unsafe {
        let text = GetCurrentProcessExplicitAppUserModelID().ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        id
    }
}
fn idle_for() -> Duration {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() { return Duration::ZERO; }
        Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime) as u64)
    }
}

/// El elemento de la carpeta Aplicaciones con ese AUMID; falla si no hay ninguno.
fn shell_item(aumid: &str) -> Result<IShellItem> {
    if aumid.is_empty() { return Err(Error::from_hresult(E_FAIL)); }
    unsafe { SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, &HSTRING::from(aumid)) }
}
fn shell_name(item: &IShellItem) -> Result<String> {
    unsafe {
        let text = item.GetDisplayName(SIGDN_NORMALDISPLAY)?;
        let name = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0 as *const _));
        Ok(name)
    }
}
fn shell_icon(item: &IShellItem) -> Result<Pixels> {
    use windows::core::Interface;
    unsafe {
        let bitmap = item.cast::<IShellItemImageFactory>()?.GetImage(SIZE { cx: ICON as i32, cy: ICON as i32 }, SIIGBF_ICONONLY)?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels.ok_or_else(|| Error::from_hresult(E_FAIL))
    }
}
unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) == 0 { return None; }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) { return None; }
        let mut header = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut data = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, height as u32, Some(data.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines != height { return None; }
        fix_alpha(&mut data);
        Some(Pixels { width: width as u32, height: height as u32, data })
    }
}
/// Iconos viejos sin canal alfa: opacos. Y si vinieran sin premultiplicar, se premultiplican.
fn fix_alpha(data: &mut [u8]) {
    let pixels = data.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        for p in pixels { p[3] = 255; }
    } else if pixels.iter().any(|p| p[..3].iter().any(|c| *c > p[3])) {
        for [b, g, r, a] in pixels { for c in [b, g, r] { *c = (*c as u32 * *a as u32 / 255) as u8; } }
    }
}

/// El Shell quiere un apartamento STA y puede tardar: va en un hilo de usar y tirar.
fn in_shell_thread(work: impl FnOnce() + Send + 'static) {
    let _ = thread::Builder::new().name("islet-abrir".into()).spawn(move || {
        let _com = Com::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        work();
    });
}
fn launch_app(aumid: &str) {
    // Por PIDL y no por texto: el AUMID nunca se interpreta como ruta ni como argumento.
    let Ok(item) = shell_item(aumid) else { return };
    unsafe {
        if let Ok(list) = SHGetIDListFromObject(&item) {
            shell_open(PCWSTR::null(), list.cast());
            CoTaskMemFree(Some(list as *const _));
        }
    }
}
fn shell_open(file: PCWSTR, list: *mut std::ffi::c_void) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | if list.is_null() { 0 } else { SEE_MASK_IDLIST },
        lpFile: file, lpIDList: list, nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { let _ = ShellExecuteExW(&mut info); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(s: u64) -> SystemTime { SystemTime::UNIX_EPOCH + Duration::from_secs(s) }

    #[test]
    fn detecta_solo_lo_nuevo() {
        let (a, b, c) = ((1, at(1)), (2, at(2)), (3, at(3)));
        assert_eq!(diff(&[], &[a, b], true), Some(vec![Step::Read { announce: false }, Step::Read { announce: false }]), "al empezar no se avisa");
        assert_eq!(diff(&[], &[], true), Some(vec![]), "la primera lista se manda aunque esté vacía");
        assert_eq!(diff(&[a, b], &[b, a], false), None, "el orden no importa");
        assert_eq!(diff(&[a, b], &[b, c], false), Some(vec![Step::Keep(1), Step::Read { announce: true }]));
        assert_eq!(diff(&[a, b], &[b], false), Some(vec![Step::Keep(1)]));
        assert_eq!(diff(&[a], &[(1, at(9))], false), Some(vec![Step::Read { announce: true }]), "mismo número, otra notificación");
    }
    #[test]
    fn separa_titulo_y_cuerpo() {
        let s = |t: &[&str]| split(t.iter().map(|s| s.to_string()).collect());
        assert_eq!(s(&[" Hola ", "", "uno", "dos"]), ("Hola".into(), "uno\ndos".into()));
        assert_eq!(s(&[]), (String::new(), String::new()));
        assert_eq!(s(&["", &"ñ".repeat(5000)]).0.chars().count(), 200);
    }
    #[test]
    fn se_ignora_a_si_misma() {
        assert!(is_own("Islet", None) && is_own("islet.app", None) && is_own("Otra.Cosa", Some("otra.cosa")));
        assert!(!is_own("IsletMaker", None) && !is_own("", Some("")) && !is_own("ñandú", None));
    }
    #[test]
    fn fechas() {
        assert_eq!(from_ticks(116_444_736_000_000_000 + 10_000_000), at(1));
        assert_eq!(from_ticks(i64::MIN), at(0));
    }
    #[test]
    fn consulta_poco_si_la_pista_funciona() {
        let (busy, idle) = (Duration::ZERO, Duration::from_secs(600));
        let ms = |p: &Pace, i| p.pause(i).as_millis();
        let mut p = Pace { hint_ready: true, ..Default::default() };
        assert_eq!((ms(&p, busy), ms(&p, idle)), (10_000, 60_000));
        p.hinted();
        assert_eq!(ms(&p, idle), 150);
        p.refreshed(false);
        assert_eq!(ms(&p, idle), 1_000);
        p.refreshed(true);
        assert_eq!(ms(&p, busy), 10_000);
        for _ in 0..3 { p.refreshed(true); }
        assert_eq!((ms(&p, busy), ms(&p, idle)), (2_000, 10_000), "la pista dejó de servir");
        p.hinted();
        p.refreshed(true);
        assert_eq!(ms(&p, busy), 10_000, "y volvió");
        assert_eq!(ms(&Pace::default(), busy), 2_000);
    }
    #[test]
    fn encuentra_apps_por_identificador() {
        let _com = Com::enter(COINIT_MULTITHREADED);
        // PowerShell viene con Windows. No se abre, solo se localiza.
        let item = shell_item(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe").unwrap();
        let icon = shell_icon(&item).unwrap();
        assert!(icon.data.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        assert!(!shell_name(&item).unwrap().is_empty());
        let list = unsafe { SHGetIDListFromObject(&item) }.unwrap();
        unsafe { CoTaskMemFree(Some(list as *const _)) };
        for bad in ["", "no.existe.jamas", r"..\..\Windows", r"C:\Windows\System32\cmd.exe"] { assert!(shell_item(bad).is_err(), "{bad}"); }
    }
    #[test]
    fn debug_no_revela_el_contenido() {
        let n = Notification { id: 7, aumid: "app.secreta".into(), app: "Secreta".into(), icon: None, title: "clave".into(), body: "1234".into(), at: at(0) };
        assert_eq!(format!("{:?}", NotificationEvent::Arrived(Arc::new(n))), "Arrived(Notification(7))");
    }
    #[test]
    fn corrige_el_alfa() {
        let mut opaque = [1, 2, 3, 0, 4, 5, 6, 0];
        fix_alpha(&mut opaque);
        assert_eq!(opaque, [1, 2, 3, 255, 4, 5, 6, 255]);
        let mut straight = [200, 0, 0, 100, 0, 0, 0, 0];
        fix_alpha(&mut straight);
        assert_eq!(straight, [78, 0, 0, 100, 0, 0, 0, 0]);
        let mut good = [50, 0, 0, 100];
        fix_alpha(&mut good);
        assert_eq!(good, [50, 0, 0, 100]);
    }
}
