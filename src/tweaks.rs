//! Réglages Windows de la page Optimisation : des nombres du registre, connus d'avance, qu'on sait tous remettre.
use crate::storage::Store;
use std::collections::BTreeMap;
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

pub struct Tweak {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub effect: &'static str,
    pub risk: &'static str,
    values: &'static [Value],
}

struct Value {
    /// Réglage du PC entier (`HKLM`, droits administrateur) plutôt que du compte.
    machine: bool,
    key: &'static str,
    name: &'static str,
    on: u32,
    off: u32,
    /// Ce que Windows fait quand la valeur n'existe pas.
    absent: u32,
}

const fn user(key: &'static str, name: &'static str, on: u32, off: u32, absent: u32) -> Value {
    Value { machine: false, key, name, on, off, absent }
}
const fn machine(key: &'static str, name: &'static str, on: u32, off: u32, absent: u32) -> Value {
    Value { machine: true, key, name, on, off, absent }
}

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const GAMES: &str = "Jeux";
const SYSTEM: &str = "Démarrage et Explorateur";
const PRIVACY: &str = "Publicité et suggestions";

pub const ALL: &[Tweak] = &[
    Tweak {
        id: "game-mode",
        group: GAMES,
        title: "Mode Jeu",
        effect: "Windows donne la priorité au jeu et retarde ses mises à jour pendant la partie.",
        risk: "aucun connu.",
        values: &[user(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1, 0, 1)],
    },
    Tweak {
        id: "game-capture",
        group: GAMES,
        title: "Couper l’enregistrement de la Game Bar",
        effect: "Évite un enregistrement en double si vous utilisez celui d’AMD, de NVIDIA ou d’OBS.",
        risk: "Windows + Alt + R n’enregistre plus.",
        values: &[
            user(r"System\GameConfigStore", "GameDVR_Enabled", 0, 1, 1),
            user(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0, 1, 1),
        ],
    },
    Tweak {
        id: "gpu-scheduling",
        group: GAMES,
        title: "Planification GPU matérielle",
        effect: "La carte graphique gère elle-même sa file d’attente. Après un redémarrage, et si la carte le permet.",
        risk: "peut gêner un vieux pilote. Demande l’accord administrateur.",
        values: &[machine(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 2, 1, 1)],
    },
    Tweak {
        id: "full-shutdown",
        group: SYSTEM,
        title: "Arrêt complet du PC",
        effect: "Coupe le « démarrage rapide », qui garde l’état des pilotes d’un arrêt à l’autre.",
        risk: "le PC démarre quelques secondes plus lentement. Demande l’accord administrateur.",
        values: &[machine(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0, 1, 1)],
    },
    Tweak {
        id: "extensions",
        group: SYSTEM,
        title: "Voir les extensions de fichiers",
        effect: "Un faux document qui finit par .exe se repère tout de suite. Visible dans les nouvelles fenêtres.",
        risk: "en renommant un fichier, on peut effacer son extension.",
        values: &[user(ADVANCED, "HideFileExt", 0, 1, 1)],
    },
    Tweak {
        id: "end-task",
        group: SYSTEM,
        title: "« Fin de tâche » dans la barre des tâches",
        effect: "Un clic droit sur une appli bloquée permet de la fermer.",
        risk: "le travail non enregistré de l’appli fermée est perdu.",
        values: &[user(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", "TaskbarEndTask", 1, 0, 0)],
    },
    Tweak {
        id: "start-ads",
        group: PRIVACY,
        title: "Menu Démarrer sans suggestions",
        effect: "Retire les applis et astuces proposées par Microsoft.",
        risk: "aucun connu.",
        values: &[user(ADVANCED, "Start_IrisRecommendations", 0, 1, 1), user(CONTENT, "SystemPaneSuggestionsEnabled", 0, 1, 1)],
    },
    Tweak {
        id: "explorer-ads",
        group: PRIVACY,
        title: "Explorateur sans publicité",
        effect: "Retire les annonces OneDrive et Microsoft 365 de l’Explorateur.",
        risk: "masque aussi les autres messages des services de synchronisation.",
        values: &[user(ADVANCED, "ShowSyncProviderNotifications", 0, 1, 1)],
    },
    Tweak {
        id: "tips",
        group: PRIVACY,
        title: "Pas d’astuces ni de relances",
        effect: "Retire les conseils de Windows, les suggestions des Paramètres et l’écran « Terminons la configuration ».",
        risk: "les nouveautés de Windows ne sont plus présentées.",
        values: &[
            user(CONTENT, "SubscribedContent-338389Enabled", 0, 1, 1),
            user(CONTENT, "SubscribedContent-310093Enabled", 0, 1, 1),
            user(CONTENT, "SubscribedContent-338393Enabled", 0, 1, 1),
            user(CONTENT, "SubscribedContent-353694Enabled", 0, 1, 1),
            user(CONTENT, "SubscribedContent-353696Enabled", 0, 1, 1),
            user(r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0, 1, 1),
        ],
    },
    Tweak {
        id: "silent-apps",
        group: PRIVACY,
        title: "Pas d’applis ajoutées toutes seules",
        effect: "Empêche Windows d’installer des applis sponsorisées. Celles déjà là restent.",
        risk: "aucun connu.",
        values: &[user(CONTENT, "SilentInstalledAppsEnabled", 0, 1, 1)],
    },
    Tweak {
        id: "ad-id",
        group: PRIVACY,
        title: "Pas de publicité personnalisée",
        effect: "Coupe l’identifiant publicitaire et les conseils tirés de vos données de diagnostic.",
        risk: "les publicités des applis restent, sans être ciblées.",
        values: &[
            user(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, 1, 1),
            user(r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0, 1, 1),
        ],
    },
];

/// Ce qu'il y avait avant Orbit, réglage par réglage ; `None` : la valeur n'existait pas.
pub type Saved = BTreeMap<String, Vec<Option<u32>>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub on: bool,
    /// Activé par Orbit, qui sait donc remettre l'état d'avant.
    pub ours: bool,
}
pub type States = BTreeMap<&'static str, State>;

const UNREADABLE: &str = "Windows n’a pas laissé lire ces réglages.";
const REFUSED: &str = "Accord administrateur refusé : les réglages du PC n’ont pas changé.";
const UNWRITTEN: &str = "Windows a refusé un des réglages.";

fn read(v: &Value) -> Result<Option<u32>, &'static str> {
    let (mut n, mut size) = (0u32, 4u32);
    let root = if v.machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
    // SAFETY : la taille donnée est celle du nombre qui reçoit la valeur.
    let r = unsafe {
        let out = Some((&raw mut n).cast());
        RegGetValueW(root, &HSTRING::from(v.key), &HSTRING::from(v.name), RRF_RT_REG_DWORD, None, out, Some(&mut size))
    };
    match r {
        ERROR_SUCCESS => Ok(Some(n)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        _ => Err(UNREADABLE),
    }
}

/// Écrit une valeur du compte, ou la retire.
fn write(v: &Value, to: Option<u32>) -> bool {
    let (key, name) = (HSTRING::from(v.key), HSTRING::from(v.name));
    // SAFETY : textes terminés par zéro, et la taille est celle du nombre donné.
    unsafe {
        match to {
            Some(n) => RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_DWORD.0, Some((&raw const n).cast()), 4) == ERROR_SUCCESS,
            None => {
                matches!(RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name), ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
            }
        }
    }
}

