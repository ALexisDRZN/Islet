//! Batería de los dispositivos Bluetooth conectados: la que Windows enseña en Configuración, con aviso si queda poca.
//!
//! Solo aparecen los que informan su batería por el perfil manos libres o por el servicio de batería de Bluetooth LE.
use crate::util::{text, Debounce, Link, Mail, Worker};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use windows::core::{Result, GUID, PCWSTR};
use windows::Win32::Devices::DeviceQuery::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;

/// Batería de un dispositivo Bluetooth, en porcentaje. No está en los encabezados públicos, pero no cambia desde Windows 10.
const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
/// Avisos: al bajar de cada nivel, una vez.
const LOW: [u8; 2] = [20, 10];
/// Cuánto tiene que subir para volver a avisar.
const REARM: u8 = 5;

#[derive(Clone, PartialEq)]
pub struct Device { pub id: String, pub name: String, pub percent: u8 }
impl std::fmt::Debug for Device {
    /// Sin el nombre, que suele llevar el de su dueño.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Device({} %)", self.percent) }
}
#[derive(Clone, Debug)]
pub enum BatteryEvent {
    /// Los conectados, por nombre. Llega al empezar y cuando cambia.
    Devices(Vec<Device>),
    /// Bajó de 20 % o de 10 %. Una vez por nivel; después de su `Devices`.
    Low(Device),
}
pub type BatteryCallback = Arc<dyn Fn(BatteryEvent) + Send + Sync>;

pub struct Batteries { _worker: Worker<()> }
impl Batteries {
    pub fn start(callback: BatteryCallback) -> Self { Self { _worker: Worker::spawn("bateria-bt", move |link| run(link, callback)) } }
}

/// Lo que dice Windows de una pieza del dispositivo: unos audífonos son varias.
#[derive(Clone, Debug, PartialEq)]
struct Part { container: String, percent: u8 }

/// Junta las piezas de cada dispositivo conectado. `describe` da el nombre si está conectado.
fn join(parts: &[Part], describe: impl Fn(&str) -> Option<String>) -> Vec<Device> {
    let mut list: Vec<Device> = Vec::new();
    for part in parts.iter().filter(|p| p.percent <= 100) {
        match list.iter_mut().find(|d| d.id == part.container) {
            Some(d) => d.percent = d.percent.min(part.percent),
            None => list.extend(describe(&part.container).map(|name| Device { id: part.container.clone(), name, percent: part.percent })),
        }
    }
    list.sort_by_cached_key(|d| (d.name.to_lowercase(), d.id.clone()));
    list
}

/// Niveles ya avisados por dispositivo; se recuerdan aunque se desconecte.
#[derive(Default)]
struct Alarms(HashMap<String, usize>);
impl Alarms {
    fn check(&mut self, devices: &[Device]) -> Vec<Device> {
        devices.iter().filter(|d| {
            let told = self.0.entry(d.id.clone()).or_default();
            let depth = LOW.iter().filter(|l| d.percent <= **l).count();
            while *told > 0 && d.percent >= LOW[*told - 1] + REARM { *told -= 1; }
            let new = depth > *told;
            *told = depth.max(*told);
            new
        }).cloned().collect()
    }
}

fn run(link: Link<()>, callback: BatteryCallback) {
    // Dos consultas: la batería cambia en las piezas y la conexión, en el dispositivo entero.
    let _parts = Query::watch(DevObjectTypeDevice, &[BATTERY], Some(BATTERY), &link.mail);
    let _containers = Query::watch(DevObjectTypeDeviceContainer, &[DEVPKEY_DeviceContainer_IsConnected], None, &link.mail);
    let mut changed = Debounce::new(400, 3_000);
    let mut alarms = Alarms::default();
    let mut sent = None;
    changed.touch();
    while let Some(batch) = link.next(changed.due()) {
        if !batch.is_empty() { changed.touch(); }
        if !changed.take() { continue; }
        let Ok(parts) = parts() else { continue };
        let devices = join(&parts, describe);
        if sent.as_ref() == Some(&devices) { continue; }
        let low = alarms.check(&devices);
        sent = Some(devices.clone());
        callback(BatteryEvent::Devices(devices));
        for device in low { callback(BatteryEvent::Low(device)); }
    }
}

fn wanted(key: DEVPROPKEY) -> DEVPROPCOMPKEY { DEVPROPCOMPKEY { Key: key, Store: DEVPROP_STORE_SYSTEM, LocaleName: PCWSTR::null() } }
fn has(key: DEVPROPKEY) -> DEVPROP_FILTER_EXPRESSION {
    DEVPROP_FILTER_EXPRESSION { Operator: DEVPROP_OPERATOR_EXISTS, Property: DEVPROPERTY { CompKey: wanted(key), ..Default::default() } }
}

