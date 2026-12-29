//! L'inventaire complet du PC (quelques secondes, à lancer hors du fil de mesure).
use super::devices::DisplayDriver;
use super::storage::NativeDisk;
use super::system::{Declared, Profile};
use super::wmi::{Row, query};
use super::*;
use crate::format::UNAVAILABLE;
use crate::logic::group_devices;
use crate::model::*;

const CIM: &str = r"root\cimv2";
const STORAGE: &str = r"root\Microsoft\Windows\Storage";

/// Ne panique jamais : ce qui échoue devient une entrée de `issues`.
pub fn read() -> Inventory {
    assemble(gather())
}

/// Lance chaque lecture dans son fil. Le nom du champ, sans `_`, est celui du collecteur dans `issues`.
macro_rules! gather {
    ($($name:ident: $read:expr,)*) => {
        std::thread::scope(|scope| {
            $(let $name = std::thread::Builder::new().spawn_scoped(scope, || { com(); $read });)*
            let mut issues = Vec::new();
            Raw {
                $($name: take(stringify!($name), $name.ok().and_then(|t| t.join().ok()), &mut issues),)*
                issues,
            }
        })
    };
}

fn take<T: Default>(name: &str, result: Option<Read<T>>, issues: &mut Vec<Issue>) -> T {
    result.unwrap_or(Err(MetricState::Error)).unwrap_or_else(|state| {
        issues.push(Issue { collector: name.replace('_', ""), state });
        T::default()
    })
}

fn gather() -> Raw {
    gather! {
        profile: system::profile(),
        firmware: system::firmware(),
        volumes: storage::volumes(),
        declared: system::declared(),
        smbios: smbios::read(),
        facts: smbios::facts(),
        native_storage: storage::disks(),
        cpu: query(CIM, "Win32_Processor", &["Name", "Manufacturer", "NumberOfCores", "MaxClockSpeed", "L2CacheSize", "L3CacheSize"]),
        memory: query(
            CIM,
            "Win32_PhysicalMemory",
            &["DeviceLocator", "Capacity", "Manufacturer", "PartNumber", "SMBIOSMemoryType", "Speed", "ConfiguredClockSpeed"],
        ),
        board: query(CIM, "Win32_BaseBoard", &["Manufacturer", "Product", "Version"]),
        bios: query(CIM, "Win32_BIOS", &["SMBIOSBIOSVersion", "ReleaseDate"]),
        os: query(CIM, "Win32_OperatingSystem", &["Caption", "BuildNumber", "OSArchitecture"]),
        computer: query(CIM, "Win32_ComputerSystem", &["Manufacturer", "Model"]),
        video: query(CIM, "Win32_VideoController", &["Name", "PNPDeviceID", "DriverVersion", "DriverDate", "AdapterCompatibility"]),
        video_fallback: devices::display_drivers(),
        gpu: gpu::adapters(),
        physical_disks: query(
            STORAGE,
            "MSFT_PhysicalDisk",
            &["DeviceId", "FriendlyName", "Manufacturer", "Size", "MediaType", "BusType", "HealthStatus"],
        ),
        partitions: query(STORAGE, "MSFT_Partition", &["DiskNumber", "DriveLetter"]),
        disk_map: query(STORAGE, "MSFT_Disk", &["Number", "FriendlyName", "Size"]),
        devices: devices::read().map(|rows| {
            let bluetooth = rows.iter().any(|r| r.class_name == "Bluetooth");
            (group_devices(rows), bluetooth)
        }),
        displays: displays::read(),
        network: network::read(),
        wifi: wifi::read(),
        vpn: vpn::read().or_else(|state| vpn_wmi().map_err(|_| state)).map(Some),
        sensors: sensors::read(),
        tpm: system::tpm().map(Some),
    }
}

