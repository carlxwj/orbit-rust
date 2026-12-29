//! La page Entretien : réparations, nettoyage, fonctions de Windows, applis intégrées et DNS.
//! Une partie vient de WinUtil et de CrapFixer (licence MIT, voir THIRD-PARTY-NOTICES).
use crate::elevated::{self, Outcome};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
use windows::core::{PWSTR, w};

/// Ce que l'interface peut demander.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Relire les applis intégrées de ce PC.
    Read,
    Run {
        id: &'static str,
        undo: bool,
    },
    Remove(Vec<&'static str>),
    /// Rang dans `DNS`.
    Dns(usize),
}

pub struct Action {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub effect: &'static str,
    /// Dit avant de lancer `button` ; vide : rien à craindre, on ne demande pas.
    pub risk: &'static str,
    pub button: &'static str,
    /// Libellé du bouton contraire, s'il existe.
    pub undo: Option<&'static str>,
    work: Work,
}

enum Work {
    /// Script administrateur, et son contraire.
    Admin(&'static str, &'static str),
    User(&'static str, &'static str),
    /// Fonctions facultatives de Windows.
    Features(&'static [&'static str]),
    /// Appli que winget retire et remet.
    Winget(&'static str),
    Temp,
}

const REPAIR: &str = "Réparer Windows";
const CLEAN: &str = "Nettoyer";
pub const FEATURES: &str = "Fonctions de Windows";

const fn act(
    group: &'static str,
    id: &'static str,
    title: &'static str,
    effect: &'static str,
    risk: &'static str,
    button: &'static str,
    work: Work,
) -> Action {
    Action { id, group, title, effect, risk, button, undo: None, work }
}
const fn pair(
    id: &'static str,
    title: &'static str,
    effect: &'static str,
    risk: &'static str,
    button: &'static str,
    undo: &'static str,
    work: Work,
) -> Action {
    Action { id, group: FEATURES, title, effect, risk, button, undo: Some(undo), work }
}