/// Consulta viva: Windows llama cuando aparece, cambia o se va algo que cumpla el filtro.
struct Query { handle: HDEVQUERY, _mail: Box<Mail<()>> }
impl Query {
    fn watch(kind: DEV_OBJECT_TYPE, properties: &[DEVPROPKEY], filter: Option<DEVPROPKEY>, mail: &Mail<()>) -> Result<Self> {
        unsafe extern "system" fn changed(_: HDEVQUERY, context: *const c_void, data: *const DEV_QUERY_RESULT_ACTION_DATA) {
            unsafe { if (*data).Action != DevQueryResultStateChange { (*context.cast::<Mail<()>>()).send(()); } }
        }
        let mail = Box::new(mail.clone());
        let properties: Vec<_> = properties.iter().copied().map(wanted).collect();
        let filter = filter.map(|key| [has(key)]);
        let handle = unsafe { DevCreateObjectQuery(kind, DevQueryFlagUpdateResults.0 as u32, Some(&properties), filter.as_ref().map(|f| f.as_slice()), Some(changed), Some((&raw const *mail).cast()))? };
        Ok(Self { handle, _mail: mail })
    }
}
// Cerrar espera a que termine la llamada en curso; por eso `_mail` se suelta después.
impl Drop for Query { fn drop(&mut self) { unsafe { DevCloseObjectQuery(self.handle) } } }

fn parts() -> Result<Vec<Part>> {
    let properties = [wanted(BATTERY), wanted(DEVPKEY_Device_ContainerId)];
    let (mut count, mut objects) = (0, std::ptr::null_mut());
    unsafe {
        DevGetObjects(DevObjectTypeDevice, DevQueryFlagNone.0 as u32, Some(&properties), Some(&[has(BATTERY)]), &mut count, &mut objects)?;
        if objects.is_null() { return Ok(Vec::new()); }
        let list = std::slice::from_raw_parts(objects, count as usize);
        let parts = list.iter().filter_map(|o| {
            let found = std::slice::from_raw_parts(o.pProperties, o.cPropertyCount as usize);
            let percent = *bytes(found, &BATTERY, DEVPROP_TYPE_BYTE)?.first()?;
            let id: [u8; 16] = bytes(found, &DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID)?.try_into().ok()?;
            let id = std::mem::transmute::<[u8; 16], GUID>(id);
            Some(Part { container: format!("{{{id:?}}}"), percent })
        }).collect();
        DevFreeObjects(list);
        Ok(parts)
    }
}
/// Nombre del dispositivo, solo si está conectado: la batería de uno apagado es la última que dijo.
fn describe(container: &str) -> Option<String> {
    let properties = [wanted(DEVPKEY_DeviceContainer_FriendlyName), wanted(DEVPKEY_DeviceContainer_IsConnected)];
    let id = crate::util::wide(container);
    let (mut count, mut list) = (0, std::ptr::null_mut());
    unsafe {
        DevGetObjectProperties(DevObjectTypeDeviceContainer, PCWSTR(id.as_ptr()), DevQueryFlagNone.0 as u32, &properties, &mut count, &mut list).ok()?;
        if list.is_null() { return None; }
        let found = std::slice::from_raw_parts(list, count as usize);
        // DEVPROP_BOOLEAN: -1 es verdadero.
        let connected = bytes(found, &DEVPKEY_DeviceContainer_IsConnected, DEVPROP_TYPE_BOOLEAN).is_some_and(|b| b[0] != 0);
        let name = bytes(found, &DEVPKEY_DeviceContainer_FriendlyName, DEVPROP_TYPE_STRING)
            .map(|b| text(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()).trim().to_owned());
        DevFreeObjectProperties(found);
        connected.then(|| name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Dispositivo Bluetooth".into()))
    }
}
unsafe fn bytes<'a>(list: &'a [DEVPROPERTY], key: &DEVPROPKEY, kind: DEVPROPTYPE) -> Option<&'a [u8]> {
    let p = list.iter().find(|p| p.CompKey.Key == *key && p.Type == kind && !p.Buffer.is_null() && p.BufferSize > 0)?;
    Some(unsafe { std::slice::from_raw_parts(p.Buffer.cast(), p.BufferSize as usize) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(id: &str, percent: u8) -> Device { Device { id: id.into(), name: id.into(), percent } }

    #[test]
    fn junta_las_piezas_de_lo_conectado() {
        let part = |c: &str, percent| Part { container: c.into(), percent };
        let list = join(&[part("ratón", 90), part("audífonos", 70), part("audífonos", 60), part("apagado", 5), part("ratón", 255)],
            |c| (c != "apagado").then(|| c.to_uppercase()));
        assert_eq!(list.iter().map(|d| (d.name.as_str(), d.percent)).collect::<Vec<_>>(), [("AUDÍFONOS", 60), ("RATÓN", 90)]);
    }
    #[test]
    fn avisa_una_vez_por_nivel() {
        let mut a = Alarms::default();
        let mut low = |p| a.check(&[device("x", p)]).len();
        assert_eq!([low(60), low(20), low(18), low(21), low(19)], [0, 1, 0, 0, 0], "oscilar no repite el aviso");
        assert_eq!([low(10), low(9)], [1, 0]);
        assert_eq!([low(16), low(10)], [0, 1], "subió y volvió a bajar");
        assert_eq!([low(100), low(8)], [0, 1], "un salto avisa una sola vez");
    }
    #[test]
    fn el_nombre_no_sale_en_depuracion() { assert_eq!(format!("{:?}", device("De Alguien", 7)), "Device(7 %)"); }
}