fn vpn_wmi() -> Read<Vec<VpnProfile>> {
    let rows = query(r"root\Microsoft\Windows\RemoteAccess\Client", "PS_VpnConnection", &["Name", "ConnectionStatus"])?;
    Ok(rows.iter().map(|r| VpnProfile { name: text(r, "Name"), connected: Some(text(r, "ConnectionStatus") == "Connected") }).collect())
}

/// Tout ce qui a été lu, encore séparé par source. Vide par défaut : c'est aussi l'état d'une lecture ratée.
#[derive(Default)]
struct Raw {
    issues: Vec<Issue>,
    profile: Profile,
    firmware: (Option<bool>, Option<bool>),
    volumes: Vec<Volume>,
    declared: Declared,
    smbios: Vec<MemoryModule>,
    facts: (Option<f64>, Option<&'static str>),
    native_storage: (Vec<NativeDisk>, Vec<(u32, char)>),
    cpu: Vec<Row>,
    memory: Vec<Row>,
    board: Vec<Row>,
    bios: Vec<Row>,
    os: Vec<Row>,
    computer: Vec<Row>,
    video: Vec<Row>,
    video_fallback: Vec<DisplayDriver>,
    gpu: Vec<GpuInfo>,
    physical_disks: Vec<Row>,
    partitions: Vec<Row>,
    disk_map: Vec<Row>,
    devices: (Vec<Peripheral>, bool),
    displays: Vec<Display>,
    network: Vec<Adapter>,
    wifi: Option<WifiInfo>,
    vpn: Option<Vec<VpnProfile>>,
    sensors: Vec<Sensor>,
    tpm: Option<String>,
}

fn text(row: &Row, key: &str) -> String {
    row.get(key).map(|v| smbios::real(v).to_string()).unwrap_or_default()
}
fn number<T: std::str::FromStr>(row: &Row, key: &str) -> Option<T> {
    row.get(key)?.parse().ok()
}
/// La valeur WMI, sinon celle du registre.
fn or(value: String, fallback: String) -> String {
    if value.is_empty() { smbios::real(&fallback).into() } else { value }
}
/// 0 veut dire « inconnu » pour une fréquence, un débit ou un cache.
fn positive(row: &Row, key: &str, source: &'static str, unit: &'static str) -> Metric<f64> {
    Metric::new(number(row, key).filter(|v: &f64| v.is_finite() && *v > 0.0), source).unit(unit)
}

/// Dates WMI (`AAAAMMJJ…`) et BIOS (`MM/JJ/AAAA`) en `AAAA-MM-JJ` ; le reste est gardé tel quel.
fn date(value: &str) -> String {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if let Some(day) = value.get(..14).filter(|s| digits(s)) {
        return format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..8]);
    }
    match value.split('/').collect::<Vec<_>>()[..] {
        [m, d, y] if (m.len(), d.len(), y.len()) == (2, 2, 4) && [m, d, y].into_iter().all(digits) => format!("{y}-{m}-{d}"),
        _ => value.into(),
    }
}

