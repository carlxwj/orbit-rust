use super::*;
use crate::model::Volume;
use std::collections::BTreeSet;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetThreadErrorMode, THREAD_ERROR_MODE};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY, StorageAdapterTemperatureProperty,
    StorageDeviceSeekPenaltyProperty, StorageDeviceTemperatureProperty,
};
use windows::Win32::System::WindowsProgramming::{DRIVE_NO_ROOT_DIR, DRIVE_REMOTE};
use windows::core::{HSTRING, Owned};

const NVME: u32 = 17;
/// Absent de la crate `windows`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

/// Un disque lu par IOCTL, sans WMI ni droits administrateur.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeDisk {
    pub number: u32,
    pub model: String,
    pub vendor: String,
    pub size: Option<u64>,
    /// Même code que MSFT_PhysicalDisk.MediaType : 3 = HDD, 4 = SSD.
    pub media: Option<u32>,
    /// Même code que MSFT_PhysicalDisk.BusType : 17 = NVMe, 11 = SATA, 7 = USB.
    pub bus: u32,
    pub health: Option<&'static str>,
    /// °C, si le disque la communique.
    pub temperature: Option<f64>,
    pub removable: bool,
}

/// Les disques, et les couples (numéro de disque, lettre de lecteur).
#[allow(clippy::type_complexity)]
pub fn disks() -> Read<(Vec<NativeDisk>, Vec<(u32, char)>)> {
    let _quiet = Quiet::new();
    let mut letters = Vec::new();
    for letter in volumes()?.iter().filter_map(|v| v.id.chars().next()) {
        let extents = open(&format!(r"\\.\{letter}:")).and_then(|v| ioctl(&v, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 8192));
        letters.extend(extents.iter().flat_map(|bytes| extents_disks(bytes)).map(|number| (number, letter)));
    }
    // Un disque sans lettre compte aussi : on essaie les 32 premiers numéros.
    let numbers: BTreeSet<u32> = letters.iter().map(|l| l.0).chain(0..32).collect();
    let disks = numbers.into_iter().filter_map(disk).filter(|d| d.size.is_some() || letters.iter().any(|l| l.0 == d.number)).collect();
    Ok((disks, letters))
}

/// Volumes prêts, hors réseau.
pub fn volumes() -> Read<Vec<Volume>> {
    let _quiet = Quiet::new();
    // SAFETY : sans argument.
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err(state(windows::core::Error::from_thread()));
    }
    Ok(('A'..='Z').enumerate().filter(|(i, _)| mask >> i & 1 == 1).filter_map(|(_, letter)| volume(letter)).collect())
}

