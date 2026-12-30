//! Nombre de la red Wi-Fi conectada, según la lista de redes de Windows.
//!
//! Las funciones de Wi-Fi que dan el SSID exigen el permiso de ubicación desde Windows 11 24H2 y abren un aviso. La
//! lista de redes (NLM) no: da el nombre del perfil, que es el SSID salvo que el usuario lo haya cambiado.
use windows::core::{Result, GUID};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::NetworkManagement::IpHelper::{ConvertInterfaceGuidToLuid, GetIfEntry2, IF_TYPE_IEEE80211, MIB_IF_ROW2};
use windows::Win32::Networking::NetworkListManager::{INetworkConnection, INetworkListManager, NetworkListManager};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// None sin Wi-Fi conectado o si Windows no da el nombre.
pub fn wifi_name() -> Option<String> { read().ok().flatten() }

fn read() -> Result<Option<String>> {
    unsafe {
        let manager: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let connections = manager.GetNetworkConnections()?;
        loop {
            let (mut item, mut count): ([Option<INetworkConnection>; 1], u32) = ([None], 0);
            connections.Next(&mut item, Some(&mut count))?;
            let [Some(connection)] = item else { return Ok(None) };
            if connection.IsConnected()?.as_bool() && is_wifi(&connection.GetAdapterId()?) {
                let name = connection.GetNetwork()?.GetName()?.display().to_string();
                return Ok(Some(name).filter(|n| !n.trim().is_empty()));
            }
        }
    }
}
fn is_wifi(adapter: &GUID) -> bool {
    unsafe {
        let mut row = MIB_IF_ROW2::default();
        ConvertInterfaceGuidToLuid(adapter, &mut row.InterfaceLuid) == ERROR_SUCCESS && GetIfEntry2(&mut row) == ERROR_SUCCESS && row.Type == IF_TYPE_IEEE80211
    }
}