pub const ACTIONS: &[Action] = &[
    act(
        REPAIR,
        "system-files",
        "Vérifier et réparer les fichiers de Windows",
        "Contrôle le disque système, puis remplace les fichiers de Windows abîmés (chkdsk, DISM, SFC). Compter 10 à 30 minutes.",
        "",
        "Réparer",
        Work::Admin(
            "$e=0; chkdsk.exe $env:SystemDrive /scan; if($LASTEXITCODE){$e=1}; dism.exe /Online /Cleanup-Image /RestoreHealth; \
             if($LASTEXITCODE -and $LASTEXITCODE -ne 3010){$e=1}; sfc.exe /scannow; if($LASTEXITCODE){$e=1}; exit $e",
            "",
        ),
    ),
    act(
        REPAIR,
        "windows-update",
        "Débloquer Windows Update",
        "Repart d’un dossier de téléchargement neuf quand une mise à jour échoue en boucle.",
        "L’historique affiché des mises à jour repart de zéro. Celles déjà installées restent.",
        "Débloquer",
        Work::Admin(
            "$e=0; $s='bits','wuauserv','cryptsvc'; foreach($n in $s){ Stop-Service $n -Force -ErrorAction SilentlyContinue }; \
             foreach($p in ($env:SystemRoot+'\\SoftwareDistribution'),($env:SystemRoot+'\\System32\\catroot2')){ $o=$p+'.orbit'; \
             if(Test-Path -LiteralPath $o){ Remove-Item -LiteralPath $o -Recurse -Force -ErrorAction SilentlyContinue }; \
             try{ Rename-Item -LiteralPath $p -NewName (Split-Path $o -Leaf) -ErrorAction Stop }catch{ $e=1 } }; \
             foreach($n in $s){ Start-Service $n -ErrorAction SilentlyContinue }; exit $e",
            "",
        ),
    ),
    act(
        REPAIR,
        "network",
        "Réinitialiser le réseau",
        "Remet les réglages réseau de Windows à neuf. À finir par un redémarrage.",
        "Une adresse IP fixe, un proxy ou un VPN peuvent être à régler de nouveau.",
        "Réinitialiser",
        Work::Admin(
            "$e=0; netsh.exe winsock reset; if($LASTEXITCODE){$e=1}; netsh.exe winhttp reset proxy; netsh.exe int ip reset; ipconfig.exe /flushdns; exit $e",
            "",
        ),
    ),
    act(
        REPAIR,
        "dns-cache",
        "Vider le cache DNS",
        "À essayer quand un seul site ne s’ouvre plus.",
        "",
        "Vider",
        Work::User("ipconfig.exe /flushdns; exit $LASTEXITCODE", ""),
    ),
    act(
        REPAIR,
        "clock",
        "Remettre l’horloge à l’heure",
        "Règle l’heure sur les serveurs publics de pool.ntp.org.",
        "",
        "Régler",
        Work::Admin(
            "Set-Service w32time -StartupType Manual; Start-Service w32time; \
             w32tm.exe /config /manualpeerlist:'pool.ntp.org' /syncfromflags:manual /update; w32tm.exe /resync /force; exit $LASTEXITCODE",
            "",
        ),
    ),
    act(
        REPAIR,
        "winget",
        "Réparer winget",
        "Réenregistre l’outil dont dépend la page Installation.",
        "",
        "Réparer",
        Work::User(
            "try{ Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.DesktopAppInstaller_8wekyb3d8bbwe -ErrorAction Stop; exit 0 }catch{ exit 1 }",
            "",
        ),
    ),
    act(
        REPAIR,
        "explorer",
        "Relancer l’Explorateur",
        "Recharge la barre des tâches et applique certains réglages d’Optimisation.",
        "Les fenêtres de dossiers ouvertes se ferment.",
        "Relancer",
        Work::User(
            "Stop-Process -Name explorer -Force; Start-Sleep 3; if(-not (Get-Process explorer -ErrorAction SilentlyContinue)){ Start-Process explorer.exe }; exit 0",
            "",
        ),
    ),
    act(
        CLEAN,
        "temp",
        "Fichiers temporaires",
        "Supprime les restes des applis de votre compte, vieux de plus d’un jour.",
        "",
        "Nettoyer",
        Work::Temp,
    ),
    act(
        CLEAN,
        "old-updates",
        "Anciennes mises à jour",
        "Retire les fichiers de Windows déjà remplacés. Compter plusieurs minutes.",
        "",
        "Nettoyer",
        Work::Admin("dism.exe /Online /Cleanup-Image /StartComponentCleanup; if($LASTEXITCODE -eq 3010){exit 0}; exit $LASTEXITCODE", ""),
    ),
    act(
        CLEAN,
        "recycle-bin",
        "Corbeille",
        "Vide la corbeille de tous les disques.",
        "Les fichiers sont supprimés pour de bon.",
        "Vider",
        Work::User("Clear-RecycleBin -Force -ErrorAction SilentlyContinue; exit 0", ""),
    ),
    act(
        CLEAN,
        "disks",
        "Optimiser les disques",
        "TRIM pour un SSD, défragmentation pour un disque dur : Windows choisit.",
        "",
        "Optimiser",
        Work::Admin("defrag.exe /C /O; exit $LASTEXITCODE", ""),
    ),
    pair(
        "netfx3",
        ".NET Framework 3.5",
        "Demandé par d’anciennes applis et d’anciens jeux.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["NetFx3"]),
    ),
    pair(
        "directplay",
        "DirectPlay",
        "Pour les jeux des années 2000 qui refusent de se lancer.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["LegacyComponents", "DirectPlay"]),
    ),
    pair(
        "media-player",
        "Ancien Lecteur Windows Media",
        "Le lecteur d’avant Windows 11.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["WindowsMediaPlayer"]),
    ),
    pair(
        "wsl",
        "Linux dans Windows (WSL)",
        "Une distribution s’installe ensuite depuis le Microsoft Store. Après un redémarrage. Sans WSL, elles ne s’ouvrent plus.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["VirtualMachinePlatform", "Microsoft-Windows-Subsystem-Linux"]),
    ),
    pair(
        "sandbox",
        "Bac à sable Windows",
        "Un Windows jetable pour essayer un programme douteux. Édition Pro, après un redémarrage.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["Containers-DisposableClientVM"]),
    ),
    pair(
        "hyper-v",
        "Hyper-V",
        "Les machines virtuelles de Microsoft. Édition Pro, après un redémarrage.",
        "Certains anti-triche et d’autres logiciels de virtualisation s’en accommodent mal.",
        "Ajouter",
        "Retirer",
        Work::Features(&["Microsoft-Hyper-V-All"]),
    ),
    pair(
        "nfs",
        "Dossiers réseau NFS",
        "Pour ouvrir les partages d’un serveur Linux. Édition Pro.",
        "",
        "Ajouter",
        "Retirer",
        Work::Features(&["ServicesForNFS-ClientOnly", "ClientForNFS-Infrastructure"]),
    ),
    pair(
        "ssh",
        "Serveur SSH",
        "Pour prendre la main sur ce PC en ligne de commande.",
        "Le PC accepte alors des connexions du réseau : il faut un mot de passe solide.",
        "Ajouter",
        "Retirer",
        Work::Admin(
            "try{ Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' -ErrorAction Stop; \
             Set-Service sshd -StartupType Automatic -ErrorAction Stop; Start-Service sshd -ErrorAction Stop; exit 0 }catch{ exit 1 }",
            "Stop-Service sshd -Force -ErrorAction SilentlyContinue; \
             try{ Remove-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' -ErrorAction Stop; exit 0 }catch{ exit 1 }",
        ),
    ),
    pair(
        "f8",
        "Touche F8 au démarrage",
        "Ouvre l’ancien menu avec le mode sans échec.",
        "",
        "Activer",
        "Désactiver",
        Work::Admin(
            "bcdedit.exe /set '{current}' bootmenupolicy legacy; exit $LASTEXITCODE",
            "bcdedit.exe /set '{current}' bootmenupolicy standard; exit $LASTEXITCODE",
        ),
    ),
    pair(
        "reserved-storage",
        "Espace réservé aux mises à jour",
        "Le libérer rend environ 7 Go.",
        "Sans lui, une mise à jour peut échouer sur un disque presque plein.",
        "Libérer",
        "Remettre",
        Work::Admin(
            "dism.exe /Online /Set-ReservedStorageState /State:Disabled; exit $LASTEXITCODE",
            "dism.exe /Online /Set-ReservedStorageState /State:Enabled; exit $LASTEXITCODE",
        ),
    ),
    pair(
        "ultimate-power",
        "Mode « Performances ultimes »",
        "Le processeur ne se met presque plus au repos. En jeu, le gain est rarement mesurable.",
        "Plus de chaleur et de consommation, même sans rien faire. L’annulation remet le mode Équilibré.",
        "Activer",
        "Annuler",
        Work::Admin(
            "powercfg.exe /duplicatescheme e9a42b02-d5df-448d-aa00-03f14749eb61 0b17e700-0b17-4b17-8b17-0b170b170b17; \
             powercfg.exe /setactive 0b17e700-0b17-4b17-8b17-0b170b170b17; exit $LASTEXITCODE",
            "powercfg.exe /setactive 381b4222-f694-41f0-9685-ff5bb260df2e; $e=$LASTEXITCODE; \
             powercfg.exe /delete 0b17e700-0b17-4b17-8b17-0b170b170b17; exit $e",
        ),
    ),
    act(
        FEATURES,
        "bitlocker",
        "Déchiffrer le disque système",
        "Coupe BitLocker sur le disque de Windows. Compter une heure ou plus, en arrière-plan.",
        "Quelqu’un qui vole le PC pourra lire tous vos fichiers. Pour rechiffrer : Paramètres, Confidentialité et sécurité.",
        "Déchiffrer",
        Work::Admin("manage-bde.exe -off $env:SystemDrive; exit $LASTEXITCODE", ""),
    ),
    pair(
        "onedrive",
        "OneDrive",
        "Vos fichiers restent en ligne, sur onedrive.com.",
        "Les fichiers seulement en ligne ne seront plus visibles sur ce PC. Orbit refuse si votre Bureau ou vos Documents sont dans OneDrive.",
        "Retirer",
        "Réinstaller",
        Work::Winget("Microsoft.OneDrive"),
    ),
    pair(
        "edge",
        "Microsoft Edge",
        "Windows n’accepte de le retirer qu’en Europe.",
        "Installez un autre navigateur avant.",
        "Retirer",
        "Réinstaller",
        Work::Winget("Microsoft.Edge"),
    ),
];

