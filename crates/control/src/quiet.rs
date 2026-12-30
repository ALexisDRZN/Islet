//! "No molestar" de Windows por un rato. Siempre devuelve el valor anterior: al vencer, al apagarlo, al cerrar Islet o, si
//! murió, al volver a abrirlo.
use crate::profile::{Mode, Profile, Windows, DO_NOT_DISTURB};
use crate::util::{Alarm, Link, Pending, Worker};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Plazos para ofrecer; None es "hasta que lo apague".
pub const QUIET_SPANS: [Option<Duration>; 4] = [Some(Duration::from_secs(30 * 60)), Some(Duration::from_secs(60 * 60)), Some(Duration::from_secs(120 * 60)), None];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuietState {
    /// Windows está callando notificaciones, por Islet, por el usuario o por una regla automática.
    pub active: bool,
    /// Lo puso Islet y lo quitará Islet.
    pub ours: bool,
    /// Cuándo se quita. None si no lo puso Islet o si es sin plazo.
    pub until: Option<SystemTime>,
}
#[derive(Clone, Debug)]
pub enum QuietEvent { State(QuietState), Failed(String) }
pub type QuietCallback = Arc<dyn Fn(QuietEvent) + Send + Sync>;

enum Msg { On(Option<Duration>), Off, Due, Changed }

