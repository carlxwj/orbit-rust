use super::storage::open;
use super::*;
use crate::model::RawDevice;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPROPTYPE};
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_INVALID_DATA, ERROR_NOT_FOUND, HANDLE};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{GUID, HSTRING, Owned, PCWSTR};

/// DEVPKEY_Bluetooth_Battery, absente des métadonnées de la crate `windows`.
const BLUETOOTH_BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
const CLASSES: [&str; 7] = ["Keyboard", "Mouse", "HIDClass", "Bluetooth", "MEDIA", "AudioEndpoint", "USB"];

pub fn read() -> Read<Vec<RawDevice>> {
    let set = Set::present()?;
    let mut rows = Vec::new();
    for info in set.devices() {
        let class_name = set.text(&info, SPDRP_CLASS);
        if !CLASSES.contains(&class_name.as_str()) {
            continue;
        }
        let Some(instance_id) = set.instance(&info) else { continue };
        let name = set.name(&info);
        if class_name == "USB" && is_plumbing(&name, &set.text(&info, SPDRP_SERVICE)) {
            continue;
        }
        let level = set.property(&info, &BLUETOOTH_BATTERY);
        let battery = level.as_deref().ok().and_then(battery_level);
        rows.push(RawDevice {
            container: set.property(&info, &DEVPKEY_Device_ContainerId).ok().and_then(|b| container(&b)).unwrap_or_default(),
            parent: audio_adapter(&instance_id).unwrap_or_else(|| parent(info.DevInst)),
            instance_id,
            name,
            manufacturer: set.text(&info, SPDRP_MFG),
            class_name,
            battery,
            battery_source: Some("Windows DeviceProperty"),
            battery_state: Some(if battery.is_some() {
                MetricState::Available
            } else {
                level.err().map_or(MetricState::TemporarilyUnavailable, missing)
            }),
            hardware_ids: set.text(&info, SPDRP_HARDWAREID),
            status: "present".into(),
        });
    }
    // Les noms et batteries HID sont un complément : sans eux, la liste reste valable.
    if let Ok(set) = Set::hid() {
        for (info, path) in set.hid_paths() {
            let Some(instance) = set.instance(&info) else { continue };
            let Some(row) = rows.iter_mut().find(|r| r.instance_id.eq_ignore_ascii_case(&instance)) else { continue };
            // Accès 0 : aucune frappe ni aucun mouvement ne peut être lu par cette poignée.
            if let Some(device) = open(&path) {
                complete(row, &device);
            }
        }
    }
    Ok(rows)
}

/// Pilote d'affichage lu sans WMI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayDriver {
    pub name: String,
    pub hardware_id: String,
    pub version: String,
    /// AAAA-MM-JJ, comme l'original quand il passait par WMI.
    pub date: String,
    pub vendor: String,
}

pub fn display_drivers() -> Read<Vec<DisplayDriver>> {
    let set = Set::present()?;
    let mut drivers = Vec::new();
    for info in set.devices() {
        if set.text(&info, SPDRP_CLASS) != "Display" {
            continue;
        }
        let key = format!(r"SYSTEM\CurrentControlSet\Control\Class\{}", set.text(&info, SPDRP_DRIVER));
        let value = |name| registry(&key, name).map(|b| utf16(&b)).unwrap_or_default();
        drivers.push(DisplayDriver {
            name: set.name(&info),
            hardware_id: set.instance(&info).unwrap_or_default(),
            version: value("DriverVersion"),
            date: iso_date(&value("DriverDate")),
            vendor: value("ProviderName"),
        });
    }
    Ok(drivers)
}

/// Concentrateurs et contrôleurs USB : de la tuyauterie, pas des périphériques.
/// Le nom dépend de la langue de Windows (« Concentrateur », « Contrôleur hôte »), le service non.
fn is_plumbing(name: &str, service: &str) -> bool {
    let (name, service) = (name.to_lowercase(), service.to_lowercase());
    name.contains("hub")
        || name.contains("host controller")
        || (service.starts_with("usb") && (service.contains("hub") || service.ends_with("hci")))
}

