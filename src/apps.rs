//! Les applis à installer : catalogue, liste enregistrée au format de `winget export`, appels à winget.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Préfixe des identifiants du Microsoft Store.
const STORE: &str = "msstore:";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Au-delà, le fichier choisi n'est pas une liste d'applis.
const MAX_FILE: u64 = 1 << 20;

pub const NO_WINGET: &str = "winget est absent. Mettez à jour « Programme d’installation d’application » dans le Microsoft Store.";
const BAD_LIST: &str = "Ce fichier n’est pas une liste d’applis.";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct App {
    pub name: &'static str,
    pub id: &'static str,
    pub about: &'static str,
}

/// Où en est une appli.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Waiting,
    Installing,
    Installed,
    /// Installée, mais Windows doit redémarrer.
    Restart,
    Failed(String),
    /// Retirée de la file avant son tour.
    Cancelled,
}

/// Le catalogue par catégorie. Tiré de WinUtil (MIT) ; les identifiants sont ceux de winget.
pub fn catalog() -> &'static [(&'static str, Vec<App>)] {
    static ALL: OnceLock<Vec<(&str, Vec<App>)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<(&str, Vec<App>)> = Vec::new();
        for l in include_str!("../assets/apps.txt").lines() {
            if let Some(category) = l.strip_prefix("# ") {
                all.push((category, Vec::new()));
            } else if let [name, id, about] = l.split('|').collect::<Vec<_>>()[..]
                && let Some((_, apps)) = all.last_mut()
            {
                apps.push(App { name, id, about });
            }
        }
        all
    })
}

/// Nom du catalogue, sinon l'identifiant.
pub fn name(id: &str) -> &str {
    catalog().iter().flat_map(|c| &c.1).find(|a| a.id == id).map_or(id, |a| a.name)
}

/// Un identifiant vient parfois d'un fichier : jamais une option de winget, ni un caractère inattendu.
pub fn valid(id: &str) -> bool {
    let id = id.strip_prefix(STORE).unwrap_or(id);
    (1..=128).contains(&id.len()) && !id.starts_with('-') && id.chars().all(|c| c.is_alphanumeric() || "._+-".contains(c))
}

/// La liste, lisible aussi par `winget import`.
pub fn write_list<'a>(ids: impl IntoIterator<Item = &'a String>) -> String {
    let (store, winget): (Vec<&String>, Vec<&String>) = ids.into_iter().partition(|i| i.starts_with(STORE));
    let packages = |ids: Vec<&String>| -> Vec<Value> {
        ids.iter().map(|i| json!({ "PackageIdentifier": i.strip_prefix(STORE).unwrap_or(i) })).collect()
    };
    let mut sources = Vec::new();
    if !winget.is_empty() {
        sources.push(json!({ "Packages": packages(winget), "SourceDetails": {
            "Argument": "https://cdn.winget.microsoft.com/cache", "Identifier": "Microsoft.Winget.Source_8wekyb3d8bbwe",
            "Name": "winget", "Type": "Microsoft.PreIndexed.Package" } }));
    }
    if !store.is_empty() {
        sources.push(json!({ "Packages": packages(store), "SourceDetails": {
            "Argument": "https://storeedgefd.dsx.mp.microsoft.com/v9.0", "Identifier": "StoreEdgeFD",
            "Name": "msstore", "Type": "Microsoft.Rest" } }));
    }
    let list = json!({ "$schema": "https://aka.ms/winget-packages.schema.2.0.json", "Sources": sources });
    serde_json::to_string_pretty(&list).unwrap_or_default()
}

/// Les identifiants valides d'une liste. Une source inconnue est ignorée.
pub fn read_list(text: &str) -> Result<BTreeSet<String>, &'static str> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| BAD_LIST)?;
    let mut ids = BTreeSet::new();
    for source in v["Sources"].as_array().ok_or(BAD_LIST)? {
        let prefix = match source["SourceDetails"]["Name"].as_str() {
            Some("winget") => "",
            Some("msstore") => STORE,
            _ => continue,
        };
        let packages = source["Packages"].as_array().into_iter().flatten();
        ids.extend(packages.filter_map(|p| p["PackageIdentifier"].as_str()).map(|i| format!("{prefix}{i}")).filter(|i| valid(i)));
    }
    if ids.is_empty() { Err("Cette liste ne contient aucune appli.") } else { Ok(ids) }
}

pub fn open_list(file: &std::path::Path) -> Result<BTreeSet<String>, &'static str> {
    if std::fs::metadata(file).map_err(|_| BAD_LIST)?.len() > MAX_FILE {
        return Err(BAD_LIST);
    }
    read_list(&std::fs::read_to_string(file).map_err(|_| BAD_LIST)?)
}

/// Lance winget sans fenêtre et rend son code. Chemin complet : un faux `winget.exe` ailleurs n'est jamais lancé.
fn winget(args: &[&str]) -> Result<u32, String> {
    let exe = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(NO_WINGET)?).join(r"Microsoft\WindowsApps\winget.exe");
    let status = Command::new(exe)
        .args(args)
        .args(["--accept-source-agreements", "--disable-interactivity"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|_| NO_WINGET)?;
    Ok(status.code().unwrap_or(-1) as u32)
}