pub struct Quiet(Worker<Msg>);
impl Quiet {
    /// Al empezar deshace lo que hubiera dejado un cierre brusco. Conviene arrancarlo siempre, no solo al abrir la vista.
    pub fn start(callback: QuietCallback) -> Self { Self(Worker::spawn("no-molestar", move |link| run(link, callback))) }
    /// Llamarlo otra vez cambia el plazo. Si el usuario ya tenía No molestar puesto, al vencer sigue puesto.
    pub fn on(&self, span: Option<Duration>) { self.0.mail.send(Msg::On(span)); }
    /// Deshace lo de Islet. Si lo puso el usuario en Windows, no hace nada.
    pub fn off(&self) { self.0.mail.send(Msg::Off); }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved { previous: String }

struct Keeper<P: Profile> { profile: P, file: Pending, saved: Option<Saved>, until: Option<SystemTime> }
impl<P: Profile> Keeper<P> {
    fn new(profile: P, file: Pending) -> Self { Self { saved: file.load(), profile, file, until: None } }
    fn begin(&mut self, until: Option<SystemTime>) -> Result<(), String> {
        let refused = |_| "Este Windows no deja cambiar No molestar desde Islet.".to_string();
        if self.saved.is_none() {
            let saved = Saved { previous: self.profile.get().map_err(refused)? };
            // Primero el archivo: si Islet muere justo después del cambio, se sabrá deshacerlo.
            self.file.save(&saved)?;
            self.saved = Some(saved);
        }
        let done = self.profile.set(DO_NOT_DISTURB).and_then(|()| self.profile.get());
        if done.as_deref() != Ok(DO_NOT_DISTURB) {
            let _ = self.end();
            return Err("Windows no aceptó activar No molestar.".into());
        }
        self.until = until;
        Ok(())
    }
    /// Solo deshace si el valor sigue siendo el que puso Islet; si el usuario lo cambió, manda el suyo.
    fn end(&mut self) -> Result<(), String> {
        let Some(saved) = &self.saved else { return Ok(()) };
        self.until = None;
        let undone = self.profile.get().and_then(|now| if now == DO_NOT_DISTURB && saved.previous != now { self.profile.set(&saved.previous) } else { Ok(()) });
        // Si falla se conserva el archivo: se intenta otra vez al cerrar o al volver a abrir Islet.
        undone.map_err(|_| "No se pudo devolver No molestar a como estaba. Revísalo en Windows.".to_string())?;
        self.saved = None;
        self.file.clear();
        Ok(())
    }
    /// El usuario lo quitó en Windows: ya no hay nada que devolver.
    fn observe(&mut self) {
        if self.saved.is_some() && self.profile.get().is_ok_and(|now| now != DO_NOT_DISTURB) {
            (self.saved, self.until) = (None, None);
            self.file.clear();
        }
    }
    fn due(&self, now: SystemTime) -> bool { self.until.is_some_and(|u| now >= u) }
}
impl<P: Profile> Drop for Keeper<P> { fn drop(&mut self) { let _ = self.end(); } }

fn run(link: Link<Msg>, callback: QuietCallback) {
    let mut keeper = Keeper::new(Windows, Pending::new(&islet_core::config::data_dir(), "quiet.json"));
    let mail = link.mail.clone();
    let alarm = Alarm::new(move || mail.send(Msg::Due)).ok();
    let mode = Mode::watch(link.mail.clone(), || Msg::Changed).ok();
    let mut sent = None;
    let mut result = keeper.end();
    loop {
        let ours = keeper.saved.is_some();
        let state = QuietState { active: ours || mode.as_ref().is_some_and(Mode::quiet), ours, until: keeper.until };
        if sent.as_ref() != Some(&state) {
            if let Some(alarm) = &alarm { alarm.set(state.until); }
            sent = Some(state.clone());
            callback(QuietEvent::State(state));
        }
        // Después del estado, que si no taparía el aviso.
        if let Err(e) = result { callback(QuietEvent::Failed(e)); }
        let Some(batch) = link.next(None) else { return };
        result = Ok(());
        for msg in batch {
            let step = match msg {
                Msg::On(Some(_)) if alarm.is_none() => Err("Windows no pudo preparar la alarma del plazo.".into()),
                Msg::On(span) => keeper.begin(span.map(|s| SystemTime::now() + s)),
                Msg::Off => keeper.end(),
                // La alarma pudo salir justo antes de alargar el plazo.
                Msg::Due => if keeper.due(SystemTime::now()) { keeper.end() } else { Ok(()) },
                Msg::Changed => { keeper.observe(); Ok(()) }
            };
            if step.is_err() { result = step; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::rc::Rc;
    use windows::core::Error;
    use windows::Win32::Foundation::E_FAIL;

    const FREE: &str = "Microsoft.QuietHoursProfile.Unrestricted";
    #[derive(Clone)]
    struct Fake(Rc<(RefCell<String>, Cell<bool>)>);
    impl Fake {
        fn new(profile: &str) -> Self { Self(Rc::new((RefCell::new(profile.into()), Cell::new(false)))) }
        fn now(&self) -> String { self.0 .0.borrow().clone() }
    }
    impl Profile for Fake {
        fn get(&self) -> windows::core::Result<String> { if self.0 .1.get() { Err(Error::from_hresult(E_FAIL)) } else { Ok(self.now()) } }
        fn set(&self, p: &str) -> windows::core::Result<()> { if self.0 .1.get() { return Err(Error::from_hresult(E_FAIL)); } *self.0 .0.borrow_mut() = p.into(); Ok(()) }
    }
    fn keeper(windows: &Fake, dir: &Path) -> Keeper<Fake> { Keeper::new(windows.clone(), Pending::new(dir, "quiet.json")) }

    #[test]
    fn vence_y_devuelve_el_valor() {
        let (t, w, now) = (Temp::new("vence"), Fake::new(FREE), SystemTime::now());
        let mut k = keeper(&w, &t.0);
        k.begin(Some(now + Duration::from_secs(60))).unwrap();
        assert_eq!(w.now(), DO_NOT_DISTURB);
        k.begin(Some(now + Duration::from_secs(120))).unwrap();
        assert!(!k.due(now + Duration::from_secs(61)), "el segundo plazo manda");
        assert!(k.due(now + Duration::from_secs(120)));
        k.end().unwrap();
        assert_eq!(w.now(), FREE);
        assert!(!t.0.join("quiet.json").exists());
    }
    #[test]
    fn devuelve_el_valor_al_cerrar_y_tras_morir() {
        let (t, w) = (Temp::new("morir"), Fake::new(FREE));
        let mut k = keeper(&w, &t.0);
        k.begin(None).unwrap();
        drop(k);
        assert_eq!(w.now(), FREE, "al cerrar");
        let mut k = keeper(&w, &t.0);
        k.begin(None).unwrap();
        // Como si el proceso hubiera muerto: sin Drop.
        std::mem::forget(k);
        assert_eq!(w.now(), DO_NOT_DISTURB);
        keeper(&w, &t.0).end().unwrap();
        assert_eq!(w.now(), FREE);
    }
    #[test]
    fn respeta_lo_que_haga_el_usuario() {
        let (t, w) = (Temp::new("usuario"), Fake::new(DO_NOT_DISTURB));
        let mut k = keeper(&w, &t.0);
        k.begin(None).unwrap();
        k.end().unwrap();
        assert_eq!(w.now(), DO_NOT_DISTURB, "ya lo tenía puesto");
        let w = Fake::new("Microsoft.QuietHoursProfile.AlarmsOnly");
        let mut k = keeper(&w, &t.0);
        k.begin(None).unwrap();
        w.set(FREE).unwrap();
        k.observe();
        assert!(k.saved.is_none());
        k.end().unwrap();
        assert_eq!(w.now(), FREE, "lo quitó a mano: no se le devuelve el anterior");
    }
    #[test]
    fn si_windows_no_responde_no_se_pierde_lo_pendiente() {
        let (t, w) = (Temp::new("fallo"), Fake::new(FREE));
        let mut k = keeper(&w, &t.0);
        w.0 .1.set(true);
        assert!(k.begin(None).is_err());
        assert!(!t.0.join("quiet.json").exists(), "no llegó a cambiar nada");
        w.0 .1.set(false);
        k.begin(None).unwrap();
        w.0 .1.set(true);
        assert!(k.end().is_err());
        assert!(t.0.join("quiet.json").exists());
        w.0 .1.set(false);
        drop(k);
        assert_eq!(w.now(), FREE);
    }
}
