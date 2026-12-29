//! Cartes graphiques : liste DXGI, charge et mémoire des compteurs Windows, sondes du pilote NVIDIA (NVML) ou AMD (ADL).
use super::counters::Values;
use super::*;
use crate::logic::percent;
use crate::model::{GpuInfo, GpuSample, Metric};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, s, w};

/// Les cartes physiques ; le pilote est ajouté par l'inventaire.
pub fn adapters() -> Read<Vec<GpuInfo>> {
    let mut found = Vec::new();
    // SAFETY : chaque objet COM est libéré par son `Drop`.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(state)?;
        for i in 0..32 {
            let adapter = match factory.EnumAdapters1(i) {
                Ok(adapter) => adapter,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(state(e)),
            };
            let desc = adapter.GetDesc1().map_err(state)?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            found.push(GpuInfo {
                id: luid(desc.AdapterLuid),
                name: wide(&desc.Description),
                vendor: vendor(desc.VendorId),
                driver: String::new(),
                driver_date: String::new(),
                dedicated: Metric::new(Some(desc.DedicatedVideoMemory as f64), "DXGI AdapterDesc1").unit("octets"),
                hardware_id: String::new(),
            });
        }
    }
    Ok(found)
}

fn luid(l: LUID) -> String {
    format!("luid_0x{:08x}_0x{:08x}", l.HighPart as u32, l.LowPart)
}

fn vendor(id: u32) -> String {
    match id {
        0x10de => "NVIDIA".into(),
        0x1002 => "AMD".into(),
        0x8086 => "Intel".into(),
        _ => format!("PCI {id}"),
    }
}

/// Ce que le pilote dit d'une carte. Un champ non pris en charge reste `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardSensors {
    pub name: String,
    pub source: &'static str,
    pub load: Option<f64>,
    pub used: Option<f64>,
    pub total: Option<f64>,
    pub temperature: Option<f64>,
    pub hotspot: Option<f64>,
    pub memory_temperature: Option<f64>,
    pub clock: Option<f64>,
    pub memory_clock: Option<f64>,
    pub power: Option<f64>,
    pub fan: Option<f64>,
}

type Device = *mut c_void;

/// SAFETY : `F` doit être un pointeur de fonction, avec la vraie signature C de `name`.
unsafe fn function<F: Copy>(module: HMODULE, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY : garanti par l'appelant.
    unsafe { GetProcAddress(module, name).map(|f| std::mem::transmute_copy(&f)) }
}

/// `nvml.dll`, installé par le pilote NVIDIA. Lecture seule.
pub struct Nvml(HMODULE);

// SAFETY : NVML accepte les appels de n'importe quel fil, et la poignée n'est fermée que par `Drop`.
unsafe impl Send for Nvml {}

impl Nvml {
    /// Cherche dans System32 seulement : une DLL posée à côté de l'exe ne doit pas être chargée.
    pub fn load() -> Option<Self> {
        // SAFETY : signature C de `nvmlInit_v2` ; si elle échoue, la bibliothèque est libérée sans `nvmlShutdown`.
        unsafe {
            let module = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let init = function::<unsafe extern "C" fn() -> c_int>(module, s!("nvmlInit_v2"));
            if init.is_some_and(|init| init() == 0) {
                return Some(Self(module));
            }
            let _ = FreeLibrary(module);
            None
        }
    }

    pub fn read(&self) -> Vec<CardSensors> {
        type Count = unsafe extern "C" fn(*mut c_uint) -> c_int;
        type ByIndex = unsafe extern "C" fn(c_uint, *mut Device) -> c_int;
        // SAFETY : signatures de nvml.h ; les pointeurs visent des variables locales.
        unsafe {
            let count = function::<Count>(self.0, s!("nvmlDeviceGetCount_v2"));
            let by_index = function::<ByIndex>(self.0, s!("nvmlDeviceGetHandleByIndex_v2"));
            let (Some(count), Some(by_index)) = (count, by_index) else { return Vec::new() };
            let mut n = 0;
            if count(&mut n) != 0 {
                return Vec::new();
            }
            let device = |i| {
                let mut device = std::ptr::null_mut();
                (by_index(i, &mut device) == 0).then_some(device)
            };
            (0..n.min(64)).filter_map(device).map(|d| self.card(d)).collect()
        }
    }

