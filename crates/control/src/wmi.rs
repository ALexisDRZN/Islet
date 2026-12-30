//! Brillo de la pantalla integrada por WMI (`root\WMI`).
use crate::util::{take_pwstr, Mail};
use windows::core::{implement_decl, w, Error, Ref, Result, BSTR, HRESULT, PCWSTR};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VariantToBuffer, VariantToStringAlloc, VariantToUInt32, VARIANT};
use windows::Win32::System::Wmi::*;

const LIMIT_MS: i32 = 5_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Panel { pub id: String, pub level: u8, /// Los que admite la pantalla, en orden; vacío si no los dice.
    pub levels: Vec<u8> }

/// Lo que llega por el aviso de Windows.
pub enum Notice { Changed { id: String, level: u8 }, /// El servicio se detuvo: hay que volver a suscribirse.
    Lost }

pub struct Wmi { services: IWbemServices, sink: Option<IWbemObjectSink> }
impl Wmi {
    pub fn connect() -> Result<Self> {
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let empty = BSTR::new();
            let services = locator.ConnectServer(&BSTR::from(r"ROOT\WMI"), &empty, &empty, &empty, 0, &empty, None)?;
            blanket(&services)?;
            Ok(Self { services, sink: None })
        }
    }
    /// Avisos de cambio, sin sondeo: WMI llama desde un hilo suyo. En un equipo sin pantalla integrada falla.
    pub fn subscribe<M: Send + 'static>(&mut self, mail: Mail<M>, wrap: fn(Notice) -> M) -> Result<()> {
        let sink: IWbemObjectSink = Sink(Box::new(move |n| mail.send(wrap(n)))).into();
        unsafe { self.services.ExecNotificationQueryAsync(&BSTR::from("WQL"), &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"), WBEM_GENERIC_FLAG_TYPE(0), None, &sink)?; }
        self.sink = Some(sink);
        Ok(())
    }
    /// Las pantallas integradas encendidas; falla si el equipo no tiene ninguna.
    pub fn panels(&self) -> Result<Vec<Panel>> {
        Ok(self.query("SELECT * FROM WmiMonitorBrightness WHERE Active = TRUE")?.iter().filter_map(|o| {
            let count = number(o, w!("Levels")).unwrap_or(0).min(256);
            let mut levels = vec![0u8; count as usize];
            let read = get(o, w!("Level")).and_then(|v| unsafe { VariantToBuffer(&v, levels.as_mut_ptr().cast(), count) });
            if read.is_err() { levels.clear(); }
            levels.sort_unstable();
            Some(Panel { id: string(o, w!("InstanceName")).ok()?, level: percent(number(o, w!("CurrentBrightness")).ok()?), levels })
        }).collect())
    }
    pub fn set(&self, id: &str, level: u8) -> Result<()> {
        unsafe {
            let target = self.query("SELECT * FROM WmiMonitorBrightnessMethods")?.into_iter()
                .find(|o| string(o, w!("InstanceName")).is_ok_and(|n| n == id)).ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let mut class = None;
            self.services.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)?;
            let mut signature = None;
            class.ok_or_else(|| Error::from_hresult(E_FAIL))?.GetMethod(w!("WmiSetBrightness"), 0, &mut signature, std::ptr::null_mut())?;
            let input = signature.ok_or_else(|| Error::from_hresult(E_FAIL))?.SpawnInstance(0)?;
            // Timeout: segundos que tarda la transición.
            input.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            input.Put(w!("Brightness"), 0, &VARIANT::from(level), 0)?;
            self.services.ExecMethod(&BSTR::from(string(&target, w!("__PATH"))?), &BSTR::from("WmiSetBrightness"), WBEM_GENERIC_FLAG_TYPE(0), None, &input, None, None)
        }
    }
    fn query(&self, text: &str) -> Result<Vec<IWbemClassObject>> {
        unsafe {
            let rows = self.services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(text), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
            blanket(&rows)?;
            let mut list = Vec::new();
            loop {
                let (mut row, mut count) = ([None], 0);
                rows.Next(LIMIT_MS, &mut row, &mut count).ok()?;
                match row { [Some(object)] if count == 1 => list.push(object), _ => return Ok(list) }
            }
        }
    }
}
impl Drop for Wmi {
    fn drop(&mut self) { if let Some(sink) = &self.sink { let _ = unsafe { self.services.CancelAsyncCall(sink) }; } }
}

/// WMI solo atiende si puede actuar en nombre de quien pregunta. Va por interfaz: convertirla antes a IUnknown configuraría otra.
unsafe fn blanket(proxy: impl windows::core::Param<windows::core::IUnknown>) -> Result<()> {
    unsafe { CoSetProxyBlanket(proxy, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE) }
}
fn get(object: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { object.Get(name, 0, &mut value, None, None)?; }
    Ok(value)
}
fn number(object: &IWbemClassObject, name: PCWSTR) -> Result<u32> { unsafe { VariantToUInt32(&get(object, name)?) } }
fn string(object: &IWbemClassObject, name: PCWSTR) -> Result<String> { Ok(take_pwstr(unsafe { VariantToStringAlloc(&get(object, name)?)? })) }
fn percent(value: u32) -> u8 { value.min(100) as u8 }

struct Sink(Box<dyn Fn(Notice) + Send + Sync>);
implement_decl! { impl Sink as Sink_Impl: [IWbemObjectSink] }
impl IWbemObjectSink_Impl for Sink_Impl {
    fn Indicate(&self, count: i32, objects: *const Option<IWbemClassObject>) -> Result<()> {
        if objects.is_null() { return Ok(()); }
        for object in unsafe { std::slice::from_raw_parts(objects, count.max(0) as usize) }.iter().flatten() {
            if let (Ok(id), Ok(level)) = (string(object, w!("InstanceName")), number(object, w!("Brightness"))) { self.0(Notice::Changed { id, level: percent(level) }); }
        }
        Ok(())
    }
    fn SetStatus(&self, _: i32, result: HRESULT, _: &BSTR, _: Ref<IWbemClassObject>) -> Result<()> {
        if result.is_err() { self.0(Notice::Lost); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Solo lee. `cargo test -- --ignored --nocapture`; en un equipo sin pantalla integrada falla.
    #[test]
    #[ignore]
    fn lee_la_pantalla_integrada() {
        let _com = crate::util::Com::enter(windows::Win32::System::Com::COINIT_MULTITHREADED);
        let panels = Wmi::connect().unwrap().panels().unwrap();
        println!("{:?}", panels.iter().map(|p| (p.level, p.levels.len())).collect::<Vec<_>>());
        assert!(!panels.is_empty());
    }
}
