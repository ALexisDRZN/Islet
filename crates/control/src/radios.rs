//! Wi-Fi, Bluetooth, datos móviles y modo avión con `Windows.Devices.Radios`.
use crate::network;
use crate::util::{earliest, open_settings, wait, Backoff, Debounce, Link, Mail, Pending, Worker};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Devices::Enumeration::{DeviceInformation, DeviceWatcher};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};

const LIMIT: Duration = Duration::from_secs(15);
const DENIED: &str = "Windows no deja cambiar las radios. Revisa Configuración > Privacidad > Radios.";
const NO_LIST: &str = "Windows no dio la lista de radios. Inténtalo otra vez en un momento.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadiosState {
    /// None: la PC no tiene esa radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub mobile: Option<bool>,
    /// Modo avión puesto desde Islet y todavía vigente. No refleja el de Windows.
    pub airplane: bool,
    /// Red Wi-Fi conectada, si Windows da su nombre sin pedir la ubicación.
    pub network: Option<String>,
}
#[derive(Clone, Debug)]
pub enum RadiosEvent { State(RadiosState), Failed(String) }
pub type RadiosCallback = Arc<dyn Fn(RadiosEvent) + Send + Sync>;

enum Msg { Adapters, State, Set(Kind, bool), Airplane(bool) }

pub struct Radios(Worker<Msg>);
impl Radios {
    pub fn start(callback: RadiosCallback) -> Self { Self(Worker::spawn("radios", move |link| run(link, callback))) }
    pub fn set_wifi(&self, on: bool) { self.0.mail.send(Msg::Set(Kind::Wifi, on)); }
    pub fn set_bluetooth(&self, on: bool) { self.0.mail.send(Msg::Set(Kind::Bluetooth, on)); }
    pub fn set_mobile(&self, on: bool) { self.0.mail.send(Msg::Set(Kind::Mobile, on)); }
    /// Apaga las radios encendidas; al quitarlo enciende solo esas, aunque Islet se haya reiniciado entre medias.
    pub fn set_airplane(&self, on: bool) { self.0.mail.send(Msg::Airplane(on)); }
}
pub fn open_radio_settings() { open_settings("ms-settings:network-airplanemode"); }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind { Wifi, Bluetooth, Mobile }

/// Por qué una radio no cambió.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fail { /// Windows dijo que no: sigue como estaba.
    Denied, /// No contestó a tiempo: puede cambiar todavía.
    Unsure }
impl From<Fail> for String {
    fn from(f: Fail) -> Self { match f { Fail::Denied => DENIED, Fail::Unsure => "La radio no respondió. Puede estar apagada con un interruptor del equipo." }.into() }
}
trait Switch {
    fn kind(&self) -> Kind;
    fn name(&self) -> String;
    fn on(&self) -> bool;
    fn set(&self, on: bool) -> std::result::Result<(), Fail>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Known { kind: Kind, name: String }
impl Known {
    /// Las que son esta. Un adaptador que cambió de nombre se reconoce por ser el único de su tipo.
    fn among<'a, S: Switch>(&self, radios: &'a [S]) -> Vec<&'a S> {
        let same: Vec<&S> = radios.iter().filter(|r| r.kind() == self.kind).collect();
        let named: Vec<&S> = same.iter().copied().filter(|r| r.name() == self.name).collect();
        if named.is_empty() && same.len() == 1 { same } else { named }
    }
}

