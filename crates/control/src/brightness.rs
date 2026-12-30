//! Brillo: la pantalla integrada con aviso de cambios, y monitores externos solo cuando se piden.
use crate::ddc;
use crate::util::{Backoff, Link, Worker};
use crate::wmi::{Notice, Panel, Wmi};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Tras fijar un brillo propio, lo que tarda Windows en terminar de avisar de él.
const ECHO: Duration = Duration::from_millis(700);
const FAILED: &str = "La pantalla no aceptó el cambio de brillo.";

#[derive(Clone, Debug, PartialEq)]
pub struct Screen { pub id: String, pub name: String, /// 0..100
    pub level: u8, pub built_in: bool }

#[derive(Clone, Debug)]
pub enum BrightnessEvent {
    /// Lista completa: la integrada primero. Vacía si no hay ninguna que se pueda manejar. Llega al empezar y cuando cambia.
    Screens(Vec<Screen>),
    /// Alguien más (teclas, Windows) cambió el brillo de la integrada: para el aviso temporal. Después de su `Screens`.
    Changed(Screen),
    Failed(String),
}
pub type BrightnessCallback = Arc<dyn Fn(BrightnessEvent) + Send + Sync>;

enum Msg { Notice(Notice), Set(String, u8), Refresh, Scan }

pub struct Brightness(Worker<Msg>);
impl Brightness {
    pub fn start(callback: BrightnessCallback) -> Self { Self(Worker::spawn("brillo", move |link| run(link, callback))) }
    /// 0..100, ajustado al nivel más cercano que admita la pantalla.
    pub fn set(&self, id: &str, level: u8) { self.0.mail.send(Msg::Set(id.into(), level)); }
    /// Vuelve a leer la integrada. Llamarlo al abrir la vista: abrir o cerrar la tapa no avisa.
    pub fn refresh(&self) { self.0.mail.send(Msg::Refresh); }
    /// Busca monitores externos por DDC/CI (tarda; algunos monitores no lo admiten). **Solo cuando el usuario lo pida.**
    pub fn scan_external(&self) { self.0.mail.send(Msg::Scan); }
}

/// Lo que se pide a las pantallas.
trait Backlight {
    fn panels(&mut self) -> Vec<Panel>;
    fn set_panel(&mut self, id: &str, level: u8) -> bool;
    fn scan(&mut self) -> Vec<Screen>;
    fn set_external(&mut self, id: &str, level: u8) -> bool;
}

struct Control<B> { light: B, panels: Vec<Panel>, external: Vec<Screen>, own_until: Option<Instant> }
impl<B: Backlight> Control<B> {
    fn new(light: B) -> Self { Self { light, panels: Vec::new(), external: Vec::new(), own_until: None } }
    fn refresh(&mut self) { self.panels = self.light.panels(); }
    fn scan(&mut self) { self.refresh(); self.external = self.light.scan(); }
    fn screens(&self) -> Vec<Screen> { self.panels.iter().map(screen).chain(self.external.iter().cloned()).collect() }
    fn set(&mut self, id: &str, level: u8, now: Instant) -> bool {
        if let Some(p) = self.panels.iter_mut().find(|p| p.id == id) {
            let level = snap(&p.levels, level);
            if p.level == level { return true; }
            self.own_until = Some(now + ECHO);
            if !self.light.set_panel(id, level) { return false; }
            p.level = level;
            return true;
        }
        let level = level.min(100);
        if !self.external.iter().any(|s| s.id == id && s.level != level) { return true; }
        // Al apagarse o cambiar de modo el monitor, Windows invalida lo anterior: se busca otra vez y se reintenta.
        if !self.light.set_external(id, level) {
            self.external = self.light.scan();
            if !self.light.set_external(id, level) { return false; }
        }
        for s in self.external.iter_mut().filter(|s| s.id == id) { s.level = level; }
        true
    }
    /// Un aviso de Windows. Devuelve la pantalla si el cambio vino de fuera.
    fn noticed(&mut self, id: &str, level: u8, now: Instant) -> Option<Screen> {
        let own = self.own_until.is_some_and(|t| now < t);
        // Durante el propio cambio llegan niveles intermedios que harían saltar el control bajo el dedo.
        if own { return None; }
        if !self.panels.iter().any(|p| p.id == id) { self.refresh(); }
        let panel = self.panels.iter_mut().find(|p| p.id == id)?;
        let changed = std::mem::replace(&mut panel.level, level) != level;
        changed.then(|| screen(panel))
    }
}
fn screen(p: &Panel) -> Screen { Screen { id: p.id.clone(), name: "Pantalla integrada".into(), level: p.level, built_in: true } }
/// El nivel admitido más cercano.
fn snap(levels: &[u8], want: u8) -> u8 { levels.iter().copied().min_by_key(|l| l.abs_diff(want)).unwrap_or(want.min(100)) }