fn battery_level(bytes: &[u8]) -> Option<f64> {
    let level = match bytes {
        [a, b, c, d, ..] => i32::from_le_bytes([*a, *b, *c, *d]),
        [level, ..] => *level as i32,
        [] => return None,
    };
    (0..=100).contains(&level).then_some(level as f64)
}

fn missing(error: windows::core::Error) -> MetricState {
    if [ERROR_NOT_FOUND, ERROR_INVALID_DATA].iter().any(|e| e.to_hresult() == error.code()) {
        MetricState::Unsupported
    } else {
        state(error)
    }
}

/// Identifiant de conteneur, écrit comme .NET : minuscules, tirets, sans accolades.
fn container(bytes: &[u8]) -> Option<String> {
    let b: &[u8; 16] = bytes.try_into().ok()?;
    let [a0, a1, a2, a3, b0, b1, c0, c1, rest @ ..] = *b;
    let guid = GUID {
        data1: u32::from_le_bytes([a0, a1, a2, a3]),
        data2: u16::from_le_bytes([b0, b1]),
        data3: u16::from_le_bytes([c0, c1]),
        data4: rest,
    };
    Some(format!("{guid:?}").to_lowercase())
}

/// Le registre donne M-J-AAAA.
fn iso_date(date: &str) -> String {
    let parts: Option<Vec<u32>> = date.split('-').map(|p| p.parse().ok()).collect();
    match parts.as_deref() {
        Some([month @ 1..=12, day @ 1..=31, year @ 1000..=9999]) => format!("{year}-{month:02}-{day:02}"),
        _ => date.to_string(),
    }
}

/// Texte Windows dans un tampon d'octets ; les listes (REG_MULTI_SZ) sont séparées par des espaces.
fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').replace('\0', " ").trim().to_string()
}

/// Valeur texte ou binaire de HKEY_LOCAL_MACHINE.
pub(super) fn registry(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = vec![0u8; 4096];
    let mut size = bytes.len() as u32;
    // SAFETY : chaînes terminées par zéro, tampon vivant de `size` octets.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &name,
            RRF_RT_REG_SZ | RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    bytes.truncate(size as usize);
    code.is_ok().then_some(bytes)
}

/// La carte son derrière une sortie ou un micro : pour Windows, leur parent n'est qu'un bus logiciel.
fn audio_adapter(instance: &str) -> Option<String> {
    let (flow, guid) = instance.strip_prefix(r"SWD\MMDEVAPI\{0.0.")?.split_once(".00000000}.")?;
    let kind = if flow == "0" { "Render" } else { "Capture" };
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{kind}\{guid}\Properties");
    // PKEY du chemin de la carte, écrit « {1}.HDAUDIO\… ».
    let path = utf16(&registry(&key, "{b3f8fa53-0004-438e-9003-51a46e139bfc},2")?);
    path.split_once('.').map(|(_, id)| id.to_string())
}

fn parent(device: u32) -> String {
    let (mut parent, mut id) = (0, [0u16; 1024]);
    // SAFETY : sorties vivantes, taille transmise.
    let found = unsafe { CM_Get_Parent(&mut parent, device, 0) == CR_SUCCESS && CM_Get_Device_IDW(parent, &mut id, 0) == CR_SUCCESS };
    if found { wide(&id) } else { String::new() }
}

/// Liste SetupAPI, libérée toute seule.
struct Set(Owned<HDEVINFO>);