pub struct Dns {
    pub name: &'static str,
    pub about: &'static str,
    /// Deux adresses IPv4 puis deux IPv6 ; vide : celles de la box.
    servers: &'static [&'static str],
    /// Adresse des demandes chiffrées (DNS sur HTTPS).
    https: &'static str,
}

const fn dns(name: &'static str, about: &'static str, servers: &'static [&'static str], https: &'static str) -> Dns {
    Dns { name, about, servers, https }
}
pub const DNS: [Dns; 9] = [
    dns("Automatique", "Celui de votre box ou de votre fournisseur.", &[], ""),
    dns(
        "Cloudflare",
        "Rapide, garde peu de traces.",
        &["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111", "2606:4700:4700::1001"],
        "https://cloudflare-dns.com/dns-query",
    ),
    dns(
        "Cloudflare sécurité",
        "Bloque aussi les sites dangereux.",
        &["1.1.1.2", "1.0.0.2", "2606:4700:4700::1112", "2606:4700:4700::1002"],
        "https://security.cloudflare-dns.com/dns-query",
    ),
    dns(
        "Cloudflare famille",
        "Bloque les sites dangereux et pour adultes.",
        &["1.1.1.3", "1.0.0.3", "2606:4700:4700::1113", "2606:4700:4700::1003"],
        "https://family.cloudflare-dns.com/dns-query",
    ),
    dns(
        "Google",
        "Rapide, tenu par Google.",
        &["8.8.8.8", "8.8.4.4", "2001:4860:4860::8888", "2001:4860:4860::8844"],
        "https://dns.google/dns-query",
    ),
    dns(
        "Quad9",
        "Association suisse, bloque les sites dangereux.",
        &["9.9.9.9", "149.112.112.112", "2620:fe::fe", "2620:fe::9"],
        "https://dns.quad9.net/dns-query",
    ),
    dns(
        "OpenDNS",
        "Tenu par Cisco.",
        &["208.67.222.222", "208.67.220.220", "2620:119:35::35", "2620:119:53::53"],
        "https://doh.opendns.com/dns-query",
    ),
    dns(
        "AdGuard",
        "Bloque des publicités et des pisteurs.",
        &["94.140.14.14", "94.140.15.15", "2a10:50c0::ad1:ff", "2a10:50c0::ad2:ff"],
        "https://dns.adguard-dns.com/dns-query",
    ),
    dns(
        "AdGuard famille",
        "Comme AdGuard, et bloque les sites pour adultes.",
        &["94.140.14.15", "94.140.15.16", "2a10:50c0::bad1:ff", "2a10:50c0::bad2:ff"],
        "https://family.adguard-dns.com/dns-query",
    ),
];