    /// SAFETY : `device` vient de NVML.
    unsafe fn card(&self, device: Device) -> CardSensors {
        type Text = unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int;
        // SAFETY : signatures de nvml.h ; `nvmlUtilization_t` fait 2 × u32, `nvmlMemory_t` 3 × u64 (total, libre, utilisé).
        unsafe {
            let mut name = [0u8; 128];
            if let Some(get) = function::<Text>(self.0, s!("nvmlDeviceGetName")) {
                get(device, name.as_mut_ptr().cast(), name.len() as c_uint);
            }
            let memory = self.value::<[u64; 3]>(device, s!("nvmlDeviceGetMemoryInfo"));
            let memory = memory.filter(|[total, free, used]| *total > 0 && used <= total && free <= total);
            CardSensors {
                name: String::from_utf8_lossy(name.split(|b| *b == 0).next().unwrap_or_default()).trim().into(),
                source: "NVML",
                load: self.value::<[u32; 2]>(device, s!("nvmlDeviceGetUtilizationRates")).map(|u| u[0] as f64),
                used: memory.map(|m| m[2] as f64),
                total: memory.map(|m| m[0] as f64),
                temperature: self.kind(device, s!("nvmlDeviceGetTemperature"), 0),
                clock: self.kind(device, s!("nvmlDeviceGetClockInfo"), 0),
                memory_clock: self.kind(device, s!("nvmlDeviceGetClockInfo"), 2),
                power: self.value::<u32>(device, s!("nvmlDeviceGetPowerUsage")).and_then(known).map(|mw| mw / 1000.0),
                fan: self.value::<u32>(device, s!("nvmlDeviceGetFanSpeed")).and_then(known),
                ..Default::default()
            }
        }
    }

    /// SAFETY : `name` doit être une fonction `(nvmlDevice_t, T*)`.
    unsafe fn value<T: Default>(&self, device: Device, name: PCSTR) -> Option<T> {
        type Get<T> = unsafe extern "C" fn(Device, *mut T) -> c_int;
        let mut value = T::default();
        // SAFETY : garanti par l'appelant.
        let status = unsafe { function::<Get<T>>(self.0, name)?(device, &mut value) };
        (status == 0).then_some(value)
    }

    /// SAFETY : `name` doit être une fonction `(nvmlDevice_t, enum, unsigned int*)`.
    unsafe fn kind(&self, device: Device, name: PCSTR, kind: c_uint) -> Option<f64> {
        type Get = unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int;
        let mut value = 0;
        // SAFETY : garanti par l'appelant.
        let status = unsafe { function::<Get>(self.0, name)?(device, kind, &mut value) };
        (status == 0).then_some(value).and_then(known)
    }
}

/// NVML rend u32::MAX pour une valeur inconnue.
fn known(value: u32) -> Option<f64> {
    (value != u32::MAX).then_some(value as f64)
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY : signature C de `nvmlShutdown` ; plus aucun appel après.
        unsafe {
            if let Some(shutdown) = function::<unsafe extern "C" fn() -> c_int>(self.0, s!("nvmlShutdown")) {
                shutdown();
            }
            let _ = FreeLibrary(self.0);
        }
    }
}

/// Une entrée par sortie vidéo, donc plusieurs par carte. Structure `AdapterInfo` de adl_structures.h.
#[repr(C)]
#[derive(Clone, Copy)]
struct AdlAdapter {
    size: c_int,
    index: c_int,
    udid: [u8; 256],
    bus: c_int,
    device: c_int,
    function: c_int,
    vendor: c_int,
    name: [u8; 256],
    display: [u8; 256],
    present: c_int,
    exist: c_int,
    driver: [u8; 256],
    driver_ext: [u8; 256],
    pnp: [u8; 256],
    os_index: c_int,
}