fn assemble(raw: Raw) -> Inventory {
    let first = |rows: &[Row]| rows.first().cloned().unwrap_or_default();
    let state = |name: &str| raw.issues.iter().find(|i| i.collector == name).map_or(MetricState::Unsupported, |i| i.state);
    let (cpu, board, bios, os, computer) = (first(&raw.cpu), first(&raw.board), first(&raw.bios), first(&raw.os), first(&raw.computer));
    let declared = raw.declared;
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let base = positive(&cpu, "MaxClockSpeed", "WMI", "MHz").missing(state("cpu"));
    let model = or(text(&board, "Product"), declared.board);
    let caption = or(text(&os, "Caption"), declared.os);
    let machine = [raw.facts.1.unwrap_or_default().into(), text(&computer, "Manufacturer"), text(&computer, "Model")];
    let mut volumes = raw.volumes;
    if volumes.is_empty() {
        volumes.extend(system_volume());
    }
    let disks = disks(&raw.physical_disks, &raw.disk_map, &raw.partitions, &raw.native_storage.0, &raw.native_storage.1);
    for volume in &mut volumes {
        let mut on = disks.iter().filter(|d| d.volumes.iter().any(|v| v.eq_ignore_ascii_case(&volume.id)));
        volume.physical_id = on.next().map(|d| d.id.clone()).filter(|_| on.next().is_none());
    }
    Inventory {
        timestamp: now(),
        cpu: CpuInfo {
            model: or(or(text(&cpu, "Name"), declared.cpu), UNAVAILABLE.into()),
            manufacturer: match or(text(&cpu, "Manufacturer"), declared.cpu_vendor).as_str() {
                "AuthenticAMD" => "AMD".into(),
                "GenuineIntel" => "Intel".into(),
                other => other.into(),
            },
            architecture: architecture.into(),
            logical: super::cpu::logical(),
            // Windows d'abord : WMI donne une ligne par processeur, donc un nombre trop petit sur une carte à deux processeurs.
            physical: match declared.cores {
                Some(cores) => Metric::new(Some(cores), "Topologie Windows").unit("cœurs"),
                None => positive(&cpu, "NumberOfCores", "WMI", "cœurs").missing(state("cpu")),
            },
            // Malgré son nom, MaxClockSpeed est la fréquence de base ; le maximum est dans la table du BIOS.
            max_mhz: Metric::new(raw.facts.0.filter(|max| *max >= base.value.unwrap_or(0.0)), "SMBIOS").unit("MHz"),
            nominal_mhz: base,
            l2_kib: positive(&cpu, "L2CacheSize", "WMI", "Kio").missing(state("cpu")),
            l3_kib: positive(&cpu, "L3CacheSize", "WMI", "Kio").missing(state("cpu")),
        },
        gpus: gpus(raw.gpu, &raw.video, raw.video_fallback),
        memory: if raw.memory.is_empty() { raw.smbios } else { raw.memory.iter().map(module).collect() },
        system: SystemInfo {
            hostname: raw.profile.hostname,
            username: raw.profile.username,
            display_name: raw.profile.display_name,
            os: or(caption.clone(), "Windows".into()),
            edition: caption,
            build: or(text(&os, "BuildNumber"), declared.build),
            architecture: or(text(&os, "OSArchitecture"), architecture.into()),
            machine_type: machine.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            boot_time: now() - (system::uptime() * 1000.0) as i64,
            account_type: raw.profile.account_type,
            photo: raw.profile.photo,
        },
        board: BoardInfo {
            manufacturer: or(text(&board, "Manufacturer"), declared.board_vendor),
            chipset: Metric::new(chipset(&model), "Nom de la carte mère"),
            model,
            revision: or(text(&board, "Version"), declared.board_version),
            bios: or(text(&bios, "SMBIOSBIOSVersion"), declared.bios),
            bios_date: date(&or(text(&bios, "ReleaseDate"), declared.bios_date)),
            uefi: Metric::new(raw.firmware.0, "GetFirmwareType"),
            tpm: Metric::new(raw.tpm, "TPM Base Services").missing(state("tpm")),
            secure_boot: Metric::new(raw.firmware.1, "SecureBoot/State"),
        },
        volumes,
        disks,
        devices: raw.devices.0,
        displays: raw.displays,
        adapters: raw.network,
        wifi: Metric::new(raw.wifi, "WLAN API").missing(state("wifi")),
        bluetooth_present: raw.devices.1,
        vpn: Metric::new(raw.vpn, "RAS / profils VPN Windows").missing(state("vpn")),
        sensors: raw.sensors,
        issues: raw.issues,
    }
}