pub struct BuiltIn {
    /// Nom du paquet.
    pub id: &'static str,
    pub name: &'static str,
    /// Identifiant du Microsoft Store ; vide : il ne la propose plus.
    pub store: &'static str,
}
const fn app(name: &'static str, id: &'static str, store: &'static str) -> BuiltIn {
    BuiltIn { id, name, store }
}
pub const APPS: &[BuiltIn] = &[
    app("Actualités", "Microsoft.BingNews", "9WZDNCRFHVFW"),
    app("Assistance rapide", "MicrosoftCorporationII.QuickAssist", "9P7BP5VNWKX5"),
    app("Assistance vocale Xbox", "Microsoft.XboxSpeechToTextOverlay", "9P086NHDNB9W"),
    app("Bloc-notes", "Microsoft.WindowsNotepad", "9MSMLRH6LZF3"),
    app("Calculatrice", "Microsoft.WindowsCalculator", "9WZDNCRFHVN5"),
    app("Caméra", "Microsoft.WindowsCamera", "9WZDNCRFJBBG"),
    app("Cartes", "Microsoft.WindowsMaps", ""),
    app("Clipchamp", "Clipchamp.Clipchamp", "9P1J8S7CCWWT"),
    app("Connexion Xbox (utile à des jeux)", "Microsoft.XboxIdentityProvider", "9WZDNCRD1HKW"),
    app("Contacts", "Microsoft.People", ""),
    app("Copilot", "Microsoft.Copilot", "9NHT9RB2F4HD"),
    app("Cortana", "Microsoft.549981C3F5F10", ""),
    app("Courrier et Calendrier", "microsoft.windowscommunicationsapps", "9WZDNCRFHVQM"),
    app("Dev Home", "Microsoft.Windows.DevHome", ""),
    app("Enregistreur vocal", "Microsoft.WindowsSoundRecorder", "9WZDNCRFHWKN"),
    app("Family Safety", "MicrosoftCorporationII.MicrosoftFamily", "9PDJDJS743XF"),
    app("Fenêtres Xbox (utile à des jeux)", "Microsoft.Xbox.TCUI", "9NKNC0LD5NN6"),
    app("Films et TV", "Microsoft.ZuneVideo", "9WZDNCRFJ3P2"),
    app("Game Bar", "Microsoft.XboxGamingOverlay", "9NZKPSTSNW4P"),
    app("Horloge", "Microsoft.WindowsAlarms", "9WZDNCRFJ3PR"),
    app("Hub de commentaires", "Microsoft.WindowsFeedbackHub", "9NBLGGH4R32N"),
    app("Lecteur multimédia", "Microsoft.ZuneMusic", "9WZDNCRFJ3PT"),
    app("Liaison avec les appareils mobiles", "MicrosoftWindows.CrossDevice", "9NTXGKQ8P7N0"),
    app("LinkedIn", "7EE7776C.LinkedInforWindows", "9WZDNCRFJ4Q7"),
    app("Microsoft 365", "Microsoft.MicrosoftOfficeHub", "9WZDNCRD29V9"),
    app("Mobile connecté", "Microsoft.YourPhone", "9NMPJ99VJBWV"),
    app("Météo", "Microsoft.BingWeather", "9WZDNCRFJ3Q2"),
    app("Obtenir de l’aide", "Microsoft.GetHelp", "9PKDZBMV1H3T"),
    app("Outil Capture", "Microsoft.ScreenSketch", "9MZ95KL8MR0L"),
    app("Outlook", "Microsoft.OutlookForWindows", "9NRX63209R7B"),
    app("Paint", "Microsoft.Paint", "9PCFS5B6T72H"),
    app("Paint 3D", "Microsoft.MSPaint", ""),
    app("Pense-bêtes", "Microsoft.MicrosoftStickyNotes", "9NBLGGH4QGHW"),
    app("Photos", "Microsoft.Windows.Photos", "9WZDNCRFJBH4"),
    app("Portail de réalité mixte", "Microsoft.MixedReality.Portal", ""),
    app("Power Automate", "Microsoft.PowerAutomateDesktop", "9NFTCH6J7FHV"),
    app("Recherche Bing", "Microsoft.BingSearch", "9NZBF4GT040C"),
    app("Solitaire", "Microsoft.MicrosoftSolitaireCollection", ""),
    app("Teams", "MSTeams", "XP8BT8DW290MPQ"),
    app("To Do", "Microsoft.Todos", "9NBLGGH5R558"),
    app("Visionneuse 3D", "Microsoft.Microsoft3DViewer", ""),
    app("Widgets : actualités", "Microsoft.StartExperiencesApp", "9PC1H9VN18CM"),
    app("Widgets : panneau", "MicrosoftWindows.Client.WebExperience", "9MSSGKG348SP"),
    app("Windows, prise en main", "Microsoft.Getstarted", ""),
    app("Xbox", "Microsoft.GamingApp", "9MV0B5HZVK9Z"),
];

