//! VPN configuradas en Windows, con RAS (lo mismo que usa `rasdial`). Las de programas propios (WireGuard, etc.) no
//! aparecen aquí: no son conexiones de Windows.
use crate::util::{open_settings, text, wide, Debounce, Link, Mail, Watched, Worker};
use std::collections::HashSet;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::NetworkManagement::Rras::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VpnState { Off, Connecting, On }
#[derive(Clone, PartialEq)]
pub struct Vpn { pub id: String, pub name: String, pub state: VpnState }
impl std::fmt::Debug for Vpn {
    /// Sin el nombre, que suele ser el de una empresa: que no acabe en un registro.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Vpn({:?})", self.state) }
}
#[derive(Clone, Debug)]
pub enum VpnEvent {
    /// Por nombre. Vacía si no hay ninguna configurada: ofrecer `open_vpn_settings`. Llega al empezar y cuando cambia.
    List(Vec<Vpn>),
    /// No conectó; `message` viene de Windows. Si faltan datos (contraseña, certificado) solo se dan en `open_vpn_settings`.
    Failed { id: String, message: String },
}
pub type VpnCallback = Arc<dyn Fn(VpnEvent) + Send + Sync>;

enum Msg { Changed, Connect(String), Disconnect(String), Dialed(String, Option<String>) }

pub struct Vpns(Worker<Msg>);
impl Vpns {
    pub fn start(callback: VpnCallback) -> Self { Self(Worker::spawn("vpn", move |link| run(link, callback))) }
    /// Usa las credenciales guardadas en Windows; nunca abre ventanas.
    pub fn connect(&self, id: &str) { self.0.mail.send(Msg::Connect(id.into())); }
    /// También cancela una conexión a medias.
    pub fn disconnect(&self, id: &str) { self.0.mail.send(Msg::Disconnect(id.into())); }
    /// Vuelve a leer la lista. Llamarlo al abrir la vista: crear o borrar una VPN en Windows no avisa.
    pub fn refresh(&self) { self.0.mail.send(Msg::Changed); }
}
pub fn open_vpn_settings() { open_settings("ms-settings:network-vpn"); }

/// Una entrada de la agenda de Windows.
#[derive(Clone, Debug, PartialEq)]
struct Entry { name: String, book: String }
impl Entry {
    fn id(&self) -> String { format!("{}|{}", self.book.to_lowercase(), self.name) }
}

trait Ras {
    fn entries(&self) -> Vec<Entry>;
    /// Conexiones en curso y si ya están establecidas.
    fn connections(&self) -> Vec<(Entry, bool)>;
    fn hang_up(&self, entry: &Entry);
    /// Empieza a conectar sin esperar; el resultado llega después.
    fn dial(&self, entry: Entry);
}

struct Control<R> { ras: R, dialing: HashSet<String> }
impl<R: Ras> Control<R> {
    fn list(&self) -> Vec<Vpn> {
        let live = self.ras.connections();
        let mut list: Vec<Vpn> = self.ras.entries().into_iter().map(|e| {
            let id = e.id();
            let state = match live.iter().find(|(c, _)| c.id() == id) {
                Some((_, true)) => VpnState::On,
                Some((_, false)) => VpnState::Connecting,
                None if self.dialing.contains(&id) => VpnState::Connecting,
                None => VpnState::Off,
            };
            Vpn { id, name: e.name, state }
        }).collect();
        list.sort_by_cached_key(|v| (v.name.to_lowercase(), v.id.clone()));
        list
    }
    fn connect(&mut self, id: &str) {
        if self.list().iter().any(|v| v.id == id && v.state == VpnState::Off) {
            if let Some(entry) = self.ras.entries().into_iter().find(|e| e.id() == id) {
                self.dialing.insert(id.into());
                self.ras.dial(entry);
            }
        }
    }
    fn disconnect(&mut self, id: &str) {
        for (entry, _) in self.ras.connections().iter().filter(|(e, _)| e.id() == id) { self.ras.hang_up(entry); }
    }
}