/// Recuerda qué radios apagó el modo avión. Una sale del registro solo cuando consta que volvió.
struct Airplane { file: Pending, off: Option<Vec<Known>> }
impl Airplane {
    fn new(file: Pending) -> Self { Self { off: file.load(), file } }
    /// `radios`: None mientras Windows no dé la lista. Un adaptador desconectado sigue en el registro, pero no cuenta.
    fn active<S: Switch>(&self, radios: Option<&[S]>) -> bool {
        let Some(off) = &self.off else { return false };
        radios.is_none_or(|all| off.is_empty() || off.iter().any(|k| k.among(all).iter().any(|r| !r.on())))
    }
    fn keep(&mut self, off: Vec<Known>) {
        // Si no se puede guardar queda el registro anterior, que tiene de más y nunca de menos.
        if off.is_empty() { self.file.clear(); } else { let _ = self.file.save(&off); }
        self.off = (!off.is_empty()).then_some(off);
    }
    /// Si alguna no se deja apagar, vuelve a encender las demás: a medias no es modo avión.
    fn enter<S: Switch>(&mut self, radios: Option<&[S]>) -> std::result::Result<(), String> {
        let all = radios.filter(|all| !all.is_empty()).ok_or(NO_LIST)?;
        if self.active(radios) { return Ok(()); }
        let mut off = self.off.clone().unwrap_or_default();
        self.file.save(&off)?;
        for radio in all.iter().filter(|r| r.on()) {
            let known = Known { kind: radio.kind(), name: radio.name() };
            let new = !off.contains(&known);
            if new { off.push(known); }
            // Primero el archivo: si Islet muere a la mitad, se sabrá qué encender.
            let mut done = self.file.save(&off);
            if done.is_err() && new { off.pop(); }
            if done.is_ok() { done = radio.set(false).map_err(String::from); }
            if done.is_err() {
                self.off = Some(off);
                self.give_back(all);
                return done;
            }
        }
        self.off = Some(off);
        Ok(())
    }
    /// Enciende las del registro y deja en él las que no conste que volvieron. False: alguna sigue apagada.
    fn give_back<S: Switch>(&mut self, all: &[S]) -> bool {
        let mut good = true;
        let mut off = self.off.take().unwrap_or_default();
        off.retain(|known| {
            let mine = known.among(all);
            let mut back = !mine.is_empty();
            for radio in mine {
                // También si parece encendida: la orden de apagarla puede estar aún en camino.
                let sure = match radio.set(true) { Ok(()) => true, Err(Fail::Denied) => radio.on(), Err(Fail::Unsure) => false };
                back &= sure;
                good &= sure || radio.on();
            }
            !back
        });
        self.keep(off);
        good
    }
    fn leave<S: Switch>(&mut self, radios: Option<&[S]>) -> std::result::Result<(), String> {
        let Some(off) = &self.off else { return Ok(()) };
        let all = radios.ok_or(NO_LIST)?;
        if !off.is_empty() && off.iter().all(|k| k.among(all).is_empty()) { return Err("No se encontraron las radios que apagó el modo avión. Inténtalo otra vez o enciéndelas en Windows.".into()); }
        if self.give_back(all) { Ok(()) } else { Err("No se pudo volver a encender todo. Inténtalo otra vez o enciéndelo en Windows.".into()) }
    }
    /// La que alguien encendió por su cuenta ya no hay que encenderla después; las demás, sí.
    fn observe<S: Switch>(&mut self, all: &[S]) {
        let Some(off) = &self.off else { return };
        let left: Vec<Known> = off.iter().filter(|k| { let mine = k.among(all); mine.is_empty() || mine.iter().any(|r| !r.on()) }).cloned().collect();
        if left.len() < off.len() || off.is_empty() && all.iter().any(|r| r.on()) { self.keep(left); }
    }
}
fn summary<S: Switch>(radios: &[S], airplane: bool, network: Option<String>) -> RadiosState {
    let state = |kind| radios.iter().filter(|r| r.kind() == kind).map(|r| r.on()).reduce(|a, b| a | b);
    let wifi = state(Kind::Wifi);
    RadiosState { wifi, bluetooth: state(Kind::Bluetooth), mobile: state(Kind::Mobile), airplane, network: network.filter(|_| wifi != Some(false)) }
}

struct Real<'a> { radio: Radio, kind: Kind, token: Option<i64>, stop: &'a AtomicBool }
impl Drop for Real<'_> { fn drop(&mut self) { if let Some(t) = self.token { let _ = self.radio.RemoveStateChanged(t); } } }
impl Switch for Real<'_> {
    fn kind(&self) -> Kind { self.kind }
    fn name(&self) -> String { self.radio.Name().map(|n| n.to_string_lossy()).unwrap_or_default() }
    fn on(&self) -> bool { self.radio.State().is_ok_and(|s| s == RadioState::On) }
    fn set(&self, on: bool) -> std::result::Result<(), Fail> {
        let done = self.radio.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|op| wait(op, LIMIT, self.stop));
        match done {
            Ok(RadioAccessStatus::Allowed) => Ok(()),
            Ok(_) => Err(Fail::Denied),
            Err(_) => Err(Fail::Unsure),
        }
    }
}
fn list<'a>(mail: &Mail<Msg>, stop: &'a AtomicBool) -> Result<Vec<Real<'a>>> {
    let all = wait(Radio::GetRadiosAsync()?, LIMIT, stop)?;
    Ok((0..all.Size()?).filter_map(|i| {
        let radio = all.GetAt(i).ok()?;
        let kind = match radio.Kind().ok()? {
            RadioKind::WiFi => Kind::Wifi,
            RadioKind::Bluetooth => Kind::Bluetooth,
            RadioKind::MobileBroadband => Kind::Mobile,
            _ => return None,
        };
        let mail = mail.clone();
        let token = radio.StateChanged(&TypedEventHandler::new(move |_, _| { mail.send(Msg::State); Ok(()) })).ok();
        Some(Real { radio, kind, token, stop })
    }).collect())
}