/// Les outils de Windows, à ouvrir tels quels depuis System32.
pub const TOOLS: &[(&str, &str)] = &[
    ("Alimentation", "powercfg.cpl"),
    ("Connexions réseau", "ncpa.cpl"),
    ("Configuration du système", "msconfig.exe"),
    ("Date et heure", "timedate.cpl"),
    ("Désinstaller un programme", "appwiz.cpl"),
    ("Diagnostic DirectX", "dxdiag.exe"),
    ("Diagnostic de la mémoire", "mdsched.exe"),
    ("Fonctionnalités de Windows", "OptionalFeatures.exe"),
    ("Gestion de l’ordinateur", "compmgmt.msc"),
    ("Gestion des disques", "diskmgmt.msc"),
    ("Gestionnaire de périphériques", "devmgmt.msc"),
    ("Imprimantes", "shell:::{A8A91A66-3A7D-4424-8D24-04E180695C7A}"),
    ("Informations système", "msinfo32.exe"),
    ("Manettes de jeu", "joy.cpl"),
    ("Moniteur de ressources", "resmon.exe"),
    ("Nettoyage de disque", "cleanmgr.exe"),
    ("Observateur d’événements", "eventvwr.msc"),
    ("Panneau de configuration", "control.exe"),
    ("Pare-feu", "firewall.cpl"),
    ("Planificateur de tâches", "taskschd.msc"),
    ("Propriétés système", "sysdm.cpl"),
    ("Région", "intl.cpl"),
    ("Restauration du système", "rstrui.exe"),
    ("Sécurité et maintenance", "wscui.cpl"),
    ("Services", "services.msc"),
    ("Son", "mmsys.cpl"),
    ("Souris", "main.cpl"),
];

