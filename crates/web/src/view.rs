//! WebView2: creación privada, reglas de seguridad y avisos hacia la ventana.
//!
//! `webview2-com` usa otra versión de `windows`, así que sus HWND, RECT e interfaces son tipos distintos con la
//! misma forma en memoria. Los puentes están todos en `interop`.
use crate::{address, layout::{shortcut, Shortcut}, site::{self, Site}, WebError};
use interop::{cast, flag, text, wide};
use std::{cell::Cell, path::{Path, PathBuf}, rc::Rc};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
};

mod interop {
    use super::*;
    use windows::core::{IUnknown, Interface, GUID};

    /// Interfaz COM de `webview2-com` con su identificador, tomado de sus enlaces.
    pub trait Com {
        const IID: u128 = 0;
    }
    macro_rules! com { ($($t:ident $(= $iid:literal)?),+ $(,)?) => { $(impl Com for $t { $(const IID: u128 = $iid;)? })+ } }
    com! {
        ICoreWebView2, ICoreWebView2Environment, ICoreWebView2Controller, ICoreWebView2Settings, ICoreWebView2PermissionRequestedEventArgs,
        ICoreWebView2_3 = 0xa0d6df20_3b92_416d_aa0c_437a9c727857,
        ICoreWebView2_4 = 0x20d02d59_6df2_42dc_bd06_f98a694b1302,
        ICoreWebView2_13 = 0xf75f09a8_667e_4983_88d6_c8773f315e84,
        ICoreWebView2_18 = 0x7a626017_28be_49b2_b865_3ba2b3522d90,
        ICoreWebView2Environment10 = 0xee0eb9df_6f12_46ce_b53f_3f47b9c928e0,
        ICoreWebView2Settings4 = 0xcb56846c_4168_4d53_b04f_03b6d6796ff2,
        ICoreWebView2Settings8 = 0x9e6b0e8f_86ad_4e81_8147_a9b5edb68650,
        ICoreWebView2PermissionRequestedEventArgs3 = 0xe61670bc_3dce_4177_86d2_c629ae3cb6ac,
    }
    /// `QueryInterface`. None si esta versión de WebView2 no la tiene.
    pub fn cast<S: Com, T: Com>(from: &S) -> Option<T> {
        const { assert!(size_of::<S>() == size_of::<usize>() && size_of::<T>() == size_of::<usize>() && T::IID != 0) };
        // SAFETY: `Com` solo lo cumplen punteros COM no nulos de un puntero de tamaño (comprobado arriba), y
        // `query` devuelve una referencia propia de la interfaz pedida.
        unsafe {
            let raw: *mut core::ffi::c_void = std::mem::transmute_copy(from);
            let mut out = std::ptr::null_mut();
            IUnknown::from_raw_borrowed(&raw)?.query(&GUID::from_u128(T::IID), &mut out).ok().ok()?;
            (!out.is_null()).then(|| std::mem::transmute_copy(&out))
        }
    }
    /// Mismo valor visto con el tipo equivalente de la otra versión de `windows`.
    ///
    /// # Safety
    /// `A` y `B` deben ser la misma estructura `repr(C)`.
    pub unsafe fn same<A: Copy, B: Copy>(a: A) -> B {
        const { assert!(size_of::<A>() == size_of::<B>() && align_of::<A>() == align_of::<B>()) };
        std::mem::transmute_copy(&a)
    }
    pub fn wide(s: &str) -> CoTaskMemPWSTR<'static> {
        CoTaskMemPWSTR::from(s)
    }
    /// Lee una propiedad de texto; vacío si falla.
    macro_rules! text { ($o:expr, $m:ident) => {{ let mut p = Default::default(); #[allow(unused_unsafe)] match unsafe { $o.$m(&mut p) } { Ok(()) => webview2_com::take_pwstr(p), Err(_) => String::new() } }} }
    macro_rules! flag { ($o:expr, $m:ident) => {{ let mut b = Default::default(); #[allow(unused_unsafe)] let ok = unsafe { $o.$m(&mut b) }.is_ok(); ok && b.as_bool() }} }
    pub(super) use {flag, text};

    /// Archivo de salida como el `IStream` que espera `CapturePreview`. El segundo argumento solo fija el tipo.
    pub unsafe fn stream_like<T, E>(path: &Path, _: unsafe fn(&ICoreWebView2WebResourceResponse) -> std::result::Result<T, E>) -> Option<T> {
        use windows::Win32::{System::Com::{STGM_CREATE, STGM_WRITE}, UI::Shell::SHCreateStreamOnFileEx};
        const { assert!(size_of::<T>() == size_of::<usize>()) };
        let s = SHCreateStreamOnFileEx(&windows::core::HSTRING::from(path), (STGM_CREATE | STGM_WRITE).0, 0x80, true, None).ok()?;
        Some(std::mem::transmute_copy(&s.into_raw()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    Camera,
    Location,
    Clipboard,
    ManyDownloads,
}
impl Permission {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Microphone => "quiere usar tu micrófono",
            Self::Camera => "quiere usar tu cámara",
            Self::Location => "quiere saber tu ubicación",
            Self::Clipboard => "quiere leer lo que tienes copiado",
            Self::ManyDownloads => "quiere descargar varios archivos",
        }
    }
}
enum Policy {
    Ask(Permission),
    Deny,
    /// Lo decide WebView2 (reproducción automática: con sonido, solo tras un clic).
    Leave,
}
fn policy(kind: COREWEBVIEW2_PERMISSION_KIND) -> Policy {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Policy::Ask(Permission::Microphone),
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Policy::Ask(Permission::Camera),
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Policy::Ask(Permission::Location),
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Policy::Ask(Permission::Clipboard),
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => Policy::Ask(Permission::ManyDownloads),
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => Policy::Leave,
        // Notificaciones, sensores, fuentes, MIDI, escribir archivos, manejar ventanas y lo que inventen después.
        _ => Policy::Deny,
    }
}

/// Permiso en espera. Si se suelta sin contestar, queda negado.
pub struct Ask {
    pub kind: Permission,
    pub origin: String,
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
}
impl Ask {
    pub fn answer(mut self, allow: bool) {
        self.finish(allow);
    }
    fn finish(&mut self, allow: bool) {
        if let Some(d) = self.deferral.take() {
            // SAFETY: objetos COM vivos, en su hilo.
            unsafe {
                let _ = self.args.SetState(if allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY });
                let _ = d.Complete();
            }
        }
    }
}
impl Drop for Ask {
    fn drop(&mut self) {
        self.finish(false);
    }
}

pub enum ViewEvent {
    Ready(Rc<View>),
    Failed(WebError),
    /// Empezó a cargar una página; el número distingue a esta carga de otra que se cancela.
    Started(u64),
    Finished(u64),
    /// Cambió la dirección, el historial o la pantalla completa: volver a leerlos.
    Changed,
    Open(String),
    Key(Shortcut),
    /// El foco sale de la página con Tab.
    FocusOut,
    Permission(Ask),
    Crashed,
    Suspended(bool),
    /// Ventana emergente de un sitio, ya enlazada con la página que la pidió.
    Popup(Rc<View>),
    PopupClosed,
    /// Dirección fuera del sitio, ya cancelada; el segundo dato dice si la pidió el usuario con un clic.
    Outside(String, bool),
    /// Se canceló una descarga peligrosa.
    NoDownload,
}
/// Puede llamarse dentro de una llamada a WebView2: quien la reciba debe encolar, no actuar.
pub type ViewSink = Rc<dyn Fn(ViewEvent)>;

pub struct ViewOptions {
    pub data: PathBuf,
    pub runtime: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
    pub dark: bool,
    pub site: Option<Site>,
    pub on_browser: Rc<dyn Fn(u32)>,
}

pub struct View {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    downloads: Rc<Cell<u32>>,
    pub browser: u32,
}

/// Versión instalada de WebView2; None si falta.
pub fn runtime_version(folder: Option<&Path>) -> Option<String> {
    let mut v = Default::default();
    let folder = folder.map(|f| wide(&f.to_string_lossy())).unwrap_or_default();
    // SAFETY: `folder` vive durante la llamada; `take_pwstr` libera el resultado.
    unsafe { GetAvailableCoreWebView2BrowserVersionString(*folder.as_ref().as_pcwstr(), &mut v) }.ok()?;
    Some(take_pwstr(v)).filter(|v| !v.is_empty())
}

fn failure(e: &webview2_com::Error) -> WebError {
    // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND): no hay Runtime.
    const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
    match e {
        webview2_com::Error::WindowsError(e) if e.code().0 == NOT_FOUND => WebError::RuntimeMissing,
        webview2_com::Error::WindowsError(e) => WebError::Start(e.code().0),
        _ => WebError::Start(0),
    }
}

/// Empieza a crear la vista; el resultado llega como `Ready` o `Failed`.
pub fn create(parent: HWND, o: ViewOptions, sink: ViewSink) {
    if runtime_version(o.runtime.as_deref()).is_none() {
        return sink(ViewEvent::Failed(WebError::RuntimeMissing));
    }
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: todavía no la comparte nadie. `true` = los informes de fallos no se mandan a Microsoft.
    unsafe { options.set_is_custom_crash_reporting_enabled(true) };
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let (data, runtime) = (wide(&o.data.to_string_lossy()), o.runtime.as_ref().map(|r| wide(&r.to_string_lossy())).unwrap_or_default());
    let s = sink.clone();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, env| {
        if let Err(e) = r.map_err(webview2_com::Error::from) {
            s(ViewEvent::Failed(failure(&e)));
        } else if let Some(env) = env {
            create_controller(parent, &env, Rc::new(o), s);
        } else {
            s(ViewEvent::Failed(WebError::Start(0)));
        }
        Ok(())
    }));
    // SAFETY: los textos viven durante la llamada, que los copia.
    let r = unsafe { CreateCoreWebView2EnvironmentWithOptions(*runtime.as_ref().as_pcwstr(), *data.as_ref().as_pcwstr(), &options, &handler) };
    if let Err(e) = r.map_err(webview2_com::Error::from) {
        sink(ViewEvent::Failed(failure(&e)));
    }
}

fn create_controller(parent: HWND, env: &ICoreWebView2Environment, o: Rc<ViewOptions>, sink: ViewSink) {
    // Sin modo privado no se abre: mejor un error que guardar historial sin decirlo.
    let Some(env) = cast::<_, ICoreWebView2Environment10>(env) else {
        return sink(ViewEvent::Failed(WebError::RuntimeOutdated));
    };
    let s = sink.clone();
    let place = Place { parent, env, options: o };
    let r = place.clone().controller(move |c| {
        s(match c.and_then(|c| configure(c, &place, &s)) {
            Ok(Some(v)) => ViewEvent::Ready(Rc::new(v)),
            Ok(None) => ViewEvent::Failed(WebError::RuntimeOutdated),
            Err(e) => ViewEvent::Failed(failure(&e)),
        });
    });
    if let Err(e) = r {
        sink(ViewEvent::Failed(failure(&e)));
    }
}

/// Dónde y con qué reglas se crean las vistas.
#[derive(Clone)]
struct Place {
    parent: HWND,
    env: ICoreWebView2Environment10,
    options: Rc<ViewOptions>,
}
impl Place {
    fn controller(&self, done: impl FnOnce(webview2_com::Result<ICoreWebView2Controller>) + 'static) -> webview2_com::Result<()> {
        // SAFETY: objetos COM vivos, en su hilo; `parent` es una ventana de este hilo.
        unsafe {
            let options = self.env.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(self.options.site.is_none())?;
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |r, c| {
                done(r.map_err(webview2_com::Error::from).and_then(|()| c.ok_or(webview2_com::Error::TaskCanceled)));
                Ok(())
            }));
            self.env.CreateCoreWebView2ControllerWithOptions(interop::same(self.parent), &options, &handler)?;
        }
        Ok(())
    }
    /// Ventana emergente de verdad, unida a la página que la abrió: los inicios de sesión de Google o Apple le contestan
    /// por ahí y, abiertos aparte, nunca terminan.
    fn popup(&self, a: ICoreWebView2NewWindowRequestedEventArgs, sink: &ViewSink) {
        // SAFETY: `a` sigue vivo hasta completar la espera.
        let Ok(wait) = (unsafe { a.GetDeferral() }) else { return };
        let s = sink.clone();
        let inner: ViewSink = Rc::new(move |e| match e {
            ViewEvent::Crashed => s(ViewEvent::PopupClosed),
            ViewEvent::Suspended(_) => {}
            e => s(e),
        });
        let (place, s, w) = (self.clone(), sink.clone(), wait.clone());
        let r = self.controller(move |c| {
            if let Ok(Some(v)) = c.and_then(|c| configure(c, &place, &inner)) {
                let (s2, mut token) = (s.clone(), 0);
                let closed = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    s2(ViewEvent::PopupClosed);
                    Ok(())
                }));
                // SAFETY: vista recién creada, sin navegar, como pide `SetNewWindow`.
                if unsafe { v.web.add_WindowCloseRequested(&closed, &mut token).and_then(|()| a.SetNewWindow(&v.web)) }.is_ok() {
                    s(ViewEvent::Popup(Rc::new(v)));
                }
            }
            // SAFETY: se completa una sola vez.
            let _ = unsafe { w.Complete() };
        });
        if r.is_err() {
            // SAFETY: no se llegó a crear nada: la espera sigue pendiente.
            let _ = unsafe { wait.Complete() };
        }
    }
}

