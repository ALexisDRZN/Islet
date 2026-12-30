//! Escritorio limpio: oculta los iconos del escritorio y los devuelve al apagarlo, al cerrar o tras un cierre brusco.
//!
//! Se oculta la lista de iconos, no se cambia el ajuste "Mostrar iconos del escritorio": así, reiniciar el Explorador o la
//! PC los devuelve aunque Islet no vuelva a abrirse. La barra de tareas no se toca.
use crate::util::{Handle, Link, Mail, Pending, Watched, Worker};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowLongPtrW, GetWindowThreadProcessId, ShowWindowAsync, GWL_STYLE, SW_HIDE, SW_SHOWNA, WS_VISIBLE};

#[derive(Clone, Debug)]
pub enum DesktopEvent { /// Llega al empezar y cuando cambia.
    Clean(bool), Failed(String) }
pub type DesktopCallback = Arc<dyn Fn(DesktopEvent) + Send + Sync>;

enum Msg { Clean(bool), /// El Explorador se cerró; al volver muestra los iconos.
    ShellGone }

pub struct Desktop(Worker<Msg>);
impl Desktop {
    /// Al empezar deshace lo que hubiera dejado un cierre brusco. Conviene arrancarlo siempre, no solo al abrir la vista.
    pub fn start(callback: DesktopCallback) -> Self { Self(Worker::spawn("escritorio", move |link| run(link, callback))) }
    pub fn set_clean(&self, clean: bool) { self.0.mail.send(Msg::Clean(clean)); }
}

/// El usuario ya los tiene ocultos con el ajuste de Windows: ocultarlos desde aquí no cambiaría nada.
pub fn icons_hidden_by_user() -> bool { Windows.hidden_by_user() }

trait Icons {
    /// None: no se encontró el escritorio (el Explorador no está, o hay otro en su lugar).
    fn visible(&self) -> Option<bool>;
    fn show(&self, visible: bool) -> bool;
    /// El usuario los tiene ocultos con el propio ajuste de Windows.
    fn hidden_by_user(&self) -> bool;
}

struct Cleaner<I: Icons> { icons: I, file: Pending, clean: bool }
impl<I: Icons> Cleaner<I> {
    fn new(icons: I, file: Pending) -> Self { Self { icons, file, clean: false } }
    fn clean(&mut self) -> Result<(), String> {
        match self.icons.visible() {
            None => return Err("No se encontró el escritorio de Windows.".into()),
            // Primero el archivo: solo existe si Islet ocultó algo.
            Some(true) => {
                self.file.save(&true)?;
                if !self.icons.show(false) {
                    let _ = self.restore();
                    return Err("Windows no dejó ocultar los iconos.".into());
                }
            }
            Some(false) => {}
        }
        self.clean = true;
        Ok(())
    }
    /// El Explorador volvió a empezar: ocultarlos otra vez. False: todavía no se pudo.
    fn again(&mut self) -> bool {
        match self.icons.visible() {
            None => false,
            Some(true) => (self.file.load::<bool>().is_some() || self.file.save(&true).is_ok()) && self.icons.show(false),
            Some(false) => true,
        }
    }
    fn restore(&mut self) -> Result<(), String> {
        self.clean = false;
        if self.file.load::<bool>().is_none() { return Ok(()); }
        // Sin escritorio no hay nada oculto: el Explorador los mostrará al volver.
        let hidden = self.icons.visible() == Some(false) && !self.icons.hidden_by_user();
        if hidden && !self.icons.show(true) {
            // Siguen ocultos: que se vea puesto y se pueda volver a quitar.
            self.clean = true;
            return Err("No se pudieron mostrar los iconos. Vuelve a intentarlo o reinicia el Explorador.".into());
        }
        self.file.clear();
        Ok(())
    }
}
impl<I: Icons> Drop for Cleaner<I> { fn drop(&mut self) { let _ = self.restore(); } }