/// Avisa si se conecta o se quita un adaptador.
struct Adapters(DeviceWatcher);
impl Adapters {
    fn watch(mail: &Mail<Msg>) -> Result<Self> {
        let watcher = DeviceInformation::CreateWatcherAqsFilter(&Radio::GetDeviceSelector()?)?;
        let (a, r) = (mail.clone(), mail.clone());
        watcher.Added(&TypedEventHandler::new(move |_, _| { a.send(Msg::Adapters); Ok(()) }))?;
        watcher.Removed(&TypedEventHandler::new(move |_, _| { r.send(Msg::Adapters); Ok(()) }))?;
        // Windows solo sigue avisando tras la primera lista si también se atienden estos dos.
        watcher.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
        watcher.EnumerationCompleted(&TypedEventHandler::new(|_, _| Ok(())))?;
        watcher.Start()?;
        Ok(Self(watcher))
    }
}
impl Drop for Adapters { fn drop(&mut self) { let _ = self.0.Stop(); } }

struct NetworkChanges(i64);
impl NetworkChanges {
    fn watch(mail: &Mail<Msg>) -> Result<Self> {
        let mail = mail.clone();
        NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| { mail.send(Msg::State); Ok(()) })).map(Self)
    }
}
impl Drop for NetworkChanges { fn drop(&mut self) { let _ = NetworkInformation::RemoveNetworkStatusChanged(self.0); } }