fn run(link: Link<Msg>, callback: VpnCallback) {
    let mail = link.mail.clone();
    let _changes = Watched::event(
        |event| unsafe { RasConnectionNotificationW(HRASCONN(INVALID_HANDLE_VALUE.0), event, RASCN_Connection | RASCN_Disconnection) } == ERROR_SUCCESS.0,
        move || mail.send(Msg::Changed));
    let mut control = Control { ras: Windows { mail: link.mail.clone() }, dialing: HashSet::new() };
    let mut changed = Debounce::new(100, 500);
    let mut sent = None;
    let mut read = true;
    loop {
        if read {
            let list = control.list();
            if sent.as_ref() != Some(&list) {
                sent = Some(list.clone());
                callback(VpnEvent::List(list));
            }
        }
        let Some(batch) = link.next(changed.due()) else { return };
        read = false;
        for msg in batch {
            read |= !matches!(msg, Msg::Changed);
            match msg {
                Msg::Changed => changed.touch(),
                Msg::Connect(id) => control.connect(&id),
                Msg::Disconnect(id) => control.disconnect(&id),
                Msg::Dialed(id, error) => {
                    control.dialing.remove(&id);
                    if let Some(message) = error { callback(VpnEvent::Failed { id, message }); }
                }
            }
        }
        read |= changed.take();
    }
}

struct Windows { mail: Mail<Msg> }
impl Windows {
    fn live(&self) -> Vec<(HRASCONN, Entry, bool)> {
        let all = fetch(|p, bytes, count| unsafe { RasEnumConnectionsW(p, bytes, count) }, RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() });
        all.into_iter().map(|c| {
            let (name, book) = (c.szEntryName, c.szPhonebook);
            let mut status = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..Default::default() };
            let up = unsafe { RasGetConnectStatusW(c.hrasconn, &mut status) } == ERROR_SUCCESS.0 && status.rasconnstate == RASCS_Connected;
            (c.hrasconn, Entry { name: text(&name), book: text(&book) }, up)
        }).collect()
    }
}
impl Ras for Windows {
    fn entries(&self) -> Vec<Entry> {
        // Sin agenda: Windows junta la del usuario y la de todo el equipo.
        let all = fetch(|p, bytes, count| unsafe { RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), p, bytes, count) }, RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, ..Default::default() });
        all.into_iter().map(|e| Entry { name: text(&e.szEntryName), book: text(&e.szPhonebookPath) }).filter(is_vpn).collect()
    }
    fn connections(&self) -> Vec<(Entry, bool)> { self.live().into_iter().map(|(_, e, up)| (e, up)).collect() }
    fn hang_up(&self, entry: &Entry) {
        for (connection, ..) in self.live().iter().filter(|(_, e, _)| e.id() == entry.id()) { unsafe { RasHangUpW(*connection); } }
    }
    /// Conectar puede tardar un minuto: va en su propio hilo, y Islet no lo espera al cerrar.
    fn dial(&self, entry: Entry) {
        let (mail, id) = (self.mail.clone(), entry.id());
        let started = thread::Builder::new().name("islet-vpn-marcar".into()).spawn({
            let id = id.clone();
            move || { let error = dial(&entry).err(); mail.send(Msg::Dialed(id, error)); }
        });
        if started.is_err() { self.mail.send(Msg::Dialed(id, Some("No se pudo iniciar la conexión.".into()))); }
        // Mientras se establece no llega ningún aviso de Windows: el estado sale de `dialing`.
    }
}

/// Las listas de RAS se piden dos veces: el tamaño y el contenido. `first` lleva el tamaño de la estructura.
fn fetch<T: Copy>(ask: impl Fn(Option<*mut T>, *mut u32, *mut u32) -> u32, first: T) -> Vec<T> {
    let (mut bytes, mut count) = (size_of::<T>() as u32, 0);
    let mut list = vec![first];
    for _ in 0..3 {
        let result = ask(Some(list.as_mut_ptr()), &mut bytes, &mut count);
        if result == ERROR_SUCCESS.0 { list.truncate(count as usize); return list; }
        if result != ERROR_BUFFER_TOO_SMALL { break; }
        list = vec![first; (bytes as usize).div_ceil(size_of::<T>())];
        bytes = size_of_val(list.as_slice()) as u32;
    }
    Vec::new()
}

