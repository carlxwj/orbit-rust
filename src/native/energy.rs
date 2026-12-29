//! Consommation du processeur, par les compteurs d'énergie de Windows (EMI) : ni pilote à installer, ni droits administrateur.
use super::storage::{ioctl, open_with};
use super::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
use windows::Win32::System::Power::{
    EMI_VERSION_V2, GUID_DEVICE_ENERGY_METER, IOCTL_EMI_GET_MEASUREMENT, IOCTL_EMI_GET_METADATA, IOCTL_EMI_GET_METADATA_SIZE,
    IOCTL_EMI_GET_VERSION,
};
use windows::core::{Owned, PCWSTR};

/// Une mesure : énergie en picowattheures, heure en unités de 100 ns.
const MEASURE: usize = 16;

struct Meter {
    device: Owned<HANDLE>,
    channels: usize,
    /// Rang du canal qui mesure le processeur entier.
    package: usize,
    last: Option<(u64, u64)>,
}

/// Un compteur par processeur. Vide si Windows n'en expose pas.
pub struct Energy(Vec<Meter>);

// SAFETY : les poignées ne sont pas liées au fil qui les a ouvertes, et un seul fil à la fois possède `Energy`.
unsafe impl Send for Energy {}

impl Energy {
    pub fn open() -> Self {
        Self(interfaces().iter().filter_map(|path| Meter::open(path)).collect())
    }
    pub fn present(&self) -> bool {
        !self.0.is_empty()
    }
    /// Watts moyens depuis l'appel précédent, tous processeurs compris ; `None` au premier.
    pub fn watts(&mut self) -> Option<f64> {
        // Chaque compteur est relu, même si l'un d'eux échoue : leurs intervalles restent les mêmes.
        let each: Vec<Option<f64>> = self.0.iter_mut().map(Meter::watts).collect();
        each.into_iter().sum::<Option<f64>>().filter(|_| self.present())
    }
    /// Après une veille : la moyenne engloberait tout le sommeil.
    pub fn forget(&mut self) {
        self.0.iter_mut().for_each(|m| m.last = None);
    }
}

impl Meter {
    fn open(path: &str) -> Option<Self> {
        let device = open_with(path, GENERIC_READ.0)?;
        let version = ioctl(&device, IOCTL_EMI_GET_VERSION, &[], 2)?;
        // La version 1 ne nomme pas ce qu'elle mesure : rien ne dit que c'est le processeur.
        if version != (EMI_VERSION_V2 as u16).to_le_bytes() {
            return None;
        }
        let size = u32::from_le_bytes(*ioctl(&device, IOCTL_EMI_GET_METADATA_SIZE, &[], 4)?.first_chunk()?) as usize;
        let names = channels(&ioctl(&device, IOCTL_EMI_GET_METADATA, &[], size.min(1 << 16))?);
        let package = names.iter().position(|n| n.ends_with("_PKG"))?;
        Some(Self { device, channels: names.len(), package, last: None })
    }
    fn watts(&mut self) -> Option<f64> {
        let bytes = ioctl(&self.device, IOCTL_EMI_GET_MEASUREMENT, &[], self.channels * MEASURE);
        let now = bytes.and_then(|b| {
            let (energy, time) = b.get(self.package * MEASURE..)?.first_chunk::<MEASURE>()?.split_at(8);
            Some((u64::from_le_bytes(energy.try_into().ok()?), u64::from_le_bytes(time.try_into().ok()?)))
        });
        watts(std::mem::replace(&mut self.last, now)?, now?)
    }
}

fn watts(before: (u64, u64), after: (u64, u64)) -> Option<f64> {
    let (energy, time) = (after.0.checked_sub(before.0)?, after.1.checked_sub(before.1).filter(|t| *t > 0)?);
    // 1 pWh = 3,6 nJ et une unité de temps = 100 ns.
    Some(energy as f64 * 0.036 / time as f64)
}

/// EMI_METADATA_V2 : le nombre de canaux à l'octet 66, puis, pour chacun, unité (4), taille du nom (2) et nom.
/// Une unité autre que le picowattheure (0) laisse un nom vide.
fn channels(bytes: &[u8]) -> Vec<String> {
    let word = |at: usize| Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?) as usize);
    let mut at = 68;
    let channel = |_| {
        let size = word(at + 4)?;
        let name: Vec<u16> = bytes.get(at + 6..at + 6 + size)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let unit = bytes.get(at..at + 4)?;
        at += 6 + size;
        Some(if unit == [0; 4] { wide(&name) } else { String::new() })
    };
    (0..word(66).unwrap_or(0)).map_while(channel).collect()
}

fn interfaces() -> Vec<String> {
    let mut size = 0;
    // SAFETY : sortie locale, GUID constant.
    let found = unsafe {
        CM_Get_Device_Interface_List_SizeW(&mut size, &GUID_DEVICE_ENERGY_METER, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
    };
    if found != CR_SUCCESS || size > 1 << 20 {
        return Vec::new();
    }
    let mut list = vec![0u16; size as usize];
    // SAFETY : la tranche porte sa propre taille.
    let read = unsafe {
        CM_Get_Device_Interface_ListW(&GUID_DEVICE_ENERGY_METER, PCWSTR::null(), &mut list, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
    };
    if read != CR_SUCCESS {
        return Vec::new();
    }
    list.split(|c| *c == 0).filter(|p| !p.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watts_entre_deux_releves() {
        // 1 s (10 millions d'unités) à 36 W = 10 milliards de pWh.
        assert_eq!(watts((5, 7), (10_000_000_005, 10_000_007)), Some(36.0));
        assert_eq!(watts((5, 7), (5, 7)), None, "même relevé");
        assert_eq!(watts((9, 7), (5, 8)), None, "compteur remis à zéro");
    }

    #[test]
    fn canaux_nommes_et_table_tronquee() {
        let mut table = vec![0u8; 66];
        table.extend(2u16.to_le_bytes());
        for (unit, name) in [(0i32, "RAPL_Package0_PKG\0"), (7, "Autre\0")] {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            table.extend(unit.to_le_bytes());
            table.extend((name.len() as u16).to_le_bytes());
            table.extend(name);
        }
        assert_eq!(channels(&table), ["RAPL_Package0_PKG", ""]);
        for n in 0..table.len() {
            assert!(channels(&table[..n]).len() < 2);
        }
    }
}
