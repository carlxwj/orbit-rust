//! Temps par cœur logique et nombre de cœurs physiques, tous groupes de processeurs compris.
use crate::logic::CpuTimes;
use std::ffi::c_void;
use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore};
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount};

const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;

/// Durées en unités de 100 ns ; `kernel` comprend `idle`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Performance {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupts: u32,
}

// Absente de la crate `windows` ; la version sans « Ex » ne voit que le groupe du fil courant (64 cœurs au plus).
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQuerySystemInformationEx(class: u32, input: *const c_void, input_size: u32, output: *mut c_void, size: u32, returned: *mut u32) -> i32;
}

/// Vide si Windows refuse : un groupe manquant décalerait les cœurs d'un relevé à l'autre.
pub fn times() -> Vec<CpuTimes> {
    let mut all = Vec::new();
    // SAFETY : simple lecture d'un compteur.
    for group in 0..unsafe { GetActiveProcessorGroupCount() } {
        // SAFETY : idem.
        let mut rows = vec![Performance::default(); unsafe { GetActiveProcessorCount(group) } as usize];
        let mut returned = 0;
        // SAFETY : l'entrée est un numéro de groupe (u16), la sortie un tableau dont la taille exacte est annoncée.
        let status = unsafe {
            NtQuerySystemInformationEx(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                (&raw const group).cast(),
                size_of::<u16>() as u32,
                rows.as_mut_ptr().cast(),
                size_of_val(rows.as_slice()) as u32,
                &mut returned,
            )
        };
        if status < 0 || returned as usize != size_of_val(rows.as_slice()) {
            return Vec::new();
        }
        all.extend(rows.iter().map(|r| CpuTimes { idle: r.idle.max(0) as u64, total: r.kernel.saturating_add(r.user).max(0) as u64 }));
    }
    all
}

pub fn logical() -> usize {
    // SAFETY : simple lecture d'un compteur.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) as usize }
}

/// Cœurs physiques de tous les processeurs.
pub fn physical() -> Option<f64> {
    let mut size = 0;
    // SAFETY : premier appel sans tampon, pour connaître la taille.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut size) };
    if size == 0 || size > 1 << 20 {
        return None;
    }
    let mut data = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY : tampon aligné sur 8 octets, d'au moins `size` octets.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(data.as_mut_ptr().cast()), &mut size) }.ok()?;
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).take(size as usize).collect();
    let count = count_records(&bytes);
    (count > 0).then_some(count as f64)
}

/// Enregistrements de taille variable : `{ type: u32, taille: u32, … }`, 0 = cœur.
fn count_records(mut bytes: &[u8]) -> usize {
    let mut count = 0;
    while let Some(([a, b, c, d, e, f, g, h], _)) = bytes.split_first_chunk() {
        let size = u32::from_ne_bytes([*e, *f, *g, *h]) as usize;
        if size < 8 || size > bytes.len() {
            break;
        }
        count += (u32::from_ne_bytes([*a, *b, *c, *d]) == RelationProcessorCore.0 as u32) as usize;
        bytes = &bytes[size..];
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enregistrements_de_coeurs_tronques() {
        let record = |kind: u32, size: u32, bytes: usize| {
            let mut r = [kind.to_ne_bytes(), size.to_ne_bytes()].concat();
            r.resize(bytes, 0);
            r
        };
        let good = [record(0, 16, 16), record(1, 8, 8), record(0, 24, 24)].concat();
        assert_eq!(count_records(&good), 2);
        assert_eq!(count_records(&good[..good.len() - 1]), 1);
        assert_eq!(count_records(&record(0, 0, 16)), 0);
        assert_eq!(count_records(&[]), 0);
    }

    #[test]
    fn temps_par_coeur() {
        let times = times();
        assert_eq!(times.len(), logical());
        assert!(times.iter().all(|t| t.total > 0 && t.idle <= t.total));
    }
}