/// `ADLPMLogDataOutput` : pour chaque capteur, « pris en charge » puis la valeur.
#[repr(C)]
struct AdlLog {
    size: c_int,
    sensors: [[c_int; 2]; 256],
}

/// `atiadlxx.dll`, installé par le pilote AMD. Lecture seule.
pub struct Adl {
    module: HMODULE,
    context: *mut c_void,
}

// SAFETY : le contexte ADL2 n'est pas lié à un fil, et un seul fil à la fois possède `Adl`.
unsafe impl Send for Adl {}

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

/// ADL alloue par cette fonction les listes qu'il rend ; Orbit n'en demande aucune.
unsafe extern "system" fn adl_memory(size: c_int) -> *mut c_void {
    // SAFETY : `malloc` accepte toute taille.
    unsafe { malloc(size.max(0) as usize) }
}

impl Adl {
    pub fn load() -> Option<Self> {
        type Memory = unsafe extern "system" fn(c_int) -> *mut c_void;
        type Create = unsafe extern "C" fn(Memory, c_int, *mut *mut c_void) -> c_int;
        // SAFETY : signature de `ADL2_Main_Control_Create` ; si elle échoue, la bibliothèque est libérée.
        unsafe {
            let module = LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let mut context = std::ptr::null_mut();
            let create = function::<Create>(module, s!("ADL2_Main_Control_Create"));
            // 1 : seulement les cartes présentes.
            if create.is_some_and(|create| create(adl_memory, 1, &mut context) == 0) {
                return Some(Self { module, context });
            }
            let _ = FreeLibrary(module);
            None
        }
    }

    pub fn read(&self) -> Vec<CardSensors> {
        type Count = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;
        type List = unsafe extern "C" fn(*mut c_void, *mut AdlAdapter, c_int) -> c_int;
        type Log = unsafe extern "C" fn(*mut c_void, c_int, *mut AdlLog) -> c_int;
        // SAFETY : signatures du SDK ADL ; tampons locaux dont la taille est transmise. Des zéros sont valides pour ces structures.
        unsafe {
            let count = function::<Count>(self.module, s!("ADL2_Adapter_NumberOfAdapters_Get"));
            let list = function::<List>(self.module, s!("ADL2_Adapter_AdapterInfo_Get"));
            let log = function::<Log>(self.module, s!("ADL2_New_QueryPMLogData_Get"));
            let (Some(count), Some(list), Some(log)) = (count, list, log) else { return Vec::new() };
            let mut n = 0;
            if count(self.context, &mut n) != 0 || !(1..=256).contains(&n) {
                return Vec::new();
            }
            let mut adapters = vec![std::mem::zeroed::<AdlAdapter>(); n as usize];
            if list(self.context, adapters.as_mut_ptr(), size_of_val(adapters.as_slice()) as c_int) != 0 {
                return Vec::new();
            }
            adapters.retain(|a| a.present != 0);
            adapters.sort_by_key(|a| (a.bus, a.device, a.index));
            adapters.dedup_by_key(|a| (a.bus, a.device));
            let card = |a: &AdlAdapter| {
                let mut out: AdlLog = std::mem::zeroed();
                (log(self.context, a.index, &mut out) == 0).then(|| {
                    let name = a.name.split(|b| *b == 0).next().unwrap_or_default();
                    amd_card(String::from_utf8_lossy(name).trim(), &out.sensors)
                })
            };
            adapters.iter().filter_map(card).collect()
        }
    }
}

/// Numéros de capteurs : `ADL_PMLOG_*` de adl_defines.h.
fn amd_card(name: &str, sensors: &[[c_int; 2]; 256]) -> CardSensors {
    let read = |i: usize| Some(sensors[i][1]).filter(|v| sensors[i][0] != 0 && *v >= 0).map(f64::from);
    // Zéro degré, mégahertz ou watt : capteur muet. Un ventilateur, lui, peut être à l'arrêt.
    let positive = |i| read(i).filter(|v| *v > 0.0);
    CardSensors {
        name: name.into(),
        source: "ADL",
        // Windows compterait aussi l'encodeur vidéo : le replay instantané d'AMD l'occupe à 70 % sans charger la puce.
        load: read(19).filter(|v| *v <= 100.0),
        temperature: positive(8),
        hotspot: positive(27),
        memory_temperature: positive(9),
        clock: positive(1),
        memory_clock: positive(2),
        // La carte entière, sinon la puce seule.
        power: positive(73).or(positive(23)),
        fan: read(15).filter(|v| *v <= 100.0),
        ..Default::default()
    }
}

