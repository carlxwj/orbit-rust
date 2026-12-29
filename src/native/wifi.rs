use super::*;
use crate::model::WifiInfo;
use std::ptr::null_mut;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;

/// `None` sans Wi-Fi connecté.
pub fn read() -> Read<Option<WifiInfo>> {
    let (mut version, mut handle) = (0, HANDLE::default());
    // SAFETY : sorties vivantes. Un échec veut dire service arrêté ou absent : pas de Wi-Fi. La poignée est fermée ici.
    unsafe {
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
            return Ok(None);
        }
        let result = connected(handle);
        WlanCloseHandle(handle, None);
        result
    }
}

unsafe fn connected(handle: HANDLE) -> Read<Option<WifiInfo>> {
    let mut list = null_mut();
    // SAFETY : en cas de succès, `list` contient dwNumberOfItems cartes contiguës, copiées avant d'être libérées.
    let interfaces = unsafe {
        if WlanEnumInterfaces(handle, None, &mut list) != 0 || list.is_null() {
            return Ok(None);
        }
        let first = &raw const (*list).InterfaceInfo as *const WLAN_INTERFACE_INFO;
        let interfaces = std::slice::from_raw_parts(first, (*list).dwNumberOfItems as usize).to_vec();
        WlanFreeMemory(list.cast());
        interfaces
    };
    for interface in interfaces.iter().filter(|i| i.isState == wlan_interface_state_connected) {
        let (mut size, mut data) = (0, null_mut());
        // SAFETY : la taille rendue est vérifiée avant la copie, puis le bloc est libéré.
        let (code, found) = unsafe {
            let code =
                WlanQueryInterface(handle, &interface.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
            let valid = code == 0 && !data.is_null() && size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>();
            let found = valid.then(|| data.cast::<WLAN_CONNECTION_ATTRIBUTES>().read_unaligned());
            if code == 0 && !data.is_null() {
                WlanFreeMemory(data);
            }
            (code, found)
        };
        // Windows refuse le nom du réseau quand la localisation est coupée.
        if code == ERROR_ACCESS_DENIED.0 {
            return Err(MetricState::PermissionRequired);
        }
        if let Some(info) = found.and_then(|a| info(&a.wlanAssociationAttributes)) {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

/// Débits de liaison en Mbit/s (Windows les donne en kbit/s). Un réseau au nom masqué est vide : rien à montrer.
fn info(a: &WLAN_ASSOCIATION_ATTRIBUTES) -> Option<WifiInfo> {
    let ssid = &a.dot11Ssid.ucSSID[..(a.dot11Ssid.uSSIDLength as usize).min(32)];
    (!ssid.is_empty()).then(|| WifiInfo {
        ssid: String::from_utf8_lossy(ssid).into_owned(),
        signal: a.wlanSignalQuality.min(100) as f64,
        rx: a.ulRxRate as f64 / 1000.0,
        tx: a.ulTxRate as f64 / 1000.0,
        band: "Non disponible".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn association() {
        let mut a = WLAN_ASSOCIATION_ATTRIBUTES { wlanSignalQuality: 82, ulRxRate: 866_700, ulTxRate: 780_000, ..Default::default() };
        assert_eq!(info(&a), None);
        a.dot11Ssid.ucSSID[..5].copy_from_slice("Démo".as_bytes());
        a.dot11Ssid.uSSIDLength = 5;
        let got = info(&a).unwrap();
        assert_eq!((got.ssid.as_str(), got.signal, got.rx, got.tx), ("Démo", 82.0, 866.7, 780.0));
        // Longueur incohérente et octets qui ne sont pas de l'UTF-8.
        a.dot11Ssid = DOT11_SSID { uSSIDLength: u32::MAX, ucSSID: [0xFF; 32] };
        assert_eq!(info(&a).unwrap().ssid.chars().count(), 32);
    }

    #[test]
    #[ignore = "matériel réel"]
    fn wifi_reel() {
        let start = std::time::Instant::now();
        println!("Wi-Fi connecté : {:?} en {:?}", read().map(|w| w.is_some()), start.elapsed());
    }
}