/// None si a esta versión le falta algo imprescindible para la privacidad.
fn configure(controller: ICoreWebView2Controller, place: &Place, sink: &ViewSink) -> webview2_com::Result<Option<View>> {
    let o = &*place.options;
    // SAFETY: todo en el hilo que creó la vista. Los manejadores no guardan referencias a `View`, así no hay ciclos.
    unsafe {
        let web = controller.CoreWebView2()?;
        // Desde aquí, si algo falla, `View` cierra el navegador al soltarse.
        let mut view = View { controller, web, downloads: Rc::default(), browser: 0 };
        view.web.BrowserProcessId(&mut view.browser)?;
        (o.on_browser)(view.browser);
        let (web, controller) = (&view.web, &view.controller);

        let s = web.Settings()?;
        s.SetAreHostObjectsAllowed(false)?;
        s.SetIsWebMessageEnabled(false)?;
        s.SetAreDevToolsEnabled(false)?;
        let Some(s4) = cast::<_, ICoreWebView2Settings4>(&s) else { return Ok(None) };
        s4.SetIsPasswordAutosaveEnabled(false)?;
        s4.SetIsGeneralAutofillEnabled(false)?;
        // SmartScreen: ya viene encendido; se deja explícito para que nadie lo apague sin querer.
        if let Some(s8) = cast::<_, ICoreWebView2Settings8>(&s) {
            s8.SetIsReputationCheckingRequired(true)?;
        }
        let Some(profile) = cast::<_, ICoreWebView2_13>(web).and_then(|w| w.Profile().ok()) else { return Ok(None) };
        if flag!(profile, IsInPrivateModeEnabled) == o.site.is_some() {
            return Ok(None);
        }
        let _ = profile.SetPreferredColorScheme(color_scheme(o.dark));
        if let Some(d) = &o.downloads {
            let d = wide(&d.to_string_lossy());
            profile.SetDefaultDownloadFolderPath(*d.as_ref().as_pcwstr())?;
        }
        // El fondo se queda en blanco, el valor normal: muchas páginas escriben en negro sin poner fondo.

        let mut token = 0;
        let (s, site) = (sink.clone(), o.site.clone());
        web.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                let uri = text!(a, Uri);
                if site.as_ref().map_or_else(|| address::is_allowed(&uri), |x| x.accepts(&uri)) {
                    let mut id = 0;
                    let _ = a.NavigationId(&mut id);
                    s(ViewEvent::Started(id));
                } else {
                    let _ = a.SetCancel(true);
                    if site.is_some() {
                        s(ViewEvent::Outside(uri, flag!(a, IsUserInitiated) && !flag!(a, IsRedirected)));
                    }
                }
            }
            Ok(())
        })), &mut token)?;
        web.add_FrameNavigationStarting(&NavigationStartingEventHandler::create(Box::new(|_, args| {
            if let Some(a) = args {
                if !address::is_allowed_frame(&text!(a, Uri)) {
                    let _ = a.SetCancel(true);
                }
            }
            Ok(())
        })), &mut token)?;
        // mailto:, ms-settings:, juegos... Ninguna página abre otras aplicaciones.
        let external = cast::<_, ICoreWebView2_18>(web);
        if external.is_none() && o.site.is_some() {
            return Ok(None);
        }
        if let Some(w) = external {
            w.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    let _ = a.SetCancel(true);
                }
                Ok(())
            })), &mut token)?;
        }
        let s = sink.clone();
        web.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            let mut id = 0;
            if args.is_some_and(|a| a.NavigationId(&mut id).is_ok()) {
                s(ViewEvent::Finished(id));
            }
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        web.add_SourceChanged(&SourceChangedEventHandler::create(Box::new(move |_, _| {
            s(ViewEvent::Changed);
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        web.add_HistoryChanged(&HistoryChangedEventHandler::create(Box::new(move |_, _| {
            s(ViewEvent::Changed);
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        web.add_ContainsFullScreenElementChanged(&ContainsFullScreenElementChangedEventHandler::create(Box::new(move |_, _| {
            s(ViewEvent::Changed);
            Ok(())
        })), &mut token)?;
        // Las ventanas nuevas se abren aquí mismo, y solo si las pidió el usuario: los anuncios emergentes no.
        let (s, site) = (sink.clone(), o.site.is_some().then(|| place.clone()));
        web.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                let _ = a.SetHandled(true);
                let uri = text!(a, Uri);
                let asked = flag!(a, IsUserInitiated);
                match &site {
                    Some(p) if asked && p.options.site.as_ref().is_some_and(|x| uri.is_empty() || x.accepts(&uri)) => p.popup(a, &s),
                    Some(_) => s(ViewEvent::Outside(uri, asked)),
                    None if asked && address::is_web(&uri) => s(ViewEvent::Open(uri)),
                    None => {}
                }
            }
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        web.add_PermissionRequested(&PermissionRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                permission(a, &s);
            }
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        web.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
            if args.is_some_and(|a| a.ProcessFailedKind(&mut kind).is_ok())
                && [COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED].contains(&kind)
            {
                s(ViewEvent::Crashed);
            }
            Ok(())
        })), &mut token)?;
        if let Some(w) = cast::<_, ICoreWebView2_4>(web) {
            let (count, s, guarded) = (view.downloads.clone(), sink.clone(), o.site.is_some());
            w.add_DownloadStarting(&DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(a) = args else { return Ok(()) };
                if guarded && site::is_program(&text!(a, ResultFilePath)) {
                    let _ = a.SetCancel(true);
                    s(ViewEvent::NoDownload);
                } else if let Ok(op) = a.DownloadOperation() {
                    track_download(&op, &count);
                }
                Ok(())
            })), &mut token)?;
        }
        let (s, w, guarded) = (sink.clone(), web.clone(), o.site.is_some());
        controller.add_AcceleratorKeyPressed(&AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                accelerator(&a, &w, guarded, &s);
            }
            Ok(())
        })), &mut token)?;
        let s = sink.clone();
        controller.add_MoveFocusRequested(&MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                let _ = a.SetHandled(true);
            }
            s(ViewEvent::FocusOut);
            Ok(())
        })), &mut token)?;
        Ok(Some(view))
    }
}