/// Chemin complet de l'outil : un faux programme ailleurs n'est jamais lancé.
pub fn tool(i: usize) -> Option<String> {
    let file = TOOLS.get(i)?.1;
    if file.starts_with("shell:") {
        return Some(file.into());
    }
    Some(elevated::system()?.join(file).to_string_lossy().into_owned())
}

const FAILED: &str = "Windows signale un problème. Redémarrez le PC, puis recommencez.";
const REFUSED: &str = "Accord administrateur refusé : rien n’a changé.";
const IN_ONEDRIVE: &str =
    "Votre Bureau, vos Documents ou vos Images sont dans OneDrive. Arrêtez d’abord leur sauvegarde dans les réglages de OneDrive.";
/// Code rendu par le script de OneDrive quand il refuse d'y toucher.
const KEPT: u32 = 3;

/// Fait le travail et rend le message à montrer. Peut durer une demi-heure.
pub fn run(job: &Job) -> Option<String> {
    let outcome = match job {
        Job::Read => return None,
        Job::Remove(ids) => {
            // Seuls des noms du catalogue entrent dans le script.
            let ids: Vec<_> = APPS.iter().filter(|a| ids.contains(&a.id)).map(|a| a.id).collect();
            elevated::as_user(&remove(&ids))
        }
        Job::Dns(i) => elevated::as_admin(&dns_script(DNS.get(*i)?)),
        Job::Run { id, undo } => {
            let a = ACTIONS.iter().find(|a| a.id == *id && (!undo || a.undo.is_some()))?;
            match &a.work {
                Work::Temp => {
                    let freed = clean(&std::env::temp_dir(), Duration::from_secs(24 * 3600));
                    return Some(match freed {
                        None => "Le dossier temporaire de ce compte est à un endroit inhabituel : Orbit n’y touche pas.".into(),
                        Some(n) => format!("{} : {} libérés.", a.title, crate::format::size(Some(n as f64))),
                    });
                }
                Work::Admin(..) | Work::Features(_) => elevated::as_admin(&script(&a.work, *undo)),
                Work::User(..) | Work::Winget(_) => elevated::as_user(&script(&a.work, *undo)),
            }
        }
    };
    let title = match job {
        Job::Run { id, .. } => ACTIONS.iter().find(|a| a.id == *id).map_or("", |a| a.title),
        Job::Dns(i) => DNS[*i].name,
        _ => "Applis de Windows",
    };
    Some(match outcome {
        Outcome::Done(0) => format!("{title} : terminé."),
        Outcome::Done(KEPT) if matches!(job, Job::Run { id: "onedrive", .. }) => IN_ONEDRIVE.into(),
        Outcome::Done(_) => format!("{title} : {FAILED}"),
        Outcome::Refused => REFUSED.into(),
    })
}