/// Les applis de ce PC que winget sait réinstaller.
pub fn installed() -> Result<BTreeSet<String>, String> {
    let file = std::env::temp_dir().join(format!("orbit-applis-{}.json", std::process::id()));
    let run = winget(&["export", "-o", &file.to_string_lossy()]);
    let list = open_list(&file);
    let _ = std::fs::remove_file(&file);
    run?;
    list.map_err(|_| "winget n’a pas pu lire les applis de ce PC.".into())
}

// shortcut: aucun délai, un installateur qui attend une réponse bloque la suite ; à revoir si cela se voit.
pub fn install(id: &str) -> Step {
    if !valid(id) {
        return Step::Failed("Identifiant refusé.".into());
    }
    let (source, id) = id.strip_prefix(STORE).map_or(("winget", id), |i| ("msstore", i));
    let args = ["install", "--id", id, "--exact", "--source", source, "--silent", "--no-upgrade", "--accept-package-agreements"];
    winget(&args).map_or_else(Step::Failed, outcome)
}

/// Ce que veut dire le code de winget (`winget error <code>`).
fn outcome(code: u32) -> Step {
    let why = match code {
        // Déjà là, même dans une autre version : rien à faire.
        0 | 0x8A15_002B | 0x8A15_0061 | 0x8A15_010D => return Step::Installed,
        0x8A15_0109 | 0x8A15_010B => return Step::Restart,
        0x8A15_010A => "Redémarrez le PC, puis réessayez.",
        0x8A15_010C => "Installation annulée.",
        0x8A15_0107 | 0x8A15_0008 => "Téléchargement impossible. Vérifiez la connexion.",
        0x8A15_0011 => "Fichier différent de celui annoncé, refusé par sécurité.",
        0x8A15_0014 => "Cette appli n’est plus dans winget.",
        0x8A15_0010 => "Pas de version pour ce PC.",
        0x8A15_0105 => "Pas assez de place sur le disque.",
        0x8A15_0101 | 0x8A15_0103 => "Appli ouverte. Fermez-la, puis réessayez.",
        0x8A15_0102 => "Une autre installation est en cours.",
        _ => return Step::Failed(format!("Échec de l’installation (code {code:#010x}).")),
    };
    Step::Failed(why.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_complet_et_sans_doublon() {
        let source = include_str!("../assets/apps.txt").lines().filter(|l| !l.is_empty() && !l.starts_with("# ")).count();
        let apps: Vec<&App> = catalog().iter().flat_map(|c| &c.1).collect();
        assert_eq!((catalog().len(), apps.len()), (10, source));
        assert!(apps.iter().all(|a| valid(a.id) && !a.name.is_empty() && !a.about.is_empty()));
        assert_eq!(apps.iter().map(|a| a.id).collect::<BTreeSet<_>>().len(), apps.len());
        assert_eq!((name("VideoLAN.VLC"), name("Autre.Appli")), ("VLC", "Autre.Appli"));
    }

    #[test]
    fn liste_ecrite_puis_relue() {
        let ids: BTreeSet<String> = ["VideoLAN.VLC", "Notepad++.Notepad++", "msstore:9NKSQGP7F2NH"].map(String::from).into();
        let text = write_list(&ids);
        assert_eq!(read_list(&text), Ok(ids.clone()));
        assert_eq!(read_list(&format!("\u{feff}{text}")), Ok(ids));
    }

    #[test]
    fn liste_piegee_ou_etrangere() {
        let bad = ["--override", "-h", "a b", "a;calc", "a\"b", "..\\x", "", "msstore:", "msstore:--id"];
        assert!(bad.iter().all(|i| !valid(i)));
        let list = |ids: &[&str], source: &str| {
            json!({ "Sources": [{ "SourceDetails": { "Name": source },
                "Packages": ids.iter().map(|i| json!({ "PackageIdentifier": i })).collect::<Vec<_>>() }] })
            .to_string()
        };
        assert_eq!(read_list(&list(&["--override", "Valve.Steam"], "winget")), Ok(["Valve.Steam".to_string()].into()));
        assert!(read_list(&list(&["Valve.Steam"], "pirate")).is_err());
        assert!(["", "[]", "{}", r#"{"Sources":[]}"#].iter().all(|t| read_list(t).is_err()));
    }

    #[test]
    fn codes_de_winget() {
        assert_eq!((outcome(0), outcome(0x8A15_0061), outcome(0x8A15_0109)), (Step::Installed, Step::Installed, Step::Restart));
        assert_eq!(outcome(0x8A15_0011), Step::Failed("Fichier différent de celui annoncé, refusé par sécurité.".into()));
        assert!(matches!(outcome(1), Step::Failed(t) if t.contains("0x00000001")));
    }

    #[test]
    #[ignore = "lit la vraie machine"]
    fn applis_reelles() {
        let start = std::time::Instant::now();
        let ids = installed().unwrap();
        println!("{} applis en {:?}", ids.len(), start.elapsed());
        // Déjà présente : winget ne doit rien réinstaller.
        if let Some(id) = ids.iter().find(|i| name(i) != i.as_str()) {
            println!("déjà là : {:?} en {:?}", install(id), start.elapsed());
        }
        println!("inconnue : {:?}", install("Orbit.CetteAppliNExistePas"));
    }
}