impl Drop for Adl {
    fn drop(&mut self) {
        // SAFETY : signature de `ADL2_Main_Control_Destroy` ; plus aucun appel après.
        unsafe {
            if let Some(destroy) = function::<unsafe extern "C" fn(*mut c_void) -> c_int>(self.module, s!("ADL2_Main_Control_Destroy")) {
                destroy(self.context);
            }
            let _ = FreeLibrary(self.module);
        }
    }
}

/// Une mesure par carte connue. Les sondes du pilote ne servent que si le nom désigne une seule carte des deux côtés.
pub fn samples(cards: &[GpuInfo], sensors: &[CardSensors], counters: &Values) -> Vec<GpuSample> {
    cards.iter().map(|card| sample(card, cards, sensors, counters)).collect()
}

fn sample(card: &GpuInfo, cards: &[GpuInfo], sensors: &[CardSensors], counters: &Values) -> GpuSample {
    let mut named = sensors.iter().filter(|n| n.name == card.name);
    let nv = match (named.next(), named.next()) {
        (Some(one), None) if cards.iter().filter(|c| c.name == card.name).count() == 1 => one.clone(),
        _ => CardSensors::default(),
    };
    // Windows écrit le LUID en majuscules ou en minuscules selon la version.
    let id = card.id.to_lowercase();
    let memory = |rows: &[(String, f64)]| {
        let mut rows = rows.iter().filter(|(name, _)| name.to_lowercase().contains(&id));
        rows.next().map(|(_, v)| *v).filter(|_| rows.next().is_none())
    };
    // La charge d'un moteur est la somme de ses processus ; celle de la carte, son moteur le plus occupé.
    let mut engines: HashMap<String, f64> = HashMap::new();
    for (name, value) in &counters.gpu_engines {
        let name = name.to_lowercase();
        if let Some(at) = name.find(&id) {
            *engines.entry(name[at..].into()).or_default() += value;
        }
    }
    let busiest = engines.into_values().reduce(f64::max).map(|v| v.min(100.0));
    let used = memory(&counters.gpu_dedicated);
    let from_driver = |value: Option<f64>, unit| Metric::new(value, nv.source).unit(unit);
    GpuSample {
        id: card.id.clone(),
        name: card.name.clone(),
        load: percent(nv.load.or(busiest), if nv.load.is_some() { nv.source } else { "PDH · moteur le plus occupé" })
            .missing(MetricState::TemporarilyUnavailable),
        used: Metric::new(nv.used.or(used), if nv.used.is_some() { "NVML" } else { "PDH GPU Adapter Memory" }).unit("octets"),
        total: Metric::new(nv.total.or(card.dedicated.value), if nv.total.is_some() { "NVML" } else { "DXGI" }).unit("octets"),
        temperature: from_driver(nv.temperature, "°C"),
        hotspot: from_driver(nv.hotspot, "°C"),
        memory_temperature: from_driver(nv.memory_temperature, "°C"),
        clock: from_driver(nv.clock, "MHz"),
        memory_clock: from_driver(nv.memory_clock, "MHz"),
        power: from_driver(nv.power, "W"),
        fan: from_driver(nv.fan, "%"),
        shared: Metric::new(memory(&counters.gpu_shared), "PDH GPU Adapter Memory").unit("octets"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, name: &str, dedicated: f64) -> GpuInfo {
        GpuInfo {
            id: id.into(),
            name: name.into(),
            vendor: String::new(),
            driver: String::new(),
            driver_date: String::new(),
            dedicated: Metric::new(Some(dedicated), "DXGI AdapterDesc1"),
            hardware_id: String::new(),
        }
    }
    fn row(name: &str, value: f64) -> (String, f64) {
        (name.into(), value)
    }

    #[test]
    fn luid_au_format_des_compteurs() {
        assert_eq!(luid(LUID { LowPart: 0xc5c1, HighPart: 0 }), "luid_0x00000000_0x0000c5c1");
        assert_eq!((vendor(4318).as_str(), vendor(4098).as_str(), vendor(1).as_str()), ("NVIDIA", "AMD", "PCI 1"));
    }

    #[test]
    fn plusieurs_gpu_moteur_occupe_et_memoire_partagee_distincte() {
        let (a, b) = (luid(LUID { LowPart: 0xabc, HighPart: 0 }), luid(LUID { LowPart: 0xdef, HighPart: 0 }));
        let cards = [card(&a, "AMD GPU", 8.0 * 1024f64.powi(3)), card(&b, "Intel GPU", 0.0)];
        let up = a.replace("abc", "ABC");
        let counters = Values {
            gpu_engines: vec![
                row(&format!("pid_1_{up}_phys_0_eng_0_engtype_3D"), 30.0),
                row(&format!("pid_2_{up}_phys_0_eng_0_engtype_3D"), 20.0),
                row(&format!("pid_3_{up}_phys_0_eng_1_engtype_Copy"), 10.0),
                row(&format!("pid_1_{b}_phys_0_eng_0_engtype_3D"), 7.0),
            ],
            gpu_dedicated: vec![row(&format!("{up}_phys_0"), 1024.0)],
            gpu_shared: vec![row(&format!("{up}_phys_0"), 2048.0)],
            ..Default::default()
        };
        let s = samples(&cards, &[], &counters);
        assert_eq!((s[0].load.value, s[1].load.value), (Some(50.0), Some(7.0)));
        assert_eq!((s[0].used.value, s[0].shared.value, s[1].used.value), (Some(1024.0), Some(2048.0), None));
        assert_eq!((s[0].temperature.value, s[0].temperature.state), (None, MetricState::Unsupported));
        let first = samples(&cards, &[], &Values::default());
        assert_eq!((first[0].load.value, first[0].load.state), (None, MetricState::TemporarilyUnavailable));
    }

    #[test]
    fn deux_nvidia_de_meme_nom_sans_correspondance_ambigue() {
        let nv = |load, temperature| CardSensors { name: "GPU".into(), source: "NVML", load: Some(load), temperature: Some(temperature), ..Default::default() };
        let twins = [card("A", "GPU", 123.0), card("B", "GPU", 123.0)];
        let s = samples(&twins, &[nv(50.0, 70.0), nv(20.0, 45.0)], &Values::default());
        assert_eq!((s[0].temperature.value, s[1].load.value), (None, None));
        let one = samples(&twins[..1], &[nv(50.0, 70.0)], &Values::default());
        assert_eq!((one[0].temperature.value, one[0].load.value, one[0].load.source.as_ref()), (Some(70.0), Some(50.0), "NVML"));
        assert_eq!(one[0].total.value, Some(123.0));
    }

    #[test]
    fn capteurs_amd() {
        let mut sensors = [[0; 2]; 256];
        for (i, value) in [(1, 2900), (8, 57), (9, 0), (15, 0), (19, 18), (27, 71), (73, 250), (23, 200)] {
            sensors[i] = [1, value];
        }
        sensors[2] = [0, 2500];
        let c = amd_card("GPU", &sensors);
        assert_eq!((c.temperature, c.hotspot, c.memory_temperature), (Some(57.0), Some(71.0), None));
        assert_eq!((c.clock, c.memory_clock), (Some(2900.0), None), "capteur non pris en charge");
        assert_eq!((c.power, c.fan), (Some(250.0), Some(0.0)), "ventilateur à l'arrêt : une vraie mesure");
        let s = samples(&[card("A", "GPU", 1.0)], &[c], &Values::default());
        assert_eq!((s[0].temperature.value, s[0].load.value, s[0].load.source.as_ref()), (Some(57.0), Some(18.0), "ADL"));
        assert_eq!((size_of::<AdlAdapter>(), size_of::<AdlLog>()), (1572, 2052), "tailles du SDK");
    }
}