fn script(work: &Work, undo: bool) -> String {
    match work {
        Work::Admin(go, back) | Work::User(go, back) => if undo { back } else { go }.to_string(),
        Work::Features(names) => {
            let (verb, all) = if undo { ("Disable", "") } else { ("Enable", " -All") };
            let names = names.join("','");
            format!(
                "try{{ {verb}-WindowsOptionalFeature -Online{all} -NoRestart -FeatureName '{names}' -ErrorAction Stop -WarningAction SilentlyContinue; exit 0 }}catch{{ exit 1 }}"
            )
        }
        Work::Winget(id) => {
            // Un Bureau rangé dans OneDrive disparaîtrait de l'écran avec lui.
            let guard = "$o=$env:OneDrive; if($o){ foreach($f in 'Desktop','MyDocuments','MyPictures'){ \
                 if([Environment]::GetFolderPath($f).StartsWith($o,[StringComparison]::OrdinalIgnoreCase)){ exit 3 } } }; ";
            let guard = if *id == "Microsoft.OneDrive" && !undo { guard } else { "" };
            let verb = if undo { "install --accept-package-agreements" } else { "uninstall" };
            format!(
                "{guard}& ($env:LOCALAPPDATA+'\\Microsoft\\WindowsApps\\winget.exe') {verb} -e --id {id} --silent --accept-source-agreements --disable-interactivity; exit $LASTEXITCODE"
            )
        }
        Work::Temp => String::new(),
    }
}

/// Pour ce compte seulement, comme un clic droit « Désinstaller ».
fn remove(ids: &[&str]) -> String {
    format!(
        "$e=0; foreach($n in '{}'){{ foreach($p in (Get-AppxPackage -Name $n)){{ try{{ Remove-AppxPackage -Package $p.PackageFullName -ErrorAction Stop }}catch{{ $e=1 }} }} }}; exit $e",
        ids.join("','")
    )
}

/// Change le DNS des cartes réseau branchées, pas celui des VPN.
fn dns_script(d: &Dns) -> String {
    let cards =
        "$ErrorActionPreference='Stop'; try{ $a=@(Get-NetAdapter -Physical | Where-Object Status -eq 'Up'); if(-not $a){ exit 1 }; ";
    let set = match d.servers {
        [] => "$a | Set-DnsClientServerAddress -ResetServerAddresses; ".to_string(),
        s => format!(
            "foreach($s in '{}'){{ try{{ if(Get-DnsClientDohServerAddress | Where-Object ServerAddress -eq $s){{ \
             Set-DnsClientDohServerAddress -ServerAddress $s -DohTemplate '{url}' -AllowFallbackToUdp $true -AutoUpgrade $true }}else{{ \
             Add-DnsClientDohServerAddress -ServerAddress $s -DohTemplate '{url}' -AllowFallbackToUdp $true -AutoUpgrade $true }} }}catch{{}} }}; \
             $a | Set-DnsClientServerAddress -ServerAddresses '{}'; try{{ $a | Set-DnsClientServerAddress -ServerAddresses '{}' }}catch{{}}; ",
            s.join("','"),
            s[..2].join("','"),
            s[2..].join("','"),
            url = d.https
        ),
    };
    format!("{cards}{set}Clear-DnsClientCache; exit 0 }}catch{{ exit 1 }}")
}

/// Supprime ce qui n'a pas bougé depuis `age`, sans suivre les liens, et rend les octets libérés.
fn clean(dir: &Path, age: Duration) -> Option<u64> {
    // Un `TEMP` détourné vers un dossier personnel ne doit jamais être vidé.
    let temp = |n: &std::ffi::OsStr| n.eq_ignore_ascii_case("temp") || n.eq_ignore_ascii_case("tmp");
    if !dir.is_absolute() || !dir.file_name().is_some_and(temp) {
        return None;
    }
    let limit = SystemTime::now().checked_sub(age)?;
    Some(sweep(dir, limit))
}

fn sweep(dir: &Path, limit: SystemTime) -> u64 {
    let mut freed = 0;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = entry.metadata() else { continue };
        // Un fichier extrait d'une archive garde sa vieille date : c'est son arrivée ici qui compte.
        let old = [m.modified(), m.created()].into_iter().all(|t| t.is_ok_and(|t| t < limit));
        if m.is_symlink() {
            continue;
        } else if m.is_dir() {
            freed += sweep(&entry.path(), limit);
            if old {
                // Ne retire qu'un dossier vide.
                let _ = std::fs::remove_dir(entry.path());
            }
        } else if old && std::fs::remove_file(entry.path()).is_ok() {
            freed += m.len();
        }
    }
    freed
}