/// Cuándo mirar los iconos tras reiniciarse el Explorador. Tarda en crear el escritorio, y ya creado puede volver a
/// mostrarlos: que una vez salga bien no basta.
#[derive(Default)]
struct Recheck { failed: usize, good: usize, at: Option<Instant> }
impl Recheck {
    const PAUSES: [u64; 5] = [500, 1_000, 2_000, 4_000, 5_000];
    fn start(&mut self, now: Instant) { *self = Self { at: Some(now + Duration::from_millis(Self::PAUSES[0])), ..Self::default() }; }
    fn done(&mut self, good: bool, now: Instant) {
        let n = if good { &mut self.good } else { &mut self.failed };
        *n += 1;
        let pause = if good { Self::PAUSES.get(*n) } else { Self::PAUSES.get(*n).or(Self::PAUSES.last()) };
        self.at = pause.map(|p| now + Duration::from_millis(*p));
    }
    /// ¿Hay ya un Explorador que vigilar?
    fn settled(&self) -> bool { self.at.is_none() || self.good > 0 }
}

fn run(link: Link<Msg>, callback: DesktopCallback) {
    let mut cleaner = Cleaner::new(Windows, Pending::new(&islet_core::config::data_dir(), "desktop.json"));
    let mut result = cleaner.restore();
    let mut sent = None;
    let mut shell = None;
    let mut recheck = Recheck::default();
    loop {
        if sent != Some(cleaner.clean) {
            sent = Some(cleaner.clean);
            callback(DesktopEvent::Clean(cleaner.clean));
        }
        // Después del estado, que si no taparía el aviso.
        if let Err(e) = result { callback(DesktopEvent::Failed(e)); }
        if !cleaner.clean { (shell, recheck) = (None, Recheck::default()); }
        else if shell.is_none() && recheck.settled() { shell = watch_shell(&link.mail); }
        let Some(batch) = link.next(recheck.at) else { return };
        result = Ok(());
        for msg in batch {
            match msg {
                Msg::Clean(true) => result = cleaner.clean(),
                Msg::Clean(false) => result = cleaner.restore(),
                Msg::ShellGone => { shell = None; recheck.start(Instant::now()); }
            }
        }
        if cleaner.clean && recheck.at.is_some_and(|r| Instant::now() >= r) {
            let good = cleaner.again();
            recheck.done(good, Instant::now());
        }
    }
}

/// Avisa, una vez, cuando termine el proceso dueño del escritorio.
fn watch_shell(mail: &Mail<Msg>) -> Option<Watched> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(icon_list()?, Some(&mut pid)); }
    let process = Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok()?);
    let mail = mail.clone();
    Watched::new(process, true, move || mail.send(Msg::ShellGone)).ok()
}

/// La lista que dibuja los iconos. Según la versión y el fondo, cuelga de `Progman` o de una ventana `WorkerW`.
fn icon_list() -> Option<HWND> {
    let child = |parent: Option<HWND>, after, class| unsafe { FindWindowExW(parent, after, class, PCWSTR::null()) }.ok();
    for class in [w!("Progman"), w!("WorkerW")] {
        let mut window = child(None, None, class);
        while let Some(w) = window {
            if let Some(list) = child(Some(w), None, w!("SHELLDLL_DefView")).and_then(|view| child(Some(view), None, w!("SysListView32"))) { return Some(list); }
            window = child(None, window, class);
        }
    }
    None
}