fn is_vpn(entry: &Entry) -> bool {
    let (book, name) = (wide(&entry.book), wide(&entry.name));
    let mut bytes = 0;
    unsafe {
        RasGetEntryPropertiesW(PCWSTR(book.as_ptr()), PCWSTR(name.as_ptr()), None, &mut bytes, None, None);
        if bytes == 0 { return false; }
        // El tamaño que pide Windows incluye números de respaldo detrás de la estructura.
        let mut buffer = vec![0u64; (bytes as usize).max(size_of::<RASENTRYW>()).div_ceil(8)];
        let properties = buffer.as_mut_ptr().cast::<RASENTRYW>();
        (*properties).dwSize = size_of::<RASENTRYW>() as u32;
        RasGetEntryPropertiesW(PCWSTR(book.as_ptr()), PCWSTR(name.as_ptr()), Some(properties), &mut bytes, None, None) == ERROR_SUCCESS.0 && (*properties).dwType == RASET_Vpn
    }
}

fn dial(entry: &Entry) -> Result<(), String> {
    let (book, name) = (wide(&entry.book), wide(&entry.name));
    let mut params = RASDIALPARAMSW { dwSize: size_of::<RASDIALPARAMSW>() as u32, ..Default::default() };
    let mut entry_name = [0u16; 257];
    let len = (name.len() - 1).min(256);
    entry_name[..len].copy_from_slice(&name[..len]);
    params.szEntryName = entry_name;
    let mut extensions = RASDIALEXTENSIONS { dwSize: size_of::<RASDIALEXTENSIONS>() as u32, ..Default::default() };
    unsafe {
        // Usuario y contraseña guardados; la contraseña llega como una marca que solo Windows entiende.
        let mut saved = BOOL::default();
        RasGetEntryDialParamsW(PCWSTR(book.as_ptr()), &mut params, &mut saved);
        let mut identity = std::ptr::null_mut();
        // Falla en las conexiones que no usan EAP: entonces basta con lo anterior.
        if RasGetEapUserIdentityW(PCWSTR(book.as_ptr()), PCWSTR(name.as_ptr()), RASEAPF_NonInteractive, HWND::default(), &mut identity) == ERROR_SUCCESS.0 && !identity.is_null() {
            params.szUserName = (*identity).szUserName;
            extensions.RasEapInfo = RASEAPINFO { dwSizeofEapInfo: (*identity).dwSizeofEapInfo, pbEapInfo: (&raw mut (*identity).pbEapInfo).cast() };
        }
        let mut connection = HRASCONN::default();
        // Sin función de aviso, RasDial espera hasta conectar o fallar.
        let result = RasDialW(Some(&extensions), PCWSTR(book.as_ptr()), &params, 0, None, &mut connection);
        if !identity.is_null() { RasFreeEapUserIdentityW(identity); }
        // No dejar la contraseña en memoria.
        std::ptr::write_volatile(&raw mut params, RASDIALPARAMSW::default());
        if result == ERROR_SUCCESS.0 { return Ok(()); }
        // Aunque falle, RAS deja la conexión reservada hasta colgarla.
        if connection != HRASCONN::default() {
            RasHangUpW(connection);
            thread::sleep(Duration::from_millis(500));
        }
        Err(error_text(result))
    }
}
fn error_text(code: u32) -> String {
    let mut buffer = [0u16; 512];
    let known = unsafe { RasGetErrorStringW(code, &mut buffer) } == ERROR_SUCCESS.0;
    let message = text(&buffer).split_whitespace().collect::<Vec<_>>().join(" ");
    if known && !message.is_empty() { message } else { format!("Windows no pudo conectar (error {code}).") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct Fake { live: RefCell<Vec<(Entry, bool)>>, dialed: RefCell<Vec<String>> }
    fn entry(name: &str) -> Entry { Entry { name: name.into(), book: r"C:\U\RasPhone.pbk".into() } }
    impl Ras for Fake {
        fn entries(&self) -> Vec<Entry> { vec![entry("trabajo"), entry("Casa")] }
        fn connections(&self) -> Vec<(Entry, bool)> { self.live.borrow().clone() }
        fn hang_up(&self, e: &Entry) { self.live.borrow_mut().retain(|(l, _)| l != e); }
        fn dial(&self, e: Entry) { self.dialed.borrow_mut().push(e.name); }
    }
    fn states(c: &Control<Fake>) -> Vec<(String, VpnState)> { c.list().into_iter().map(|v| (v.name, v.state)).collect() }

    #[test]
    fn conecta_una_sola_vez_y_desconecta() {
        let mut c = Control { ras: Fake::default(), dialing: HashSet::new() };
        let id = entry("trabajo").id();
        c.connect(&id);
        c.connect(&id);
        c.connect("inventada");
        assert_eq!(*c.ras.dialed.borrow(), ["trabajo"]);
        assert_eq!(states(&c), [("Casa".into(), VpnState::Off), ("trabajo".into(), VpnState::Connecting)]);
        // Windows escribe la ruta de la agenda con otras mayúsculas en la lista de conexiones.
        c.ras.live.borrow_mut().push((Entry { book: r"c:\u\rasphone.pbk".into(), ..entry("trabajo") }, true));
        c.dialing.clear();
        assert_eq!(states(&c)[1].1, VpnState::On);
        c.disconnect(&id);
        assert_eq!(states(&c)[1].1, VpnState::Off);
    }
    #[test]
    fn el_nombre_no_sale_en_depuracion() {
        let v = Vpn { id: "x".into(), name: "Empresa".into(), state: VpnState::On };
        assert_eq!(format!("{v:?}"), "Vpn(On)");
    }
    /// Lecturas de verdad: los tamaños de estructura que RAS exige, sin mostrar nada.
    #[test]
    fn windows_acepta_las_estructuras() {
        let mut one = RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() };
        let (mut bytes, mut count) = (size_of::<RASCONNW>() as u32, 0);
        let r = unsafe { RasEnumConnectionsW(Some(&mut one), &mut bytes, &mut count) };
        assert!(r == 0 || r == ERROR_BUFFER_TOO_SMALL, "conexiones: {r}");
        let mut one = RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, ..Default::default() };
        let (mut bytes, mut count) = (size_of::<RASENTRYNAMEW>() as u32, 0);
        let r = unsafe { RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), Some(&mut one), &mut bytes, &mut count) };
        assert!(r == 0 || r == ERROR_BUFFER_TOO_SMALL, "agenda: {r}");
        assert!(error_text(691).chars().count() > 10);
        // Con el nombre vacío RAS da los valores de fábrica, y con ellos el tamaño que espera.
        let mut properties = RASENTRYW { dwSize: size_of::<RASENTRYW>() as u32, ..Default::default() };
        let mut bytes = size_of::<RASENTRYW>() as u32;
        let r = unsafe { RasGetEntryPropertiesW(PCWSTR::null(), windows::core::w!(""), Some(&mut properties), &mut bytes, None, None) };
        assert!(r == 0, "propiedades: {r}, {bytes} bytes");
    }
    /// Marca una entrada que no existe en una agenda que no existe: no toca la red. Confirma que RAS acepta lo que se le pasa.
    #[test]
    fn marcar_lo_que_no_existe_se_explica() {
        let missing = Entry { name: "islet-no-existe".into(), book: std::env::temp_dir().join("islet-no-existe.pbk").to_string_lossy().into() };
        let error = dial(&missing).unwrap_err();
        println!("{error}");
        assert_ne!(error, error_text(ERROR_INVALID_SIZE), "tamaño de estructura");
        assert!(!is_vpn(&missing));
    }
    #[test]
    fn listas_que_crecen_entre_una_pregunta_y_otra() {
        let calls = RefCell::new(0);
        let list = fetch(|p, bytes, count| unsafe {
            *calls.borrow_mut() += 1;
            let need = 4 * (*calls.borrow() + 1).min(3);
            if *bytes < need { *bytes = need; return ERROR_BUFFER_TOO_SMALL; }
            *p.unwrap() = 9u32;
            *count = 3;
            0
        }, 7u32);
        assert_eq!(list, [9, 7, 7]);
    }
}