/// Ajoute le pilote quand un seul porte le nom de la carte. Sans DXGI, garde les cartes déclarées, sans mémoire vidéo inventée.
fn gpus(cards: Vec<GpuInfo>, video: &[Row], fallback: Vec<DisplayDriver>) -> Vec<GpuInfo> {
    let drivers = if video.is_empty() {
        fallback
    } else {
        let driver = |r| DisplayDriver {
            name: text(r, "Name"),
            hardware_id: text(r, "PNPDeviceID"),
            version: text(r, "DriverVersion"),
            date: date(&text(r, "DriverDate")),
            vendor: text(r, "AdapterCompatibility"),
        };
        video.iter().map(driver).collect()
    };
    if cards.is_empty() {
        let card = |(i, d): (usize, DisplayDriver)| GpuInfo {
            id: or(d.hardware_id.clone(), i.to_string()),
            name: d.name,
            vendor: d.vendor,
            driver: d.version,
            driver_date: d.date,
            dedicated: Metric::new(None, "Mémoire vidéo non exposée par DXGI").unit("octets"),
            hardware_id: d.hardware_id,
        };
        return drivers.into_iter().enumerate().map(card).collect();
    }
    let with_driver = |card: GpuInfo| {
        let mut named = drivers.iter().filter(|d| d.name == card.name);
        match (named.next(), named.next()) {
            (Some(d), None) => {
                GpuInfo { driver: d.version.clone(), driver_date: d.date.clone(), hardware_id: d.hardware_id.clone(), ..card }
            }
            _ => card,
        }
    };
    cards.into_iter().map(with_driver).collect()
}

fn module(row: &Row) -> MemoryModule {
    MemoryModule {
        slot: text(row, "DeviceLocator"),
        capacity: number(row, "Capacity"),
        manufacturer: text(row, "Manufacturer"),
        part: text(row, "PartNumber"),
        kind: smbios::kind(number(row, "SMBIOSMemoryType")).into(),
        rated_mts: positive(row, "Speed", "SMBIOS via WMI", "MT/s"),
        configured_mts: positive(row, "ConfiguredClockSpeed", "SMBIOS via WMI", "MT/s"),
    }
}

/// Le chipset, que Windows ne donne pas : son nom est dans celui de la carte mère (« PRIME B550-PLUS »).
fn chipset(board: &str) -> Option<String> {
    const AMD: &str = "A320 B350 X370 X399 B450 X470 A520 B550 X570 A620 B650 X670 B840 B850 X870 TRX40 TRX50 WRX80 WRX90";
    const INTEL: &str = "H81 B85 Z87 H87 Z97 H97 X99 H110 B150 H170 Z170 B250 H270 Z270 X299 H310 B360 B365 H370 Z370 Z390 \
                         H410 B460 H470 Z490 H510 B560 H570 Z590 H610 B660 H670 Z690 B760 H770 Z790 H810 B860 Z890";
    board.to_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).find_map(|word| {
        let known = |list: &str, maker| {
            // Le reste (« M », « I »…) est le format de la carte ; seul « E » fait partie du nom, chez AMD.
            let name = list.split_whitespace().find(|n| word.strip_prefix(n).is_some_and(|r| r.len() < 3 && !r.contains(|c: char| c.is_ascii_digit())))?;
            let extreme = maker == "AMD" && word[name.len()..].starts_with('E');
            Some(format!("{maker} {name}{}", if extreme { "E" } else { "" }))
        };
        known(AMD, "AMD").or_else(|| known(INTEL, "Intel"))
    })
}