struct Windows;
impl Icons for Windows {
    // El estilo de la propia lista, sin contar si sus ventanas madre están a la vista.
    fn visible(&self) -> Option<bool> { icon_list().map(|list| unsafe { GetWindowLongPtrW(list, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0) }
    fn show(&self, visible: bool) -> bool {
        let Some(list) = icon_list() else { return false };
        // Sin esperar al Explorador: si está ocupado, la orden queda en su cola y se cumple después.
        if !unsafe { ShowWindowAsync(list, if visible { SW_SHOWNA } else { SW_HIDE }) }.as_bool() { return false; }
        for _ in 0..40 {
            if self.visible() == Some(visible) { return true; }
            thread::sleep(Duration::from_millis(25));
        }
        false
    }
    fn hidden_by_user(&self) -> bool {
        let (mut value, mut size) = (0u32, 4u32);
        let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!("HideIcons"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
        read.is_ok() && value != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Fake { visible: Rc<Cell<Option<bool>>>, by_user: bool, calls: Rc<Cell<u32>>, stuck: Rc<Cell<bool>> }
    impl Fake { fn new(visible: Option<bool>, by_user: bool) -> Self { Self { visible: Rc::new(Cell::new(visible)), by_user, calls: Rc::default(), stuck: Rc::default() } } }
    impl Icons for Fake {
        fn visible(&self) -> Option<bool> { self.visible.get() }
        fn show(&self, v: bool) -> bool { self.calls.set(self.calls.get() + 1); if self.stuck.get() { return false; } self.visible.set(Some(v)); true }
        fn hidden_by_user(&self) -> bool { self.by_user }
    }
    fn cleaner(icons: &Fake, dir: &Path) -> Cleaner<Fake> { Cleaner::new(icons.clone(), Pending::new(dir, "d.json")) }

    #[test]
    fn oculta_y_devuelve_al_cerrar_y_tras_morir() {
        let (t, f) = (Temp::new("escritorio"), Fake::new(Some(true), false));
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        assert_eq!(f.visible(), Some(false));
        drop(c);
        assert_eq!(f.visible(), Some(true));
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        std::mem::forget(c);
        cleaner(&f, &t.0).restore().unwrap();
        assert_eq!(f.visible(), Some(true));
        assert!(!t.0.join("d.json").exists());
    }
    #[test]
    fn si_ya_estaban_ocultos_no_los_muestra() {
        let (t, f) = (Temp::new("ocultos"), Fake::new(Some(false), true));
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        assert!(c.clean);
        c.restore().unwrap();
        assert_eq!((f.visible(), f.calls.get()), (Some(false), 0));
        // Los ocultó Islet, pero luego el usuario eligió ocultarlos en Windows.
        let f = Fake { by_user: true, ..Fake::new(Some(true), false) };
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        c.restore().unwrap();
        assert_eq!(f.visible(), Some(false));
    }
    #[test]
    fn sin_explorador() {
        let (t, f) = (Temp::new("explorador"), Fake::new(None, false));
        assert!(cleaner(&f, &t.0).clean().is_err());
        assert_eq!(f.calls.get(), 0);
        let f = Fake::new(Some(true), false);
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        // Se reinicia: los iconos vuelven y hay que ocultarlos otra vez.
        f.visible.set(Some(true));
        c.clean().unwrap();
        assert_eq!(f.visible(), Some(false));
        f.visible.set(None);
        c.restore().unwrap();
        assert!(!t.0.join("d.json").exists());
    }
    #[test]
    fn si_no_se_dejan_mostrar_sigue_puesto() {
        let (t, f) = (Temp::new("atascado"), Fake::new(Some(true), false));
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        f.stuck.set(true);
        assert!(c.restore().is_err());
        assert!(c.clean && t.0.join("d.json").exists(), "siguen ocultos y se puede volver a quitar");
        f.stuck.set(false);
        c.restore().unwrap();
        assert_eq!((c.clean, f.visible()), (false, Some(true)));
    }
    #[test]
    fn tras_reiniciarse_el_explorador_insiste_sin_perder_el_registro() {
        let (t, f) = (Temp::new("insiste"), Fake::new(Some(true), false));
        let mut c = cleaner(&f, &t.0);
        c.clean().unwrap();
        let (mut r, mut now) = (Recheck::default(), Instant::now());
        assert!(r.settled());
        r.start(now);
        let mut look = |r: &mut Recheck, c: &mut Cleaner<Fake>, seen| {
            now = r.at.unwrap();
            f.visible.set(seen);
            f.stuck.set(false);
            let good = c.again();
            r.done(good, now);
            good
        };
        // Todavía no hay escritorio, por mucho que tarde.
        for _ in 0..8 { assert!(!look(&mut r, &mut c, None) && !r.settled()); }
        // Aparece, se ocultan, y al rato los vuelve a mostrar.
        assert!(look(&mut r, &mut c, Some(false)) && r.settled() && r.at.is_some());
        assert!(look(&mut r, &mut c, Some(true)));
        assert_eq!(f.visible(), Some(false));
        while r.at.is_some() { assert!(look(&mut r, &mut c, Some(false))); }
        // Uno que no hace caso no quita el escritorio limpio ni borra lo pendiente.
        f.visible.set(Some(true));
        f.stuck.set(true);
        assert!(!c.again());
        assert!(c.clean && t.0.join("d.json").exists());
    }
}