impl Set {
    fn present() -> Read<Self> {
        // SAFETY : aucun pointeur ; la liste est libérée par Owned.
        unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES).map(|s| Self(Owned::new(s))) }
            .map_err(state)
    }

    fn hid() -> Read<Self> {
        // SAFETY : le GUID vit pendant l'appel ; la liste est libérée par Owned.
        unsafe {
            let guid = HidD_GetHidGuid();
            SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).map(|s| Self(Owned::new(s)))
        }
        .map_err(state)
    }

    fn devices(&self) -> impl Iterator<Item = SP_DEVINFO_DATA> {
        (0..2048).map_while(|i| {
            let mut info = blank();
            // SAFETY : structure vivante dont la taille est remplie.
            unsafe { SetupDiEnumDeviceInfo(*self.0, i, &mut info) }.ok().map(|_| info)
        })
    }

    fn instance(&self, info: &SP_DEVINFO_DATA) -> Option<String> {
        let mut id = [0u16; 1024];
        // SAFETY : tampon vivant, sa taille est transmise.
        unsafe { SetupDiGetDeviceInstanceIdW(*self.0, info, Some(&mut id), None) }.ok().map(|_| wide(&id))
    }

    fn text(&self, info: &SP_DEVINFO_DATA, property: SETUP_DI_REGISTRY_PROPERTY) -> String {
        let (mut bytes, mut size) = ([0u8; 8192], 0);
        // SAFETY : tampon vivant, sa taille est transmise.
        let found = unsafe { SetupDiGetDeviceRegistryPropertyW(*self.0, info, property, None, Some(&mut bytes), Some(&mut size)) };
        found.ok().and_then(|_| bytes.get(..size as usize)).map(utf16).unwrap_or_default()
    }

    fn name(&self, info: &SP_DEVINFO_DATA) -> String {
        let name = self.text(info, SPDRP_FRIENDLYNAME);
        if name.is_empty() { self.text(info, SPDRP_DEVICEDESC) } else { name }
    }

    fn property(&self, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> windows::core::Result<Vec<u8>> {
        let (mut bytes, mut size, mut kind) = (vec![0u8; 256], 0, DEVPROPTYPE::default());
        // SAFETY : tampon vivant, sa taille est transmise.
        unsafe { SetupDiGetDevicePropertyW(*self.0, info, key, &mut kind, Some(&mut bytes), Some(&mut size), 0) }?;
        bytes.truncate(size as usize);
        Ok(bytes)
    }

    /// Chaque interface HID et le chemin qui permet de l'ouvrir.
    fn hid_paths(&self) -> Vec<(SP_DEVINFO_DATA, String)> {
        let mut found = Vec::new();
        // SAFETY : chaque structure porte sa taille. Le premier appel donne la taille du détail, le second le remplit dans un
        // tampon d'u32 (alignement 4) d'au moins `size` octets ; le chemin commence à l'octet 4.
        unsafe {
            let guid = HidD_GetHidGuid();
            for i in 0..256 {
                let mut data = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInterfaces(*self.0, None, &guid, i, &mut data).is_err() {
                    break;
                }
                let (mut size, mut info) = (0, blank());
                let _ = SetupDiGetDeviceInterfaceDetailW(*self.0, &data, None, 0, Some(&mut size), None);
                if !(8..=8192).contains(&size) {
                    continue;
                }
                let mut detail = vec![0u32; (size as usize).div_ceil(4)];
                detail[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                let target = detail.as_mut_ptr().cast();
                if SetupDiGetDeviceInterfaceDetailW(*self.0, &data, Some(target), size, None, Some(&mut info)).is_ok() {
                    let path: Vec<u16> = detail[1..].iter().flat_map(|c| [*c as u16, (*c >> 16) as u16]).collect();
                    found.push((info, wide(&path)));
                }
            }
        }
        found
    }
}

fn blank() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
}

/// Nom et fabricant déclarés par l'appareil, puis batterie HID standard si Windows n'en connaît pas.
fn complete(row: &mut RawDevice, device: &Owned<HANDLE>) {
    let text = |read: unsafe fn(HANDLE, *mut core::ffi::c_void, u32) -> bool| {
        let mut text = [0u16; 256];
        // SAFETY : tampon vivant de 512 octets, taille transmise.
        unsafe { read(**device, text.as_mut_ptr().cast(), 512) }.then(|| wide(&text)).filter(|t| !t.is_empty())
    };
    if let Some(name) = text(HidD_GetProductString) {
        row.name = name;
    }
    if let Some(maker) = text(HidD_GetManufacturerString) {
        row.manufacturer = maker;
    }
    if row.battery.is_none()
        && let Some(level) = hid_battery(device)
    {
        row.battery = Some(level);
        row.battery_source = Some("HID Battery Strength (0x06/0x20)");
        row.battery_state = Some(MetricState::Available);
    }
}