/// WMI d'abord, IOCTL sinon. Une lettre n'est attribuée que si un seul disque a ce modèle et cette taille.
fn disks(physical: &[Row], map: &[Row], partitions: &[Row], native: &[NativeDisk], native_letters: &[(u32, char)]) -> Vec<PhysicalDisk> {
    let numbered: Vec<(u32, String, Option<u64>)> = if map.is_empty() {
        native.iter().map(|d| (d.number, d.model.clone(), d.size)).collect()
    } else {
        map.iter().filter_map(|r| Some((number(r, "Number")?, text(r, "FriendlyName"), number(r, "Size")))).collect()
    };
    let letters: Vec<(u32, char)> = if partitions.is_empty() {
        native_letters.to_vec()
    } else {
        partitions.iter().filter_map(|r| Some((number(r, "DiskNumber")?, letter(r.get("DriveLetter")?)?))).collect()
    };
    let volumes = |disk: Option<u32>| {
        let on = letters.iter().filter(|(n, l)| Some(*n) == disk && l.is_ascii_alphabetic());
        on.map(|(_, l)| format!("{}:\\", l.to_ascii_uppercase())).collect()
    };
    if physical.is_empty() {
        let disk = |d: &NativeDisk| PhysicalDisk {
            id: d.number.to_string(),
            model: d.model.clone(),
            manufacturer: d.vendor.clone(),
            capacity: d.size,
            bus: bus(Some(d.bus)).into(),
            media: media(d.media, d.removable).into(),
            health: Metric::new(d.health.map(String::from), "IOCTL_STORAGE_PREDICT_FAILURE"),
            temperature: Metric::new(d.temperature, "IOCTL_STORAGE_QUERY_PROPERTY").unit("°C"),
            volumes: volumes(Some(d.number)),
        };
        return native.iter().map(disk).collect();
    }
    let disk = |r: &Row| {
        let (model, capacity) = (text(r, "FriendlyName"), number(r, "Size"));
        let mut same = numbered.iter().filter(|(_, name, size)| *name == model && *size == capacity);
        let number_ = same.next().map(|d| d.0).filter(|_| same.next().is_none());
        let health = match number(r, "HealthStatus") {
            Some(0) => Some("Sain"),
            Some(1) => Some("Avertissement"),
            Some(2) => Some("Défaillant"),
            _ => None,
        };
        let id = text(r, "DeviceId");
        // Même numéro et même taille : c'est bien le même disque.
        let read = native.iter().find(|d| d.number.to_string() == id && d.size.is_some() && d.size == capacity);
        PhysicalDisk {
            id,
            manufacturer: text(r, "Manufacturer"),
            capacity,
            bus: bus(number(r, "BusType")).into(),
            media: media(number(r, "MediaType"), read.is_some_and(|d| d.removable)).into(),
            health: Metric::new(health.map(String::from), "MSFT_PhysicalDisk"),
            temperature: Metric::new(read.and_then(|d| d.temperature), "IOCTL_STORAGE_QUERY_PROPERTY").unit("°C"),
            volumes: volumes(number_),
            model,
        }
    };
    physical.iter().map(disk).collect()
}

/// WMI rend la lettre comme un code (67) ou un texte (« C »).
fn letter(value: &str) -> Option<char> {
    match value.parse::<u32>() {
        Ok(code) => char::from_u32(code),
        Err(_) => value.chars().next(),
    }
}

fn bus(code: Option<u32>) -> &'static str {
    match code {
        Some(7) => "USB",
        Some(8) => "RAID",
        Some(10) => "SAS",
        Some(11) => "SATA",
        Some(17) => "NVMe",
        _ => UNAVAILABLE,
    }
}

fn media(code: Option<u32>, removable: bool) -> &'static str {
    match code {
        Some(3) => "HDD",
        Some(4) => "SSD",
        _ if removable => "Support amovible",
        _ => UNAVAILABLE,
    }
}