/// Les applis du catalogue présentes pour ce compte.
pub fn present() -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    let path = w!(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages");
    let mut key = HKEY::default();
    // SAFETY : la taille donnée est celle du tampon, et la clé ouverte est fermée une seule fois.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return found;
        }
        for i in 0.. {
            let (mut b, mut n) = ([0u16; 256], 256);
            if RegEnumKeyExW(key, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            // « Nom_version_architecture__éditeur »
            let full = String::from_utf16_lossy(&b[..n as usize]);
            let name = full.split('_').next().unwrap_or_default();
            found.extend(APPS.iter().filter(|a| a.id.eq_ignore_ascii_case(name)).map(|a| a.id));
        }
        let _ = RegCloseKey(key);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn catalogue_coherent() {
        for (i, a) in ACTIONS.iter().enumerate() {
            assert!(ACTIONS[..i].iter().all(|o| o.id != a.id), "{}", a.id);
            assert!(a.effect.ends_with('.') && (a.risk.is_empty() || a.risk.ends_with('.')), "{}", a.id);
            assert!(a.undo.is_none() || !script(&a.work, true).is_empty(), "{} n'a pas de contraire", a.id);
        }
        assert!(ACTIONS.is_sorted_by_key(|a| [REPAIR, CLEAN, FEATURES].iter().position(|g| *g == a.group)));
        for (i, a) in APPS.iter().enumerate() {
            assert!(APPS[..i].iter().all(|o| o.id != a.id && o.name != a.name), "{}", a.id);
            assert!(crate::apps::valid(a.id) && (a.store.is_empty() || crate::apps::valid(a.store)), "{}", a.id);
        }
        assert!(DNS[1..].iter().all(|d| d.servers.len() == 4 && d.servers.iter().all(|s| s.parse::<std::net::IpAddr>().is_ok())));
        assert_eq!(tool(TOOLS.len()), None);
    }

    /// PowerShell lit chaque script sans en exécuter un seul.
    #[test]
    fn les_scripts_sont_compris_par_powershell() {
        let mut all: Vec<String> = ACTIONS.iter().flat_map(|a| [script(&a.work, false), script(&a.work, true)]).collect();
        all.extend(DNS.iter().map(dns_script));
        all.push(remove(&["A", "B"]));
        let dir = std::env::temp_dir().join(format!("orbit-scripts-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (i, s) in all.iter().enumerate() {
            assert!(!s.contains('"') && !s.contains("  "), "{s}");
            fs::write(dir.join(format!("{i}.txt")), s).unwrap();
        }
        let check = format!(
            "$n=0; foreach($f in (Get-ChildItem -LiteralPath '{}')){{ $e=$null; [void][Management.Automation.Language.Parser]::ParseFile($f.FullName,[ref]$null,[ref]$e); if($e){{ $n++ }} }}; exit $n",
            dir.display()
        );
        let bad = elevated::as_user(&check);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(bad, Outcome::Done(0));
    }

    #[test]
    fn nettoie_sans_suivre_les_liens() {
        let root = std::env::temp_dir().join(format!("orbit-nettoyage-{}", std::process::id()));
        let (temp, kept) = (root.join("Temp"), root.join("garder"));
        fs::create_dir_all(temp.join("sous")).unwrap();
        fs::create_dir_all(&kept).unwrap();
        fs::write(temp.join("a.txt"), "12345").unwrap();
        fs::write(temp.join("sous").join("b.txt"), "123").unwrap();
        fs::write(kept.join("photo.txt"), "important").unwrap();
        let link = temp.join("lien");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([&link, &kept]).output().unwrap();
        assert!(made.status.success());
        assert_eq!(clean(&temp, Duration::from_secs(3600)), Some(0), "rien de vieux d'une heure");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(clean(&temp, Duration::ZERO), Some(8));
        assert!(!temp.join("a.txt").exists() && !temp.join("sous").exists());
        assert!(kept.join("photo.txt").exists(), "un lien n'est jamais suivi");
        assert_eq!(clean(&kept, Duration::ZERO), None, "ce n'est pas un dossier temporaire");
        assert!(kept.join("photo.txt").exists());
        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "Windows Server, chez GitHub, n'a pas tous ces outils"]
    fn les_outils_existent() {
        for path in (0..TOOLS.len()).filter_map(tool) {
            assert!(path.starts_with("shell:") || Path::new(&path).is_file(), "{path}");
        }
    }

    #[test]
    #[ignore = "lit les applis de ce PC, sans rien changer"]
    fn lit_les_applis() {
        println!("{:?}", present());
    }
}
