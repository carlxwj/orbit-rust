//! Barrettes de mémoire lues dans la table du BIOS, sans WMI. Les numéros de série ne sont jamais lus.
use super::*;
use crate::format::UNAVAILABLE;
use crate::model::{MemoryModule, Metric};
use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

const SOURCE: &str = "SMBIOS GetSystemFirmwareTable";

pub fn read() -> Read<Vec<MemoryModule>> {
    Ok(modules(&table()?))
}

/// Selon le BIOS : fréquence maximale du processeur en MHz, et type de machine.
pub fn facts() -> Read<(Option<f64>, Option<&'static str>)> {
    let table = table()?;
    Ok((max_speed(&table), chassis(&table)))
}

/// Le texte, ou rien si le fabricant n'a pas rempli la case.
pub fn real(text: &str) -> &str {
    const BLANK: [&str; 8] = [
        "unknown", "default string", "to be filled by o.e.m.", "system product name", "system manufacturer", "not specified", "undefined", "n/a",
    ];
    if BLANK.contains(&text.trim().to_lowercase().as_str()) { "" } else { text }
}

fn table() -> Read<Vec<u8>> {
    // SAFETY : premier appel sans tampon, pour connaître la taille.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) } as usize;
    if !(8..=4 << 20).contains(&size) {
        return Err(MetricState::Unsupported);
    }
    let mut table = vec![0; size];
    // SAFETY : la tranche porte sa propre taille.
    if unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut table)) } as usize != size {
        return Err(MetricState::TemporarilyUnavailable);
    }
    Ok(table)
}

pub fn kind(code: Option<u32>) -> &'static str {
    match code {
        Some(24) => "DDR3",
        Some(26) => "DDR4",
        Some(30) => "LPDDR4",
        Some(34) => "DDR5",
        Some(35) => "LPDDR5",
        _ => UNAVAILABLE,
    }
}

fn modules(raw: &[u8]) -> Vec<MemoryModule> {
    structures(raw).into_iter().filter(|s| s.0 == 17).filter_map(|(_, fixed, strings)| module(fixed, strings)).collect()
}

fn max_speed(raw: &[u8]) -> Option<f64> {
    let speed = |fixed: &[u8]| Some(u16::from_le_bytes(*fixed.get(20..)?.first_chunk()?) as f64);
    structures(raw).into_iter().filter(|s| s.0 == 4).find_map(|(_, fixed, _)| speed(fixed).filter(|s| *s > 0.0))
}

fn chassis(raw: &[u8]) -> Option<&'static str> {
    // Le bit de poids fort dit seulement s'il y a un verrou.
    let kind = structures(raw).into_iter().find(|s| s.0 == 3)?.1.get(5)? & 0x7f;
    match kind {
        3..=7 | 15 | 16 | 35 | 36 => Some("Ordinateur de bureau"),
        8..=10 | 14 | 31 | 32 => Some("Ordinateur portable"),
        13 => Some("Tout-en-un"),
        30 => Some("Tablette"),
        _ => None,
    }
}

/// Type, partie fixe et textes de chaque structure. `raw` : en-tête de 8 octets (dont la longueur utile), puis les structures.
fn structures(raw: &[u8]) -> Vec<(u8, &[u8], &[u8])> {
    let mut found = Vec::new();
    let Some((header, mut rest)) = raw.split_first_chunk::<8>() else { return found };
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    rest = &rest[..length.min(rest.len())];
    // Une structure : type, taille de la partie fixe, champs, puis textes finis par zéro, et un zéro de plus.
    while let [kind, size, ..] = *rest {
        let size = size as usize;
        let Some((fixed, tail)) = rest.split_at_checked(size).filter(|_| size >= 4) else { break };
        let Some(end) = tail.windows(2).position(|w| w == [0, 0]) else { break };
        found.push((kind, fixed, &tail[..end]));
        if kind == 127 {
            break;
        }
        rest = &tail[end + 2..];
    }
    found
}