/// Seul le rapport documenté « Generic Device Controls / Battery Strength » est demandé : ni rapport propre à un fabricant,
/// ni rapport de sortie, ni commande au micrologiciel.
fn hid_battery(device: &Owned<HANDLE>) -> Option<f64> {
    let mut prepared = PHIDP_PREPARSED_DATA::default();
    // SAFETY : `prepared` n'est utilisé qu'après un succès, puis libéré une fois.
    unsafe {
        if !HidD_GetPreparsedData(**device, &mut prepared) {
            return None;
        }
        let level = battery_strength(**device, prepared);
        HidD_FreePreparsedData(prepared);
        level
    }
}

unsafe fn battery_strength(device: HANDLE, prepared: PHIDP_PREPARSED_DATA) -> Option<f64> {
    // SAFETY : `prepared` est valide (appelant) ; le tableau a `count` cases et le rapport la longueur annoncée par l'appareil.
    unsafe {
        let mut caps = HIDP_CAPS::default();
        let known = HidP_GetCaps(prepared, &mut caps) == HIDP_STATUS_SUCCESS;
        if !known || !(1..=256).contains(&caps.NumberFeatureValueCaps) || !(1..=4096).contains(&caps.FeatureReportByteLength) {
            return None;
        }
        let mut count = caps.NumberFeatureValueCaps;
        let mut values = vec![HIDP_VALUE_CAPS::default(); count as usize];
        if HidP_GetValueCaps(HidP_Feature, values.as_mut_ptr(), &mut count, prepared) != HIDP_STATUS_SUCCESS {
            return None;
        }
        values.iter().take(count as usize).filter(|cap| is_battery(cap)).find_map(|cap| {
            let mut report = vec![0u8; caps.FeatureReportByteLength as usize];
            report[0] = cap.ReportID;
            let mut level = 0;
            let read = HidD_GetFeature(device, report.as_mut_ptr().cast(), report.len() as u32)
                && HidP_GetUsageValue(HidP_Feature, 6, Some(cap.LinkCollection), 0x20, &mut level, prepared, &report)
                    == HIDP_STATUS_SUCCESS;
            (read && level <= 100).then_some(level as f64)
        })
    }
}