fn color_scheme(dark: bool) -> COREWEBVIEW2_PREFERRED_COLOR_SCHEME {
    if dark { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK } else { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT }
}

fn permission(a: ICoreWebView2PermissionRequestedEventArgs, sink: &ViewSink) {
    // SAFETY: `a` está vivo; se niega de entrada y solo una respuesta explícita lo cambia.
    unsafe {
        let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
        let _ = a.PermissionKind(&mut kind);
        let ask = match policy(kind) {
            Policy::Leave => return,
            Policy::Ask(k) => Some(k),
            Policy::Deny => None,
        };
        let _ = a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
        if let Some(a3) = cast::<_, ICoreWebView2PermissionRequestedEventArgs3>(&a) {
            // Preguntar cada vez.
            let _ = a3.SetSavesInProfile(false);
        }
        if let (Some(kind), Ok(d)) = (ask, a.GetDeferral()) {
            sink(ViewEvent::Permission(Ask { kind, origin: address::origin(&text!(a, Uri)), args: a, deferral: Some(d) }));
        }
    }
}

fn track_download(op: &ICoreWebView2DownloadOperation, count: &Rc<Cell<u32>>) {
    let (c, active, mut token) = (count.clone(), Cell::new(true), 0);
    let handler = StateChangedEventHandler::create(Box::new(move |op, _| {
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        // SAFETY: `op` viene vivo del propio aviso.
        let read = op.is_some_and(|op| unsafe { op.State(&mut state) }.is_ok());
        let now = state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        // Una interrumpida se puede reanudar: vuelve a contar.
        if read && active.replace(now) != now {
            c.set(if now { c.get() + 1 } else { c.get().saturating_sub(1) });
        }
        Ok(())
    }));
    // SAFETY: `op` está vivo; WebView2 guarda el manejador mientras dure la descarga.
    if unsafe { op.add_StateChanged(&handler, &mut token) }.is_ok() {
        count.set(count.get() + 1);
    }
}

