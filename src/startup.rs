//! Lancement avec Windows : une valeur dans la clé `Run` du compte, rien d'autre.
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::core::{HSTRING, w};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Ajoute ou retire Orbit du démarrage. Réécrit le chemin s'il y est déjà : l'exe a pu bouger.
pub fn set(on: bool) -> bool {
    std::env::current_exe().is_ok_and(|exe| write(RUN, on.then_some(&exe)))
}

pub fn is_on() -> bool {
    present(RUN)
}

fn present(key: &str) -> bool {
    // SAFETY : aucun tampon demandé, seulement l'existence de la valeur.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), w!("Orbit"), RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

fn write(key: &str, exe: Option<&std::path::PathBuf>) -> bool {
    let key = HSTRING::from(key);
    let Some(exe) = exe else {
        // SAFETY : les deux textes sont terminés par zéro et vivent pendant l'appel.
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, w!("Orbit")) };
        return r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND;
    };
    let mut line = std::ffi::OsString::from("\"");
    line.push(exe);
    line.push("\" --hidden\0");
    let line: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(line.as_os_str()).collect();
    // SAFETY : `line` finit par zéro et la taille donnée est la sienne, en octets.
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, w!("Orbit"), REG_SZ.0, Some(line.as_ptr().cast()), size_of_val(&line[..]) as u32) };
    r == ERROR_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::System::Registry::RegDeleteTreeW;

    fn read(key: &str) -> Option<String> {
        let (mut b, mut size) = ([0u16; 512], 1024u32);
        // SAFETY : la taille donnée est celle du tampon, en octets.
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), w!("Orbit"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut size))
        };
        (r == ERROR_SUCCESS).then(|| crate::native::wide(&b))
    }

    #[test]
    fn writes_moves_and_removes_the_entry() {
        // Jamais la vraie clé Run.
        let key = format!(r"Software\Orbit essai {}", std::process::id());
        assert!(!present(&key));
        assert!(write(&key, None), "retirer une valeur absente n'est pas une erreur");
        assert!(write(&key, Some(&PathBuf::from(r"C:\Mes programmes\orbit.exe"))));
        assert_eq!(read(&key).as_deref(), Some(r#""C:\Mes programmes\orbit.exe" --hidden"#));
        assert!(present(&key));
        assert!(write(&key, Some(&PathBuf::from(r"D:\Orbité\orbit.exe"))));
        assert_eq!(read(&key).as_deref(), Some(r#""D:\Orbité\orbit.exe" --hidden"#));
        assert!(write(&key, None));
        assert!(!present(&key));
        // SAFETY : clé créée par ce test.
        assert_eq!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&key)) }, ERROR_SUCCESS);
    }
}