fn run(link: Link<Msg>, callback: RadiosCallback) {
    let _adapters = Adapters::watch(&link.mail);
    let _network = NetworkChanges::watch(&link.mail);
    let mut airplane = Airplane::new(Pending::new(&islet_core::config::data_dir(), "airplane.json"));
    let (mut adapters, mut state) = (Debounce::new(300, 2_000), Debounce::new(250, 1_500));
    let mut backoff = Backoff::new(2_000, 60_000);
    let mut retry = Some(Instant::now());
    let mut radios: Option<Vec<Real>> = None;
    let mut allowed = false;
    // Tras un cambio propio, los avisos atrasados no deben leerse como si el usuario hubiera encendido algo.
    let mut settling: Option<Instant> = None;
    let mut sent = None;
    while let Some(batch) = link.next(earliest([adapters.due(), state.due(), retry, settling])) {
        let mut read = false;
        let mut failed = None;
        // Antes que las órdenes: la primera puede llegar junto con el arranque.
        if adapters.take() || retry.is_some_and(|r| Instant::now() >= r) {
            retry = match list(&link.mail, &link.stop) {
                Ok(found) => { radios = Some(found); backoff.reset(); None }
                Err(_) => Some(backoff.next()),
            };
            read = true;
        }
        for msg in batch {
            let (Msg::Set(..) | Msg::Airplane(_)) = msg else {
                if matches!(msg, Msg::Adapters) { adapters.touch() } else { state.touch() }
                continue;
            };
            if !allowed { allowed = Radio::RequestAccessAsync().and_then(|op| wait(op, LIMIT, &link.stop)).is_ok_and(|a| a == RadioAccessStatus::Allowed); }
            let result = match msg {
                _ if !allowed => Err(DENIED.into()),
                Msg::Set(kind, on) => {
                    // Las que ya están así también cuentan como hechas.
                    match &radios {
                        Some(all) => all.iter().filter(|r| r.kind == kind && r.on() != on).try_for_each(|r| r.set(on)).map_err(String::from),
                        None => Err(NO_LIST.into()),
                    }
                }
                Msg::Airplane(true) => airplane.enter(radios.as_deref()),
                _ => airplane.leave(radios.as_deref()),
            };
            failed = result.err().or(failed);
            settling = Some(Instant::now() + Duration::from_secs(3));
            read = true;
        }
        if settling.is_some_and(|s| Instant::now() >= s) { settling = None; read = true; }
        if read | state.take() {
            if let Some(all) = radios.as_ref().filter(|_| settling.is_none()) { airplane.observe(all); }
            let now = summary(radios.as_deref().unwrap_or_default(), airplane.active(radios.as_deref()), network::wifi_name());
            if sent.as_ref() != Some(&now) {
                sent = Some(now.clone());
                callback(RadiosEvent::State(now));
            }
        }
        // Después del estado, que si no taparía el aviso.
        if let Some(e) = failed { callback(RadiosEvent::Failed(e)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;
    use std::cell::Cell;

    /// `fail`: qué contesta al apagarla y al encenderla.
    struct Fake { kind: Kind, name: &'static str, on: Cell<bool>, fail: Cell<[Option<Fail>; 2]> }
    fn radio(kind: Kind, name: &'static str, on: bool) -> Fake { Fake { kind, name, on: Cell::new(on), fail: Cell::default() } }
    impl Switch for Fake {
        fn kind(&self) -> Kind { self.kind }
        fn name(&self) -> String { self.name.into() }
        fn on(&self) -> bool { self.on.get() }
        fn set(&self, on: bool) -> std::result::Result<(), Fail> { if let Some(f) = self.fail.get()[on as usize] { return Err(f); } self.on.set(on); Ok(()) }
    }
    fn states(r: &[Fake]) -> Vec<bool> { r.iter().map(|r| r.on.get()).collect() }
    fn airplane(t: &Temp) -> Airplane { Airplane::new(Pending::new(&t.0, "a.json")) }
    /// Los nombres que quedaron en el archivo.
    fn recorded(t: &Temp) -> Option<Vec<String>> { Some(Pending::new(&t.0, "a.json").load::<Vec<Known>>()?.into_iter().map(|k| k.name).collect()) }

    #[test]
    fn el_modo_avion_devuelve_solo_lo_que_apago_aunque_islet_muera() {
        let t = Temp::new("avion");
        let r = [radio(Kind::Wifi, "Wi-Fi", true), radio(Kind::Bluetooth, "BT", false), radio(Kind::Mobile, "4G", true)];
        let mut a = airplane(&t);
        a.enter(Some(&r)).unwrap();
        a.enter(Some(&r)).unwrap();
        assert_eq!(states(&r), [false; 3]);
        drop(a);
        let mut a = airplane(&t);
        a.observe(&r);
        assert!(a.active(Some(&r)));
        a.leave(Some(&r)).unwrap();
        assert_eq!(states(&r), [true, false, true]);
        assert!(!t.0.join("a.json").exists() && !a.active(Some(&r)));
    }
    #[test]
    fn cada_radio_se_apunta_antes_de_apagarla() {
        struct Spy<'a>(Fake, &'a Temp);
        impl Switch for Spy<'_> {
            fn kind(&self) -> Kind { self.0.kind }
            fn name(&self) -> String { self.0.name.into() }
            fn on(&self) -> bool { self.0.on() }
            fn set(&self, on: bool) -> std::result::Result<(), Fail> {
                assert!(recorded(self.1).unwrap().iter().any(|n| n == self.0.name), "{} sin apuntar", self.0.name);
                self.0.set(on)
            }
        }
        let t = Temp::new("antes");
        let r = [Spy(radio(Kind::Wifi, "Wi-Fi", true), &t), Spy(radio(Kind::Bluetooth, "BT", true), &t)];
        let mut a = airplane(&t);
        a.enter(Some(&r)).unwrap();
        a.leave(Some(&r)).unwrap();
        assert!(r.iter().all(|r| r.on()) && recorded(&t).is_none());
    }
    #[test]
    fn si_una_no_se_apaga_no_queda_a_medias() {
        let t = Temp::new("medias");
        let r = [radio(Kind::Wifi, "Wi-Fi", true), radio(Kind::Bluetooth, "BT", true)];
        r[1].fail.set([Some(Fail::Denied); 2]);
        let mut a = airplane(&t);
        assert!(a.enter(Some(&r)).is_err());
        assert_eq!(states(&r), [true, true]);
        assert!(!a.active(Some(&r)) && recorded(&t).is_none());
    }
    #[test]
    fn lo_que_no_consta_que_volvio_sigue_apuntado() {
        let t = Temp::new("dudas");
        let r = [radio(Kind::Wifi, "Wi-Fi", true), radio(Kind::Bluetooth, "BT", true)];
        // El Bluetooth no contesta al apagarlo y el Wi-Fi, ya apagado, tampoco al encenderlo.
        r[1].fail.set([Some(Fail::Unsure), None]);
        r[0].fail.set([None, Some(Fail::Unsure)]);
        let mut a = airplane(&t);
        assert!(a.enter(Some(&r)).is_err());
        assert_eq!((states(&r), recorded(&t)), (vec![false, true], Some(vec!["Wi-Fi".into()])));
        assert!(a.active(Some(&r)), "hay algo que encender");
        assert!(a.leave(Some(&r)).is_err());
        assert!(recorded(&t).is_some());
        // Otra vez abierto, con la radio ya respondiendo.
        let mut a = airplane(&t);
        r[0].fail.set([None, None]);
        a.leave(Some(&r)).unwrap();
        assert_eq!((states(&r), recorded(&t)), (vec![true, true], None));
    }
    #[test]
    fn sin_la_lista_de_radios_no_se_pierde_el_registro() {
        let t = Temp::new("sin-lista");
        let r = [radio(Kind::Wifi, "Wi-Fi", true)];
        let mut a = airplane(&t);
        assert!(a.enter::<Fake>(None).is_err() && a.enter::<Fake>(Some(&[])).is_err());
        assert!(!a.active::<Fake>(None) && recorded(&t).is_none(), "no hay modo avión sin radios");
        a.enter(Some(&r)).unwrap();
        let mut a = airplane(&t);
        assert!(a.active::<Fake>(None));
        assert!(a.leave::<Fake>(None).is_err() && a.leave::<Fake>(Some(&[])).is_err());
        a.observe::<Fake>(&[]);
        a.leave(Some(&r)).unwrap();
        assert_eq!((states(&r), recorded(&t)), (vec![true], None));
    }
    #[test]
    fn un_adaptador_desconectado_se_recuerda_sin_estorbar() {
        let t = Temp::new("quitado");
        let r = [radio(Kind::Wifi, "Wi-Fi", true), radio(Kind::Bluetooth, "USB", true)];
        let mut a = airplane(&t);
        a.enter(Some(&r)).unwrap();
        a.leave(Some(&r[..1])).unwrap();
        assert!(!a.active(Some(&r[..1])));
        assert_eq!((states(&r), recorded(&t)), (vec![true, false], Some(vec!["USB".into()])));
        // Otra vuelta sin él no lo olvida, y al volver se puede encender.
        a.enter(Some(&r[..1])).unwrap();
        a.leave(Some(&r[..1])).unwrap();
        assert!(a.active(Some(&r)));
        a.leave(Some(&r)).unwrap();
        assert_eq!((states(&r), recorded(&t)), (vec![true, true], None));
    }
    #[test]
    fn encender_una_a_mano_no_olvida_las_demas() {
        let t = Temp::new("mano");
        let r = [radio(Kind::Wifi, "Wi-Fi", true), radio(Kind::Bluetooth, "BT", true)];
        let mut a = airplane(&t);
        a.enter(Some(&r)).unwrap();
        r[1].on.set(true);
        a.observe(&r);
        assert!(a.active(Some(&r)));
        assert_eq!(recorded(&t), Some(vec!["Wi-Fi".into()]));
        r[1].on.set(false);
        a.leave(Some(&r)).unwrap();
        assert_eq!(states(&r), [true, false], "la que se tocó a mano queda como la dejaron");
        // Con todas encendidas a mano, el modo avión terminó.
        a.enter(Some(&r)).unwrap();
        r[0].on.set(true);
        a.observe(&r);
        assert!(!a.active(Some(&r)) && recorded(&t).is_none());
    }
    #[test]
    fn un_adaptador_renombrado_se_reconoce_si_es_el_unico() {
        let t = Temp::new("nombre");
        let mut a = airplane(&t);
        a.enter(Some(&[radio(Kind::Wifi, "Viejo", true)])).unwrap();
        let one = [radio(Kind::Wifi, "Nuevo", false)];
        a.leave(Some(&one)).unwrap();
        assert_eq!(states(&one), [true]);
        a.enter(Some(&[radio(Kind::Wifi, "Viejo", true)])).unwrap();
        let two = [radio(Kind::Wifi, "Uno", false), radio(Kind::Wifi, "Dos", false)];
        assert!(a.leave(Some(&two)).is_err());
        assert_eq!(states(&two), [false, false], "ante la duda, ninguno");
        assert!(recorded(&t).is_some());
    }
    #[test]
    fn resumen() {
        let r = [radio(Kind::Wifi, "A", false), radio(Kind::Wifi, "B", true)];
        let s = summary(&r, false, Some("Casa".into()));
        assert_eq!((s.wifi, s.bluetooth, s.network.as_deref()), (Some(true), None, Some("Casa")));
        assert_eq!(summary(&r[..1], true, Some("Casa".into())).network, None);
    }
}