/// Au moins le disque de Windows quand la liste des volumes échoue.
fn system_volume() -> Option<Volume> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = std::env::var("SystemRoot").ok()?.get(..3)?.to_string();
    let (mut free, mut total) = (0, 0);
    // SAFETY : sorties dans des variables locales.
    unsafe { GetDiskFreeSpaceExW(&windows::core::HSTRING::from(&root), Some(&mut free), Some(&mut total), None) }.ok()?;
    Some(Volume { id: root, label: "Disque système".into(), total, free, filesystem: String::new(), physical_id: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(values: &[(&'static str, &str)]) -> Row {
        values.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn inventaire_vide_rien_d_invente() {
        let i = assemble(Raw { video: vec![row(&[("Name", "GPU déclaré"), ("AdapterRAM", "4294967295")])], ..Default::default() });
        assert_eq!((i.gpus.len(), i.gpus[0].dedicated.value), (1, None));
        assert_eq!((i.cpu.nominal_mhz.value, i.cpu.physical.value, i.cpu.physical.state), (None, None, MetricState::Unsupported));
        assert!(i.memory.is_empty() && i.disks.is_empty() && i.issues.is_empty());
        assert_eq!((i.board.chipset.value, i.board.tpm.value, i.vpn.value, i.wifi.value), (None, None, None, None));
        assert_eq!(i.cpu.model, UNAVAILABLE);
    }

    #[test]
    fn ram_capacite_et_debits_preserves() {
        let m = |slot| {
            let speeds = [("Speed", "3200"), ("ConfiguredClockSpeed", "3200")];
            row(&[&[("DeviceLocator", slot), ("Capacity", "17179869184"), ("SMBIOSMemoryType", "26")][..], &speeds].concat())
        };
        let i = assemble(Raw { memory: vec![m("A2"), m("B2")], ..Default::default() });
        assert_eq!(i.memory.iter().filter_map(|m| m.capacity).sum::<u64>(), 32 << 30);
        assert_eq!((i.memory[0].configured_mts.value, i.memory[0].configured_mts.unit.as_deref()), (Some(3200.0), Some("MT/s")));
        assert_eq!(i.memory[0].kind, "DDR4");
    }

    #[test]
    fn repli_sur_le_micrologiciel_si_wmi_echoue() {
        let declared = Declared {
            cpu: "CPU firmware".into(),
            cores: Some(8.0),
            board: "Carte firmware".into(),
            os: "Windows 11".into(),
            build: "123.456".into(),
            bios_date: "10/15/2026".into(),
            ..Default::default()
        };
        let mut slot = module(&row(&[("DeviceLocator", "A"), ("SMBIOSMemoryType", "34"), ("ConfiguredClockSpeed", "5200")]));
        slot.capacity = Some(8 << 30);
        let issues = vec![Issue { collector: "tpm".into(), state: MetricState::PermissionRequired }];
        let i = assemble(Raw { declared, smbios: vec![slot], issues, ..Default::default() });
        assert_eq!((i.cpu.physical.value, i.memory[0].configured_mts.value), (Some(8.0), Some(5200.0)));
        assert_eq!((i.board.model.as_str(), i.system.os.as_str(), i.system.build.as_str()), ("Carte firmware", "Windows 11", "123.456"));
        assert_eq!((i.board.bios_date.as_str(), i.board.tpm.state), ("2026-10-15", MetricState::PermissionRequired));
    }

    #[test]
    fn chipset_dans_le_nom_de_la_carte() {
        let found = |name| chipset(name).unwrap_or_default();
        assert_eq!((found("PRIME B550-PLUS"), found("B450M DS3H")), ("AMD B550".into(), "AMD B450".into()));
        assert_eq!((found("ROG STRIX X670E-F GAMING"), found("MPG Z790I EDGE")), ("AMD X670E".into(), "Intel Z790".into()));
        assert_eq!((chipset("Aspire A315-21"), chipset("0B5501"), chipset("")), (None, None, None));
    }

    #[test]
    fn dates() {
        assert_eq!(date("20261015000000.000000+000"), "2026-10-15");
        assert_eq!(date("10/15/2026"), "2026-10-15");
        assert_eq!(date("6-5-2026"), "6-5-2026");
        assert_eq!(date("é"), "é");
        assert_eq!(date(""), "");
    }

    #[test]
    fn pilote_ambigu_non_attribue() {
        let card = |id: &str| GpuInfo { id: id.into(), ..gpus(Vec::new(), &[row(&[("Name", "GPU")])], Vec::new()).remove(0) };
        let video = row(&[("Name", "GPU"), ("DriverVersion", "1.2"), ("DriverDate", "20260102000000.000000-000")]);
        let one = gpus(vec![card("A")], std::slice::from_ref(&video), Vec::new());
        assert_eq!((one[0].driver.as_str(), one[0].driver_date.as_str()), ("1.2", "2026-01-02"));
        assert_eq!(gpus(vec![card("A")], &[video.clone(), video], Vec::new())[0].driver, "");
    }

    fn volume(id: &str) -> Volume {
        Volume { id: id.into(), label: String::new(), total: 1000, free: 500, filesystem: String::new(), physical_id: None }
    }

    #[test]
    fn disques_associes_seulement_si_c_est_certain() {
        let ssd = |id| {
            let codes = [("MediaType", "4"), ("BusType", "17"), ("HealthStatus", "0")];
            row(&[&[("DeviceId", id), ("FriendlyName", "SSD"), ("Size", "1000")][..], &codes].concat())
        };
        let i = assemble(Raw { volumes: vec![volume("C:\\")], physical_disks: vec![ssd("0")], ..Default::default() });
        assert_eq!(i.volumes[0].physical_id, None);
        assert_eq!((i.disks[0].media.as_str(), i.disks[0].bus.as_str(), i.disks[0].temperature.value), ("SSD", "NVMe", None));
        assert_eq!(i.disks[0].health.value.as_deref(), Some("Sain"));

        let map = |n| row(&[("Number", n), ("FriendlyName", "SSD"), ("Size", "1000")]);
        let partitions = vec![row(&[("DiskNumber", "0"), ("DriveLetter", "67")]), row(&[("DiskNumber", "0"), ("DriveLetter", "0")])];
        let raw = |n: usize| Raw {
            volumes: vec![volume("C:\\")],
            physical_disks: vec![ssd("0"), ssd("1")][..n].to_vec(),
            disk_map: vec![map("0"), map("1")][..n].to_vec(),
            partitions: partitions.clone(),
            ..Default::default()
        };
        let sure = assemble(raw(1));
        assert_eq!((sure.volumes[0].physical_id.as_deref(), sure.disks[0].volumes.as_slice()), (Some("0"), &["C:\\".to_string()][..]));
        assert_eq!(assemble(raw(2)).volumes[0].physical_id, None, "deux disques identiques");
    }

    #[test]
    fn disques_natifs_identiques_distingues_par_leur_numero() {
        let disk = |number| NativeDisk { number, model: "SSD".into(), size: Some(1000), media: Some(4), bus: 17, ..Default::default() };
        let native_storage = (vec![disk(0), disk(1)], vec![(0, 'C'), (1, 'd')]);
        let i = assemble(Raw { volumes: vec![volume("C:\\"), volume("D:\\")], native_storage, ..Default::default() });
        assert_eq!((i.volumes[0].physical_id.as_deref(), i.volumes[1].physical_id.as_deref()), (Some("0"), Some("1")));
        assert_eq!(i.disks[0].health.state, MetricState::Unsupported);
    }

    #[test]
    fn echec_ou_panique_devient_un_probleme_signale() {
        let mut issues = Vec::new();
        assert!(take::<Vec<u8>>("wifi", Some(Err(MetricState::PermissionRequired)), &mut issues).is_empty());
        assert_eq!(take::<u8>("disk_map", None, &mut issues), 0);
        assert_eq!(take("os", Some(Ok(3)), &mut issues), 3);
        assert_eq!(issues[1].collector, "diskmap");
        assert_eq!(issues.iter().map(|i| i.state).collect::<Vec<_>>(), [MetricState::PermissionRequired, MetricState::Error]);
    }

    #[test]
    #[ignore = "lit la vraie machine"]
    fn inventaire_reel() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        for _ in 0..4 {
            let start = std::time::Instant::now();
            let i = read();
            let mut handles = 0;
            // SAFETY : pseudo-poignée du processus, sortie locale.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) }.unwrap();
            println!("--- {:?} ; poignées {handles}", start.elapsed());
            let c = &i.cpu;
            println!("cœurs {:?} logiques {} max {:?}", c.physical.value, c.logical, c.max_mhz.value);
            println!("L2 {:?} L3 {:?}", c.l2_kib.value, c.l3_kib.value);
            for m in &i.memory {
                println!("barrette {:?} {} {:?} {:?}", m.capacity, m.kind, m.rated_mts.value, m.configured_mts.value);
            }
            let sticks = smbios::read().unwrap_or_default();
            println!("SMBIOS : {:?}", sticks.iter().map(|m| (m.capacity, m.configured_mts.value)).collect::<Vec<_>>());
            let g = i.gpus.iter().map(|g| (g.dedicated.value, !g.driver.is_empty(), g.driver_date.len()));
            println!("GPU {:?}", g.collect::<Vec<_>>());
            println!("système {} build {} {}", i.system.os, i.system.build, i.system.architecture);
            let b = &i.board;
            println!("carte {} BIOS {} date {}", !b.model.is_empty(), !b.bios.is_empty(), b.bios_date);
            println!("UEFI {:?} TPM {:?} démarrage sécurisé {:?}", b.uefi.value, b.tpm.state, b.secure_boot.value);
            println!("nom du compte {} ; photo {}", !i.system.username.is_empty(), i.system.photo.is_some());
            println!("disques {:?}", i.disks.iter().map(|d| (&d.bus, &d.media, d.health.value.is_some(), d.volumes.len())).collect::<Vec<_>>());
            println!("volumes liés à un disque {}/{}", i.volumes.iter().filter(|v| v.physical_id.is_some()).count(), i.volumes.len());
            println!("périphériques {} écrans {} cartes réseau {}", i.devices.len(), i.displays.len(), i.adapters.len());
            println!("Wi-Fi {:?} VPN {:?} Bluetooth {}", i.wifi.state, i.vpn.state, i.bluetooth_present);
            println!("problèmes {:?}", i.issues.iter().map(|i| (&i.collector, i.state)).collect::<Vec<_>>());
        }
    }

    /// Chaque champ vide ou indisponible, avec son chemin : ce que l'interface ne peut pas montrer.
    #[test]
    #[ignore = "lit la vraie machine"]
    fn champs_vides_reels() {
        let mut fast = crate::native::fast::Fast::new();
        let i = read();
        fast.sample(Some(&i), &[]);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let live = fast.sample(Some(&i), &[]);
        println!("CPU {:?} / {:?} MHz ; chipset {:?} ; {} ; {}", i.cpu.nominal_mhz.value, i.cpu.max_mhz.value, i.board.chipset.value, i.system.account_type, i.system.machine_type);
        i.disks.iter().for_each(|d| println!("disque {} {} {:?} °C", d.media, d.bus, d.temperature.value));
        i.devices.iter().for_each(|d| println!("{} : {:?} {:?}", d.name, d.category, d.connection));
        for text in [format!("{i:#?}"), format!("{live:#?}")] {
            let mut path: Vec<(usize, &str)> = Vec::new();
            for l in text.lines() {
                let (t, depth) = (l.trim(), l.len() - l.trim_start().len());
                path.retain(|(d, _)| *d < depth);
                let empty = [": None", ": \"\"", "Non disponible", ": []", "Unknown", ": 0,", "Unsupported", "TemporarilyUnavailable", "PermissionRequired"];
                if empty.iter().any(|e| t.contains(e)) {
                    println!("{} {t}", path.iter().map(|p| p.1).collect::<Vec<_>>().join("/"));
                }
                if t.ends_with(['{', '[', '(']) || t.starts_with("name:") || t.starts_with("source:") {
                    path.push((depth, t.trim_end_matches(['{', '[', '(', ' '])));
                }
            }
        }
    }
}