fn module(fixed: &[u8], strings: &[u8]) -> Option<MemoryModule> {
    let word = |at: usize| Some(u16::from_le_bytes(*fixed.get(at..)?.first_chunk()?));
    let double = |at: usize| Some(u32::from_le_bytes(*fixed.get(at..)?.first_chunk()?) & 0x7fff_ffff);
    let text = |at: usize| {
        let index = (*fixed.get(at)? as usize).checked_sub(1)?;
        Some(real(String::from_utf8_lossy(strings.split(|b| *b == 0).nth(index)?).trim()).to_string())
    };
    // 0 : inconnue ; 0xFFFF : trop grande pour ce champ, voir le champ étendu.
    let speed = |at: usize, extended: usize| {
        let value = match word(at)? {
            0xffff => double(extended)?,
            v => v as u32,
        };
        (value > 0).then_some(value as f64)
    };
    const MIB: u64 = 1 << 20;
    let capacity = match word(12)? {
        0 | 0xffff => return None,
        0x7fff => double(28)? as u64 * MIB,
        v if v & 0x8000 != 0 => (v & 0x7fff) as u64 * 1024,
        v => v as u64 * MIB,
    };
    (capacity > 0).then(|| MemoryModule {
        slot: text(16).unwrap_or_default(),
        capacity: Some(capacity),
        manufacturer: text(23).unwrap_or_default(),
        part: text(26).unwrap_or_default(),
        kind: kind(fixed.get(18).map(|k| *k as u32)).into(),
        rated_mts: Metric::new(speed(21, 84), SOURCE).unit("MT/s"),
        configured_mts: Metric::new(speed(32, 88), SOURCE).unit("MT/s"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(structures: &[Vec<u8>]) -> Vec<u8> {
        let body = structures.concat();
        [&[0, 3, 4, 0][..], &(body.len() as u32).to_le_bytes(), &body].concat()
    }
    fn structure(kind: u8, size: u8, fields: &[(usize, &[u8])], strings: &[u8]) -> Vec<u8> {
        let mut s = vec![0; size as usize];
        (s[0], s[1]) = (kind, size);
        for (at, bytes) in fields {
            s[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        s.extend_from_slice(strings);
        s
    }
    fn ddr4() -> Vec<u8> {
        let fields: &[(usize, &[u8])] =
            &[(12, &[0, 0x40]), (16, &[1]), (18, &[26]), (21, &[0x80, 0x0c]), (23, &[2]), (26, &[3]), (32, &[0x10, 0x0e])];
        structure(17, 40, fields, b"DIMM_A2\0Marque\0REF-16G  \0\0")
    }

    #[test]
    fn barrettes_completes_et_emplacements_vides() {
        let empty = structure(17, 40, &[(16, &[1])], b"DIMM_A1\0\0");
        let huge = structure(
            17,
            92,
            &[
                (12, &[0xff, 0x7f]),
                (18, &[34]),
                (21, &[0xff, 0xff]),
                (28, &0x10000u32.to_le_bytes()),
                (32, &[0xff, 0xff]),
                (84, &70000u32.to_le_bytes()),
            ],
            b"\0\0",
        );
        let end = structure(127, 4, &[], b"\0\0");
        let found = modules(&table(&[structure(0, 24, &[], b"BIOS\0\0"), empty, ddr4(), huge, end, ddr4()]));
        assert_eq!(found.len(), 2, "emplacement vide ignoré, rien après la fin de table");
        let m = &found[0];
        assert_eq!((m.slot.as_str(), m.manufacturer.as_str(), m.part.as_str(), m.kind.as_str()), ("DIMM_A2", "Marque", "REF-16G", "DDR4"));
        assert_eq!((m.capacity, m.rated_mts.value, m.configured_mts.value), (Some(16 << 30), Some(3200.0), Some(3600.0)));
        assert_eq!((found[1].capacity, found[1].rated_mts.value), (Some(64 << 30), Some(70000.0)));
        assert_eq!(found[1].configured_mts.value, None, "champ étendu à zéro : inconnue");
        assert_eq!(found[1].slot, "");
    }

    #[test]
    fn frequence_maximale_et_cases_vides() {
        let cpu = |mhz: u16| structure(4, 48, &[(20, &mhz.to_le_bytes())], b"AM4\0\0");
        assert_eq!(max_speed(&table(&[ddr4(), cpu(0), cpu(4650)])), Some(4650.0), "socket vide ignoré");
        let case = |kind: u8| chassis(&table(&[structure(3, 22, &[(5, &[kind])], b"\0\0")]));
        assert_eq!((case(0x83), case(10), case(2)), (Some("Ordinateur de bureau"), Some("Ordinateur portable"), None));
        assert_eq!((max_speed(&table(&[ddr4()])), max_speed(&[])), (None, None));
        assert_eq!((real("Unknown"), real(" Default string "), real("Samsung")), ("", "", "Samsung"));
    }

    #[test]
    fn tables_tronquees_ou_fausses_sans_panique() {
        let full = table(&[ddr4(), ddr4()]);
        assert_eq!(modules(&full).len(), 2);
        for n in 0..full.len() {
            assert!(modules(&full[..n]).len() <= 1);
        }
        for i in 0..full.len() {
            for v in [0, 1, 0x7f, 0xff] {
                let mut bad = full.clone();
                bad[i] = v;
                modules(&bad);
            }
        }
        // Partie fixe plus courte que les champs attendus.
        assert!(modules(&table(&[structure(17, 12, &[], b"\0\0")])).is_empty());
        let short = modules(&table(&[structure(17, 20, &[(12, &[0, 4]), (16, &[9])], b"A\0\0")]));
        assert_eq!((short.len(), short[0].slot.as_str(), short[0].rated_mts.value), (1, "", None));
    }
}