fn is_battery(cap: &HIDP_VALUE_CAPS) -> bool {
    // SAFETY : `IsRange` faux veut dire que l'union contient NotRange.
    cap.UsagePage == 6 && !cap.IsRange && unsafe { cap.Anonymous.NotRange.Usage } == 0x20 && (cap.LogicalMin, cap.LogicalMax) == (0, 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WIN32_ERROR as WIN32;

    #[test]
    fn batterie_bornee() {
        assert_eq!(
            [&[][..], &[68], &[0], &[101], &[42, 0, 0, 0], &[255; 4], &[7, 9]].map(battery_level),
            [None, Some(68.0), Some(0.0), None, Some(42.0), None, Some(7.0)]
        );
        assert_eq!(missing(ERROR_NOT_FOUND.into()), MetricState::Unsupported);
        assert_eq!(missing(WIN32(5).into()), MetricState::PermissionRequired);
        assert_eq!(missing(WIN32(31).into()), MetricState::TemporarilyUnavailable);
    }

    #[test]
    fn batterie_hid_standard_seulement() {
        let mut cap = HIDP_VALUE_CAPS { UsagePage: 6, LogicalMax: 100, ..Default::default() };
        cap.Anonymous.NotRange.Usage = 0x20;
        assert!(is_battery(&cap));
        assert!(!is_battery(&HIDP_VALUE_CAPS { LogicalMax: 255, ..cap }));
        assert!(!is_battery(&HIDP_VALUE_CAPS { UsagePage: 0xFF00, ..cap }));
        assert!(!is_battery(&HIDP_VALUE_CAPS { IsRange: true, ..cap }));
    }

    #[test]
    fn tuyauterie_usb_en_francais_et_en_anglais() {
        for (name, service) in [
            ("Concentrateur USB générique", "USBHUB3"),
            ("Contrôleur hôte compatible xHCI USB", "USBXHCI"),
            ("Contrôleur hôte étendu", "usbehci"),
            ("Generic USB Hub", ""),
            ("USB Host Controller", ""),
        ] {
            assert!(is_plumbing(name, service), "{name}");
        }
        for (name, service) in [("Périphérique USB composite", "usbccgp"), ("Dispositif de stockage de masse USB", "USBSTOR"), ("", "")] {
            assert!(!is_plumbing(name, service), "{name}");
        }
    }

    #[test]
    fn conteneur_date_et_texte() {
        let bytes: Vec<u8> = (0..16).collect();
        assert_eq!(container(&bytes).as_deref(), Some("03020100-0504-0706-0809-0a0b0c0d0e0f"));
        assert_eq!(container(&bytes[..15]), None);
        assert_eq!(["12-1-2026", "", "1.2.2026", "13-1-2026", "12-1"].map(iso_date), ["2026-12-01", "", "1.2.2026", "13-1-2026", "12-1"]);
        let raw: Vec<u8> = "A\0B é\0\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(utf16(&raw), "A B é");
        assert_eq!((utf16(&raw[..1]), utf16(&raw[..3])), (String::new(), "A".into()));
    }

    #[test]
    #[ignore = "matériel réel"]
    fn peripheriques_reels() {
        let start = std::time::Instant::now();
        let rows = read().unwrap();
        println!("{} lignes en {:?}", rows.len(), start.elapsed());
        for class in CLASSES {
            let of: Vec<_> = rows.iter().filter(|r| r.class_name == class).collect();
            let named = of.iter().filter(|r| !r.name.is_empty()).count();
            println!(
                "{class} {} dont nommés {named}, conteneur {}, batterie {}",
                of.len(),
                of.iter().filter(|r| !r.container.is_empty()).count(),
                of.iter().filter(|r| r.battery.is_some()).count()
            );
        }
        let count = |s| rows.iter().filter(|r| r.battery_state == Some(s)).count();
        println!(
            "batterie : non prise en charge {}, refusée {}, indisponible {}",
            count(MetricState::Unsupported),
            count(MetricState::PermissionRequired),
            count(MetricState::TemporarilyUnavailable)
        );
        for d in display_drivers().unwrap() {
            println!("pilote d'affichage {} du {} ({})", d.version, d.date, d.vendor);
        }
    }

    /// Ici et pas dans `mod.rs`, partagé avec d'autres.
    #[test]
    #[ignore = "matériel réel"]
    fn aucune_fuite_de_poignee() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let handles = || {
            let mut count = 0;
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
            count
        };
        let time = |name: &str, times: u32, call: &dyn Fn()| {
            (0..5).for_each(|_| call());
            let (before, start) = (handles(), std::time::Instant::now());
            (0..times).for_each(|_| call());
            let after = handles();
            println!("{name} : {before} -> {after} poignées, {:?} par appel", start.elapsed() / times);
            assert!(after <= before + 5, "{name}");
        };
        time("audio", 200, &|| drop(audio::read(None, None, true)));
        time("réseau", 200, &|| drop(network::read()));
        time("wifi", 200, &|| drop(wifi::read()));
        time("écrans", 200, &|| drop(displays::read()));
        time("vpn", 50, &|| drop(vpn::read()));
        time("volumes et disques", 20, &|| drop(storage::disks()));
        time("périphériques", 20, &|| drop(read()));
    }
}
