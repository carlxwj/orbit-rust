//! Compteurs de performance Windows (PDH), par leurs noms anglais : Windows peut être dans n'importe quelle langue.
use windows::Win32::System::Performance::*;
use windows::core::{HSTRING, PCWSTR};

const FREQUENCY: usize = 0;
const PERFORMANCE: usize = 1;
const DISK_READ: usize = 2;
const DISK_WRITE: usize = 3;
const DISK_IDLE: usize = 4;
const GPU_ENGINES: usize = 5;
const GPU_DEDICATED: usize = 6;
const GPU_SHARED: usize = 7;
const PATHS: [&str; 8] = [
    r"\Processor Information(_Total)\Processor Frequency",
    r"\Processor Information(_Total)\% Processor Performance",
    r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
    r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
    r"\PhysicalDisk(_Total)\% Idle Time",
    r"\GPU Engine(*)\Utilization Percentage",
    r"\GPU Adapter Memory(*)\Dedicated Usage",
    r"\GPU Adapter Memory(*)\Shared Usage",
];
/// Sans `NOCAP100` (0x8000), un processeur au-dessus de sa fréquence de base serait plafonné à 100 %.
const FORMAT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
const MAX_BYTES: u32 = 4 << 20;

/// Un relevé. Une liste vide ou `None` : compteur absent, ou premier relevé d'un taux.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    /// Fréquence de base × performance : la vitesse effective moyenne, comme dans le Gestionnaire des tâches.
    pub cpu_mhz: Option<f64>,
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    pub disk_idle: Option<f64>,
    /// `(nom de l'instance, valeur)`
    pub gpu_engines: Vec<(String, f64)>,
    pub gpu_dedicated: Vec<(String, f64)>,
    pub gpu_shared: Vec<(String, f64)>,
}

pub struct Counters {
    query: PDH_HQUERY,
    handles: [Option<PDH_HCOUNTER>; PATHS.len()],
}

// SAFETY : PDH n'est lié à aucun fil, et `&mut self` interdit deux appels à la fois.
unsafe impl Send for Counters {}

impl Counters {
    /// Prend aussi un premier relevé : un taux demande deux points.
    pub fn open() -> Self {
        let mut query = PDH_HQUERY::default();
        // SAFETY : les pointeurs visent des variables locales ; une ouverture ratée laisse une poignée nulle, jamais utilisée.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return Self { query: PDH_HQUERY::default(), handles: [None; PATHS.len()] };
            }
            let handles = PATHS.map(|path| {
                let mut counter = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut counter) == 0).then_some(counter)
            });
            PdhCollectQueryData(query);
            Self { query, handles }
        }
    }

    pub fn read(&mut self) -> Values {
        // SAFETY : poignée ouverte dans `open`, vérifiée non nulle.
        if self.query.is_invalid() || unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Values::default();
        }
        Values {
            cpu_mhz: self.one(FREQUENCY).zip(self.one(PERFORMANCE)).map(|(base, percent)| base * percent / 100.0).filter(|v| *v > 0.0),
            disk_read: self.one(DISK_READ),
            disk_write: self.one(DISK_WRITE),
            disk_idle: self.one(DISK_IDLE),
            gpu_engines: self.many(GPU_ENGINES),
            gpu_dedicated: self.many(GPU_DEDICATED),
            gpu_shared: self.many(GPU_SHARED),
        }
    }

    fn one(&self, i: usize) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY : compteur ajouté à cette requête, encore ouverte.
        (unsafe { PdhGetFormattedCounterValue(self.handles[i]?, FORMAT, None, &mut value) } == 0).then_some(())?;
        number(&value)
    }

    fn many(&self, i: usize) -> Vec<(String, f64)> {
        let Some(counter) = self.handles[i] else { return Vec::new() };
        let (mut bytes, mut count) = (0, 0);
        // SAFETY : premier appel sans tampon, pour connaître la taille ; le second reçoit un tampon aligné d'au moins `bytes` octets.
        // Les noms pointent dans ce tampon, encore vivant pendant leur lecture.
        unsafe {
            PdhGetFormattedCounterArrayW(counter, FORMAT, &mut bytes, &mut count, None);
            if bytes == 0 || bytes > MAX_BYTES {
                return Vec::new();
            }
            let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
            if PdhGetFormattedCounterArrayW(counter, FORMAT, &mut bytes, &mut count, Some(items.as_mut_ptr())) != 0 {
                return Vec::new();
            }
            let named = items.iter().take(count as usize).filter(|item| !item.szName.is_null());
            named.filter_map(|item| Some((item.szName.to_string().ok()?, number(&item.FmtValue)?))).collect()
        }
    }
}

fn number(value: &PDH_FMT_COUNTERVALUE) -> Option<f64> {
    // SAFETY : le format demandé est toujours DOUBLE.
    let number = unsafe { value.Anonymous.doubleValue };
    ((value.CStatus == PDH_CSTATUS_VALID_DATA || value.CStatus == PDH_CSTATUS_NEW_DATA) && number.is_finite()).then_some(number)
}

impl Drop for Counters {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            // SAFETY : fermée une seule fois ; ferme aussi ses compteurs.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}