fn accelerator(a: &ICoreWebView2AcceleratorKeyPressedEventArgs, web: &ICoreWebView2, site: bool, sink: &ViewSink) {
    let (mut kind, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, 0);
    // SAFETY: `a` está vivo durante el aviso.
    let read = unsafe { a.KeyEventKind(&mut kind).is_ok() && a.VirtualKey(&mut vk).is_ok() };
    if !read || ![COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN].contains(&kind) {
        return;
    }
    let Some(s) = pressed(vk as u16) else { return };
    // En pantalla completa, Esc es de la página: sale del video sin cerrar la ventana. En un sitio con sesión, siempre:
    // ahí Esc cancela una respuesta o cierra un menú.
    if s == Shortcut::Escape && (site || flag!(web, ContainsFullScreenElement)) {
        return;
    }
    // SAFETY: como arriba.
    let _ = unsafe { a.SetHandled(true) };
    sink(ViewEvent::Key(s));
}
/// Atajo que forma `vk` con las teclas que están apretadas.
pub fn pressed(vk: u16) -> Option<Shortcut> {
    // SAFETY: solo consulta el teclado de este hilo.
    let down = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    shortcut(vk, down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT))
}

// SAFETY de todos los métodos: la vista solo existe y se usa en el hilo que la creó.
impl View {
    pub fn navigate(&self, url: &str) {
        if address::is_allowed(url) {
            let url = wide(url);
            let _ = unsafe { self.web.Navigate(*url.as_ref().as_pcwstr()) };
        }
    }
    pub fn url(&self) -> String {
        text!(self.web, Source)
    }
    pub fn can_go_back(&self) -> bool {
        flag!(self.web, CanGoBack)
    }
    pub fn can_go_forward(&self) -> bool {
        flag!(self.web, CanGoForward)
    }
    pub fn is_fullscreen(&self) -> bool {
        flag!(self.web, ContainsFullScreenElement)
    }
    pub fn back(&self) {
        let _ = unsafe { self.web.GoBack() };
    }
    pub fn forward(&self) {
        let _ = unsafe { self.web.GoForward() };
    }
    pub fn reload(&self) {
        let _ = unsafe { self.web.Reload() };
    }
    pub fn stop(&self) {
        let _ = unsafe { self.web.Stop() };
    }
    pub fn focus(&self) {
        let _ = unsafe { self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    }
    pub fn set_bounds(&self, r: RECT) {
        // SAFETY: RECT es la misma estructura en ambas versiones.
        let _ = unsafe { self.controller.SetBounds(interop::same(r)) };
    }
    pub fn moved(&self) {
        let _ = unsafe { self.controller.NotifyParentWindowPositionChanged() };
    }
    pub fn set_dark(&self, dark: bool) {
        if let Some(p) = cast::<_, ICoreWebView2_13>(&self.web).and_then(|w| unsafe { w.Profile() }.ok()) {
            let _ = unsafe { p.SetPreferredColorScheme(color_scheme(dark)) };
        }
    }
    pub fn downloads(&self) -> u32 {
        self.downloads.get()
    }
    pub fn set_visible(&self, on: bool) {
        if on {
            if let Some(w) = cast::<_, ICoreWebView2_3>(&self.web).filter(|w| flag!(w, IsSuspended)) {
                let _ = unsafe { w.Resume() };
            }
        }
        let _ = unsafe { self.controller.SetIsVisible(on) };
    }
    /// Congela la página. Solo funciona oculta; el resultado llega como `Suspended`.
    pub fn suspend(&self, sink: &ViewSink) {
        let Some(w) = cast::<_, ICoreWebView2_3>(&self.web) else { return };
        let s = sink.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |r, ok| {
            s(ViewEvent::Suspended(r.is_ok() && ok));
            Ok(())
        }));
        if unsafe { w.TrySuspend(&handler) }.is_err() {
            sink(ViewEvent::Suspended(false));
        }
    }
    /// Captura la página en un PNG. Solo para pruebas.
    pub fn capture(&self, path: &Path, done: Box<dyn FnOnce(bool)>) {
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |r| {
            done(r.is_ok());
            Ok(())
        }));
        unsafe {
            if let Some(s) = interop::stream_like(path, ICoreWebView2WebResourceResponse::Content) {
                let _ = self.web.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &s, &handler);
            }
        }
    }
}
impl Drop for View {
    fn drop(&mut self) {
        // En privado, cookies, historial y caché desaparecen con el proceso.
        let _ = unsafe { self.controller.Close() };
    }
}