fn volume(letter: char) -> Option<Volume> {
    let id = format!(r"{letter}:\");
    let root = HSTRING::from(&id);
    let (mut label, mut filesystem) = ([0u16; 261], [0u16; 261]);
    let (mut free, mut total) = (0, 0);
    // SAFETY : chaîne terminée par zéro, tampons vivants dont la taille est transmise.
    unsafe {
        // Le type est connu sans toucher au réseau.
        if matches!(GetDriveTypeW(&root), DRIVE_REMOTE | DRIVE_NO_ROOT_DIR) {
            return None;
        }
        GetVolumeInformationW(&root, Some(&mut label), None, None, None, Some(&mut filesystem)).ok()?;
        GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
    }
    (total > 0).then(|| Volume { id, label: wide(&label), total, free, filesystem: wide(&filesystem), physical_id: None })
}

fn disk(number: u32) -> Option<NativeDisk> {
    let device = open(&format!(r"\\.\PhysicalDrive{number}"))?;
    let query = |property: u32| {
        // STORAGE_PROPERTY_QUERY : propriété, puis requête standard (0).
        let mut input = [0; 12];
        input[..4].copy_from_slice(&property.to_le_bytes());
        ioctl(&device, IOCTL_STORAGE_QUERY_PROPERTY, &input, 8192)
    };
    let about = query(0)?;
    let (vendor, model, bus) = descriptor(&about)?;
    let seek = query(StorageDeviceSeekPenaltyProperty.0 as u32).and_then(|b| media(&b));
    Some(NativeDisk {
        number,
        model,
        vendor,
        size: ioctl(&device, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 512).and_then(|b| capacity(&b)),
        media: seek.or((bus == NVME).then_some(4)),
        bus,
        health: ioctl(&device, IOCTL_STORAGE_PREDICT_FAILURE, &[], 516).and_then(|b| health(&b)),
        temperature: [StorageDeviceTemperatureProperty, StorageAdapterTemperatureProperty]
            .iter()
            .find_map(|p| temperature(&query(p.0 as u32)?)),
        // STORAGE_DEVICE_DESCRIPTOR.RemovableMedia.
        removable: about.get(10).is_some_and(|r| *r != 0),
    })
}

// ---- Analyse des octets rendus par Windows ----

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// VOLUME_DISK_EXTENTS : le nombre, puis des blocs de 24 octets à partir du 8e.
fn extents_disks(bytes: &[u8]) -> Vec<u32> {
    let count = u32_at(bytes, 0).unwrap_or(0) as usize;
    let mut disks: Vec<u32> = bytes
        .get(8..)
        .unwrap_or_default()
        .as_chunks::<24>()
        .0
        .iter()
        .take(count)
        .filter_map(|e| u32_at(e, 0))
        .filter(|n| *n <= 1024)
        .collect();
    disks.sort();
    disks.dedup();
    disks
}

/// STORAGE_DEVICE_DESCRIPTOR : fabricant, modèle, bus. Le numéro de série n'est jamais lu.
fn descriptor(bytes: &[u8]) -> Option<(String, String, u32)> {
    let text = |at| {
        let start = u32_at(bytes, at).filter(|s| *s > 0).unwrap_or(u32::MAX) as usize;
        let text = bytes.get(start..).unwrap_or_default().split(|b| *b == 0).next().unwrap_or_default();
        String::from_utf8_lossy(text).trim().to_string()
    };
    let bus = u32_at(bytes, 28)?;
    Some((text(12), text(16), bus))
}

/// DISK_GEOMETRY_EX.DiskSize. Un lecteur de cartes vide annonce 0 : taille absente.
fn capacity(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(24..32)?.try_into().ok()?)).filter(|size| *size > 0)
}

/// DEVICE_SEEK_PENALTY_DESCRIPTOR.IncursSeekPenalty.
fn media(bytes: &[u8]) -> Option<u32> {
    bytes.get(8).map(|penalty| if *penalty != 0 { 3 } else { 4 })
}

/// STORAGE_TEMPERATURE_DATA_DESCRIPTOR : le nombre de sondes à l'octet 12, la température de la première à l'octet 26.
fn temperature(bytes: &[u8]) -> Option<f64> {
    let word = |at: usize| Some(i16::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
    // 0x8000 : sonde muette. Un zéro ou une valeur folle n'est pas une mesure.
    word(12).filter(|sensors| *sensors > 0).and_then(|_| word(26)).filter(|t| (1..150).contains(t)).map(f64::from)
}

fn health(bytes: &[u8]) -> Option<&'static str> {
    u32_at(bytes, 0).map(|failing| if failing == 0 { "Aucune panne prédite par le pilote" } else { "Panne prédite par le pilote" })
}

// ---- Accès Windows ----

/// Pas de « Insérez un disque » de Windows tant que cette valeur existe.
struct Quiet(THREAD_ERROR_MODE);

impl Quiet {
    fn new() -> Self {
        let mut old = THREAD_ERROR_MODE(0);
        // SAFETY : ne touche que ce fil ; l'ancien mode est remis par Drop.
        let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX, Some(&mut old)) };
        Self(old)
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY : remet le mode lu dans `new`, sur le même fil.
        let _ = unsafe { SetThreadErrorMode(self.0, None) };
    }
}

/// Accès 0 : seulement les questions permises sans droits administrateur.
pub(super) fn open(path: &str) -> Option<Owned<HANDLE>> {
    open_with(path, 0)
}