struct Real { wmi: Option<Wmi>, monitors: Vec<ddc::Monitor> }
impl Backlight for Real {
    fn panels(&mut self) -> Vec<Panel> { self.wmi.as_ref().and_then(|w| w.panels().ok()).unwrap_or_default() }
    fn set_panel(&mut self, id: &str, level: u8) -> bool { self.wmi.as_ref().is_some_and(|w| w.set(id, level).is_ok()) }
    fn scan(&mut self) -> Vec<Screen> {
        self.monitors.clear();
        self.monitors = ddc::scan();
        self.monitors.iter().map(|m| Screen { id: m.id.clone(), name: m.name.clone(), level: m.level, built_in: false }).collect()
    }
    fn set_external(&mut self, id: &str, level: u8) -> bool { self.monitors.iter().any(|m| m.id == id && m.set(level).is_ok()) }
}

fn run(link: Link<Msg>, callback: BrightnessCallback) {
    let mut control = Control::new(Real { wmi: None, monitors: Vec::new() });
    let mut backoff = Backoff::new(5_000, 300_000);
    let mut retry = Some(Instant::now());
    let mut sent: Option<Vec<Screen>> = None;
    let mut failed = false;
    loop {
        if retry.is_some_and(|r| Instant::now() >= r) {
            retry = None;
            match Wmi::connect() {
                Ok(mut wmi) => {
                    let _ = wmi.subscribe(link.mail.clone(), Msg::Notice);
                    control.light.wmi = Some(wmi);
                    control.refresh();
                }
                Err(_) => retry = Some(backoff.next()),
            }
        }
        let screens = control.screens();
        if sent.as_ref() != Some(&screens) {
            sent = Some(screens.clone());
            callback(BrightnessEvent::Screens(screens));
        }
        // Después del estado, que si no taparía el aviso.
        if std::mem::take(&mut failed) { callback(BrightnessEvent::Failed(FAILED.into())); }
        let Some(batch) = link.next(retry) else { return };
        // Al arrastrar llegan muchos seguidos; de cada pantalla solo importa el último.
        let mut wanted: Vec<(String, u8)> = Vec::new();
        let mut changed = None;
        for msg in batch {
            match msg {
                Msg::Set(id, level) => { wanted.retain(|(i, _)| *i != id); wanted.push((id, level)); }
                Msg::Notice(Notice::Changed { id, level }) => changed = control.noticed(&id, level, Instant::now()).or(changed),
                // En un equipo sin pantalla integrada no hay avisos posibles: no se reintenta.
                Msg::Notice(Notice::Lost) => if !control.panels.is_empty() { control.light.wmi = None; retry = Some(backoff.next()); }
                Msg::Refresh => control.refresh(),
                Msg::Scan => control.scan(),
            }
        }
        for (id, level) in wanted {
            failed |= !control.set(&id, level, Instant::now());
        }
        if let Some(screen) = changed {
            sent = Some(control.screens());
            callback(BrightnessEvent::Screens(control.screens()));
            callback(BrightnessEvent::Changed(screen));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake { level: u8, external: u8, stale: bool, writes: Vec<(String, u8)> }
    impl Backlight for Fake {
        fn panels(&mut self) -> Vec<Panel> { vec![Panel { id: "lcd".into(), level: self.level, levels: vec![0, 10, 25, 50, 75, 100] }] }
        fn set_panel(&mut self, id: &str, level: u8) -> bool { self.level = level; self.writes.push((id.into(), level)); true }
        fn scan(&mut self) -> Vec<Screen> {
            self.stale = false;
            vec![Screen { id: "hdmi".into(), name: "Sala".into(), level: self.external, built_in: false }]
        }
        fn set_external(&mut self, id: &str, level: u8) -> bool {
            if self.stale { return false; }
            self.external = level;
            self.writes.push((id.into(), level));
            true
        }
    }
    fn control() -> Control<Fake> {
        let mut c = Control::new(Fake { level: 50, external: 30, ..Default::default() });
        c.scan();
        c
    }

    #[test]
    fn ajusta_al_nivel_admitido() {
        assert_eq!((snap(&[0, 10, 25], 19), snap(&[], 130), snap(&[20, 40], 0)), (25, 100, 20));
        let mut c = control();
        assert!(c.set("lcd", 80, Instant::now()));
        assert_eq!(c.screens()[0].level, 75);
    }
    #[test]
    fn no_escribe_el_valor_que_ya_tiene() {
        let mut c = control();
        assert!(c.set("lcd", 51, Instant::now()) && c.set("hdmi", 30, Instant::now()) && c.set("otra", 5, Instant::now()));
        assert!(c.light.writes.is_empty());
    }
    #[test]
    fn solo_avisa_de_lo_que_viene_de_fuera() {
        let (mut c, t) = (control(), Instant::now());
        assert_eq!(c.noticed("lcd", 50, t), None, "sin cambio");
        assert_eq!(c.noticed("lcd", 25, t).unwrap().level, 25);
        c.set("lcd", 100, t);
        assert_eq!(c.noticed("lcd", 60, t + Duration::from_millis(50)), None, "nivel intermedio del cambio propio");
        assert_eq!(c.screens()[0].level, 100);
        assert_eq!(c.noticed("lcd", 75, t + ECHO).unwrap().level, 75);
        assert_eq!(c.noticed("otra", 5, t + ECHO), None);
    }
    #[test]
    fn un_monitor_que_cambio_se_busca_otra_vez() {
        let mut c = control();
        c.light.stale = true;
        assert!(c.set("hdmi", 60, Instant::now()));
        assert_eq!((c.light.external, c.screens()[1].level), (60, 60));
    }
}