fn is_on(t: &Tweak, now: &[Option<u32>]) -> bool {
    t.values.iter().zip(now).all(|(v, n)| n.unwrap_or(v.absent) == v.on)
}

/// Ce qu'il faut écrire pour passer `t` à `on`. Avant d'activer, note l'état actuel dans `saved`.
fn plan(t: &'static Tweak, on: bool, now: Vec<Option<u32>>, saved: &mut Saved) -> Vec<(&'static Value, Option<u32>)> {
    if is_on(t, &now) == on {
        return Vec::new();
    }
    let to: Vec<Option<u32>> = if on {
        saved.insert(t.id.into(), now);
        t.values.iter().map(|v| Some(v.on)).collect()
    } else {
        let before = saved.get(t.id).filter(|b| b.len() == t.values.len() && !is_on(t, b));
        before.cloned().unwrap_or_else(|| t.values.iter().map(|v| Some(v.off)).collect())
    };
    t.values.iter().zip(to).collect()
}

/// Applique ces changements (aucun : lit seulement), puis rend l'état réel et ce qui a manqué.
pub fn apply(store: &Store, changes: &[(&'static str, bool)]) -> (States, Option<&'static str>) {
    let mut saved = store.load_tweaks();
    let error = change(store, changes, &mut saved).err();
    let states = ALL.iter().filter_map(|t| {
        let now = t.values.iter().map(read).collect::<Result<Vec<_>, _>>().ok()?;
        let on = is_on(t, &now);
        Some((t.id, State { on, ours: on && saved.contains_key(t.id) }))
    });
    (states.collect(), error)
}

fn change(store: &Store, changes: &[(&'static str, bool)], saved: &mut Saved) -> Result<(), &'static str> {
    if changes.is_empty() {
        return Ok(());
    }
    let mut todo = Vec::new();
    for (id, on) in changes {
        let t = ALL.iter().find(|t| t.id == *id).ok_or(UNWRITTEN)?;
        let now = t.values.iter().map(read).collect::<Result<Vec<_>, _>>()?;
        todo.extend(plan(t, *on, now, saved));
    }
    // L'état d'avant est sur le disque avant la première écriture.
    store.save_tweaks(saved).map_err(|_| "L’état actuel n’a pas pu être noté : rien n’a changé.")?;
    let (machine, user): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(v, _)| v.machine);
    let written = user.into_iter().fold(true, |ok, (v, to)| write(v, to) && ok);
    if !machine.is_empty() {
        let system = system().ok_or(UNWRITTEN)?;
        match elevated(&system.join("cmd.exe"), &command_line(&system.join("reg.exe").to_string_lossy(), &machine)) {
            Some(0) => {}
            Some(_) => return Err(UNWRITTEN),
            None => return Err(REFUSED),
        }
    }
    if !written {
        return Err(UNWRITTEN);
    }
    for (id, _) in changes.iter().filter(|(_, on)| !on) {
        saved.remove(*id);
    }
    let _ = store.save_tweaks(saved);
    Ok(())
}

/// Tous les réglages du PC en une fois, pour une seule demande d'accord. Rien n'y vient de l'utilisateur.
fn command_line(reg: &str, todo: &[(&Value, Option<u32>)]) -> String {
    let one = |(v, to): &(&Value, Option<u32>)| match to {
        Some(n) => format!(r#""{reg}" add "HKLM\{}" /v {} /t REG_DWORD /d {n} /f"#, v.key, v.name),
        None => format!(r#""{reg}" delete "HKLM\{}" /v {} /f"#, v.key, v.name),
    };
    format!(r#"/d /s /c "{}""#, todo.iter().map(one).collect::<Vec<_>>().join(" && "))
}

fn system() -> Option<PathBuf> {
    let mut b = [0u16; 260];
    // SAFETY : la fonction reçoit la taille du tampon avec lui.
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    (n > 0 && n < b.len()).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n])))
}

/// Lance un programme de Windows en administrateur, sans fenêtre, et attend son code. `None` : accord refusé.
fn elevated(exe: &std::path::Path, args: &str) -> Option<u32> {
    let (exe, args) = (HSTRING::from(exe), HSTRING::from(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY : les textes vivent jusqu'au bout de l'appel, et la poignée reçue n'est fermée qu'une fois.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        ShellExecuteExW(&mut info).ok()?;
        let mut code = u32::MAX;
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Some(code)
    }
}

/// Windows ignore sans le dire une demande faite moins de 24 h après la précédente : on compare les numéros.
const RESTORE: &str = "$ErrorActionPreference='Stop'; try { \
    $a = (Get-ComputerRestorePoint | Select-Object -Last 1).SequenceNumber; \
    Checkpoint-Computer -Description 'Orbit' -RestorePointType MODIFY_SETTINGS; \
    $b = (Get-ComputerRestorePoint | Select-Object -Last 1).SequenceNumber; \
    if ($a -eq $b) { exit 2 } else { exit 0 } } catch { exit 1 }";

/// Crée un point de restauration et rend le message à montrer.
pub fn restore_point() -> &'static str {
    let Some(system) = system() else {
        return UNWRITTEN;
    };
    let args = format!("-NoProfile -NonInteractive -Command \"{RESTORE}\"");
    match elevated(&system.join(r"WindowsPowerShell\v1.0\powershell.exe"), &args) {
        Some(0) => "Point de restauration créé.",
        Some(2) => "Windows n’en crée qu’un par 24 heures : le dernier est encore récent.",
        Some(_) => "Point de restauration refusé. La protection du système est peut-être désactivée.",
        None => "Accord administrateur refusé : aucun point de restauration créé.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    fn tweak(id: &str) -> &'static Tweak {
        ALL.iter().find(|t| t.id == id).unwrap()
    }
    fn to(p: &[(&Value, Option<u32>)]) -> Vec<Option<u32>> {
        p.iter().map(|x| x.1).collect()
    }

    #[test]
    fn annuler_remet_exactement_l_etat_d_avant() {
        let (t, mut saved) = (tweak("game-capture"), Saved::new());
        // Une valeur absente, l'autre déjà bonne : l'annulation retire l'une et garde l'autre.
        assert_eq!(to(&plan(t, true, vec![None, Some(0)], &mut saved)), [Some(0), Some(0)]);
        assert_eq!(to(&plan(t, false, vec![Some(0), Some(0)], &mut saved)), [None, Some(0)]);
        // Déjà actif avant Orbit : rien à noter, et l'arrêt met la valeur de Windows.
        saved.clear();
        assert!(plan(t, true, vec![Some(0), Some(0)], &mut saved).is_empty() && saved.is_empty());
        assert_eq!(to(&plan(t, false, vec![Some(0), Some(0)], &mut saved)), [Some(1), Some(1)]);
        // Un fichier abîmé ne fait pas écrire n'importe quoi.
        saved.insert(t.id.into(), vec![Some(7)]);
        assert_eq!(to(&plan(t, false, vec![Some(0), Some(0)], &mut saved)), [Some(1), Some(1)]);
    }

    #[test]
    fn une_valeur_absente_suit_windows() {
        assert!(is_on(tweak("game-mode"), &[None]) && !is_on(tweak("end-task"), &[None]) && !is_on(tweak("extensions"), &[None]));
    }

    #[test]
    fn catalogue_coherent() {
        for (i, t) in ALL.iter().enumerate() {
            assert!(ALL[..i].iter().all(|o| o.id != t.id) && !t.values.is_empty(), "{}", t.id);
            for v in t.values {
                assert!(v.on != v.off && (v.absent == v.on || v.absent == v.off), "{}", v.name);
                assert!(!v.name.contains([' ', '"', '&', '%']) && !v.key.contains(['"', '&', '%']), "{}", v.name);
            }
        }
    }

    #[test]
    fn ecrit_et_retire_dans_le_registre() {
        // Jamais un vrai réglage : une clé jetée à la fin.
        let key: &'static str = format!(r"Software\Orbit essai réglages {}", std::process::id()).leak();
        let v = user(key, "Essai", 1, 0, 0);
        assert_eq!(read(&v), Ok(None));
        assert!(write(&v, None), "retirer une valeur absente n'est pas une erreur");
        assert!(write(&v, Some(5)));
        assert_eq!(read(&v), Ok(Some(5)));
        assert!(write(&v, None));
        assert_eq!(read(&v), Ok(None));
        // SAFETY : la clé créée par ce test, rien d'autre.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }

    /// La vraie ligne passe par cmd et reg, mais sur une clé du compte et sans droits administrateur.
    #[test]
    fn la_ligne_administrateur_est_comprise_par_windows() {
        let key: &'static str = format!(r"Software\Orbit essai ligne {}", std::process::id()).leak();
        let (a, b) = (user(key, "A", 1, 0, 0), user(key, "B", 1, 0, 0));
        assert!(write(&b, Some(3)));
        let system = system().unwrap();
        let line = command_line(&system.join("reg.exe").to_string_lossy(), &[(&a, Some(2)), (&b, None)]).replace("HKLM", "HKCU");
        let status = Command::new(system.join("cmd.exe")).raw_arg(line).stdout(std::process::Stdio::null()).status().unwrap();
        assert!(status.success());
        assert_eq!((read(&a), read(&b)), (Ok(Some(2)), Ok(None)));
        // SAFETY : la clé créée par ce test, rien d'autre.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }

    #[test]
    #[ignore = "lit les réglages de ce PC, sans rien changer"]
    fn lit_ce_pc() {
        let dir = std::env::temp_dir().join(format!("orbit-reglages-{}", std::process::id()));
        let (states, error) = apply(&Store::new(dir), &[]);
        assert!(error.is_none() && states.len() == ALL.len());
        println!("{states:#?}");
    }
}