pub(super) fn open_with(path: &str, access: u32) -> Option<Owned<HANDLE>> {
    // SAFETY : chemin terminé par zéro ; la poignée est fermée par Owned.
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        CreateFileW(&HSTRING::from(path), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok().map(|h| Owned::new(h))
    }
}

/// Les octets réellement écrits par le pilote.
pub(super) fn ioctl(device: &Owned<HANDLE>, code: u32, input: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut output = vec![0u8; size];
    let mut returned = 0;
    // SAFETY : tampons vivants, tailles exactes, appel synchrone.
    unsafe {
        let source = (!input.is_empty()).then_some(input.as_ptr().cast());
        DeviceIoControl(
            **device,
            code,
            source,
            input.len() as u32,
            Some(output.as_mut_ptr().cast()),
            size as u32,
            Some(&mut returned),
            None,
        )
        .ok()?;
    }
    output.truncate(returned as usize);
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn etendues() {
        let mut b = vec![0; 8 + 3 * 24];
        put(&mut b, 0, 3);
        put(&mut b, 8, 2);
        put(&mut b, 32, 0);
        put(&mut b, 56, 2);
        assert_eq!(extents_disks(&b), [0, 2]);
        // Plus d'étendues annoncées que d'octets, puis un numéro absurde.
        put(&mut b, 0, u32::MAX);
        assert_eq!(extents_disks(&b[..40]), [2]);
        put(&mut b, 8, u32::MAX);
        assert_eq!(extents_disks(&b[..32]), [0u32; 0]);
        assert!(extents_disks(&[]).is_empty() && extents_disks(&[1, 0, 0, 0]).is_empty());
    }

    #[test]
    fn descripteur() {
        let mut b = vec![0; 64];
        put(&mut b, 12, 40);
        put(&mut b, 16, 48);
        put(&mut b, 28, 11);
        b[40..44].copy_from_slice(b"ABC ");
        b[48..56].copy_from_slice(b"Disque 1");
        assert_eq!(descriptor(&b), Some(("ABC".into(), "Disque 1".into(), 11)));
        // Sans zéro final, sans texte, hors du tampon, tronqué.
        assert_eq!(descriptor(&b[..52]), Some(("ABC".into(), "Disq".into(), 11)));
        put(&mut b, 12, 0);
        put(&mut b, 16, u32::MAX);
        assert_eq!(descriptor(&b), Some((String::new(), String::new(), 11)));
        assert_eq!(descriptor(&b[..31]), None);
    }

    #[test]
    fn taille_type_et_sante() {
        let mut b = vec![0; 32];
        assert_eq!(capacity(&b), None);
        b[24..].copy_from_slice(&5_000_000_000_000u64.to_le_bytes());
        assert_eq!((capacity(&b), capacity(&b[..31])), (Some(5_000_000_000_000), None));
        assert_eq!([&[0; 8][..], &[0; 12], &[1; 12]].map(media), [None, Some(4), Some(3)]);
        assert_eq!(health(&[0; 3]), None);
        assert!(health(&[1, 0, 0, 0]).is_some_and(|h| h.starts_with("Panne")));
    }

    #[test]
    #[ignore = "matériel réel"]
    fn stockage_reel() {
        let start = std::time::Instant::now();
        for v in volumes().unwrap() {
            println!("volume {} total {} libre {} {}", v.id, v.total, v.free, v.filesystem);
        }
        let (disks, letters) = disks().unwrap();
        for d in disks {
            println!(
                "disque {} bus {} type {:?} taille {:?} santé {:?} modèle {} fabricant {}",
                d.number,
                d.bus,
                d.media,
                d.size,
                d.health,
                d.model.len(),
                d.vendor.len()
            );
        }
        println!("{letters:?} en {:?}", start.elapsed());
    }

    #[test]
    fn temperature_du_disque() {
        let mut b = vec![0u8; 40];
        b[26] = 43;
        assert_eq!(temperature(&b), None, "aucune sonde");
        b[12] = 1;
        assert_eq!(temperature(&b), Some(43.0));
        b[26..28].copy_from_slice(&[0, 0x80]);
        assert_eq!((temperature(&b), temperature(&b[..20])), (None, None));
    }
}
