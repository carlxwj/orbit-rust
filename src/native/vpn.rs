use super::*;
use crate::model::VpnProfile;
use std::collections::{BTreeMap, HashMap};
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::NetworkManagement::Rras::*;
use windows::core::PCWSTR;

/// Profils RAS de l'utilisateur et du PC : les noms et l'état, jamais les identifiants.
pub fn read() -> Read<Vec<VpnProfile>> {
    // SAFETY : `list` transmet un tableau dont la taille est `bytes`. Sans annuaire précisé, Windows lit celui de
    // l'utilisateur et celui de tous les utilisateurs.
    let entries = unsafe {
        list(
            |data, bytes, count| RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), Some(data), bytes, count),
            |e: &mut RASENTRYNAMEW, size| e.dwSize = size,
        )
    }?;
    // SAFETY : comme ci-dessus.
    let connections =
        unsafe { list(|data, bytes, count| RasEnumConnectionsW(Some(data), bytes, count), |c: &mut RASCONNW, size| c.dwSize = size) };
    let active = connections.ok().map(|all| {
        all.iter()
            .map(|c| {
                let mut status = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..Default::default() };
                // SAFETY : la structure est vivante et sa taille est remplie.
                let code = unsafe { RasGetConnectStatusW(c.hrasconn, &mut status) };
                let name = c.szEntryName;
                (wide(&name), (code == 0).then_some(status.rasconnstate == RASCS_Connected))
            })
            .collect()
    });
    Ok(profiles(entries.iter().map(|e| wide(&e.szEntryName)), active))
}

/// Un profil par nom, sans tenir compte des majuscules. `active` manque si Windows n'a pas donné les connexions.
fn profiles(names: impl Iterator<Item = String>, active: Option<HashMap<String, Option<bool>>>) -> Vec<VpnProfile> {
    let active = active.map(|all| all.into_iter().map(|(name, on)| (name.to_lowercase(), on)).collect::<HashMap<_, _>>());
    let mut rows = BTreeMap::new();
    for name in names.filter(|n| !n.is_empty()) {
        let key = name.to_lowercase();
        let connected = active.as_ref().and_then(|all| all.get(&key).copied().unwrap_or(Some(false)));
        rows.entry(key).or_insert(VpnProfile { name, connected });
    }
    rows.into_values().collect()
}

/// Appel RAS en deux temps : la taille, puis les données.
unsafe fn list<T: Default + Clone>(call: impl Fn(*mut T, *mut u32, *mut u32) -> u32, size: impl Fn(&mut T, u32)) -> Read<Vec<T>> {
    let one = size_of::<T>();
    let mut data = vec![T::default()];
    for _ in 0..3 {
        size(&mut data[0], one as u32);
        let (mut bytes, mut count) = ((data.len() * one) as u32, 0);
        match call(data.as_mut_ptr(), &mut bytes, &mut count) {
            0 => {
                data.truncate(count as usize);
                return Ok(data);
            }
            ERROR_BUFFER_TOO_SMALL if bytes <= 4 << 20 => data = vec![T::default(); bytes as usize / one + 1],
            // Aucun annuaire : aucun profil.
            ERROR_CANNOT_OPEN_PHONEBOOK | ERROR_CANNOT_FIND_PHONEBOOK_ENTRY => return Ok(Vec::new()),
            code => return Err(state(WIN32_ERROR(code).into())),
        }
    }
    Err(MetricState::TemporarilyUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profils_sans_doublon_et_etat() {
        let names = || ["Travail", "", "TRAVAIL", "Maison", "Autre"].map(String::from).into_iter();
        let active = HashMap::from([("travail".to_string(), Some(true)), ("Autre".to_string(), None)]);
        let got = |active| profiles(names(), active).into_iter().map(|p| (p.name, p.connected)).collect::<Vec<_>>();
        assert_eq!(got(Some(active)), [("Autre".into(), None), ("Maison".into(), Some(false)), ("Travail".into(), Some(true))]);
        assert!(got(None).iter().all(|p| p.1.is_none()));
    }

    #[test]
    fn liste_en_deux_temps() {
        let answer = |available: u32| {
            move |data: *mut u32, bytes: *mut u32, count: *mut u32| unsafe {
                let room = *bytes / 4;
                (*bytes, *count) = (available * 4, available);
                if room < available {
                    return ERROR_BUFFER_TOO_SMALL;
                }
                (0..available).for_each(|i| *data.add(i as usize) = i);
                0
            }
        };
        unsafe {
            assert_eq!(list(answer(0), |_, _| ()), Ok(vec![]));
            assert_eq!(list(answer(3), |_, _| ()), Ok(vec![0, 1, 2]));
            assert_eq!(list(answer(2 << 20), |_, _| ()), Err(MetricState::TemporarilyUnavailable));
            assert_eq!(list(|_: *mut u32, _, _| 5, |_, _| ()), Err(MetricState::PermissionRequired));
        }
    }

    #[test]
    #[ignore = "matériel réel"]
    fn vpn_reel() {
        let start = std::time::Instant::now();
        println!("profils {:?} en {:?}", read().map(|p| p.len()), start.elapsed());
        // Une taille de structure fausse donnerait ici l'erreur 632.
        let mut count = 0;
        let mut one = RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() };
        let mut bytes = one.dwSize;
        println!("connexions : code {}", unsafe { RasEnumConnectionsW(Some(&mut one), &mut bytes, &mut count) });
    }
}
