//! Réglages Windows de la page Optimisation : des valeurs du registre, connues d'avance, qu'on sait toutes remettre.
mod catalog;

use crate::elevated::{self, Outcome};
use crate::storage::Store;
pub use catalog::{ALL, GROUPS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::HSTRING;

pub struct Tweak {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub effect: &'static str,
    pub risk: &'static str,
    /// Fait partie des réglages conseillés à presque tous.
    pub advised: bool,
    values: &'static [Value],
    /// Commandes pour activer et désactiver ; `values` ne sert alors qu'à connaître l'état.
    script: Option<(&'static str, &'static str)>,
}

impl Tweak {
    /// Windows demandera l'accord administrateur.
    pub fn admin(&self) -> bool {
        self.script.is_some() || self.values.iter().any(Value::admin)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Root {
    User,
    Machine,
    /// L'écran de connexion (`HKU\.DEFAULT`).
    Logon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Data {
    N(u32),
    S(&'static str),
    /// La valeur n'existe pas.
    Gone,
}

struct Value {
    root: Root,
    key: &'static str,
    name: &'static str,
    on: Data,
    off: Data,
    /// Sans cette valeur, Windows fait déjà comme si le réglage était activé.
    absent_on: bool,
}

impl Value {
    /// Écrire ici demande l'accord administrateur : dans le compte, Windows protège aussi les « Policies ».
    fn admin(&self) -> bool {
        self.root != Root::User || self.key.to_ascii_lowercase().contains(r"\policies\")
    }
}

/// Une valeur lue, ou notée avant un changement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Raw {
    N(u32),
    S(String),
}

impl Data {
    fn raw(self) -> Option<Raw> {
        match self {
            Data::N(n) => Some(Raw::N(n)),
            Data::S(s) => Some(Raw::S(s.into())),
            Data::Gone => None,
        }
    }
}

/// Ce qu'il y avait avant Orbit, réglage par réglage ; `None` : la valeur n'existait pas.
pub type Saved = BTreeMap<String, Vec<Option<Raw>>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub on: bool,
    /// Activé par Orbit, même en partie : il sait remettre l'état d'avant.
    pub ours: bool,
}
/// Un réglage absent d'ici n'existe pas sur ce PC, ou n'a pas pu être lu.
pub type States = BTreeMap<&'static str, State>;

const UNREADABLE: &str = "Windows n’a pas laissé lire ces réglages.";
const REFUSED: &str = "Accord administrateur refusé : rien n’a changé.";
const UNWRITTEN: &str = "Windows a refusé un des réglages.";

fn handle(root: Root) -> (HKEY, &'static str) {
    match root {
        Root::User => (HKEY_CURRENT_USER, ""),
        Root::Machine => (HKEY_LOCAL_MACHINE, ""),
        Root::Logon => (HKEY_USERS, r".DEFAULT\"),
    }
}

fn read(v: &Value) -> Result<Option<Raw>, &'static str> {
    let (root, prefix) = handle(v.root);
    let (key, name) = (HSTRING::from(format!("{prefix}{}", v.key)), HSTRING::from(v.name));
    let (mut b, mut size, mut kind) = ([0u16; 512], 1024u32, REG_NONE);
    // SAFETY : la taille donnée est celle du tampon, en octets ; Windows ajoute le zéro final aux textes.
    let r = unsafe {
        let out = Some(b.as_mut_ptr().cast());
        RegGetValueW(root, &key, &name, RRF_RT_REG_DWORD | RRF_RT_REG_SZ, Some(&mut kind), out, Some(&mut size))
    };
    match r {
        ERROR_SUCCESS if kind == REG_DWORD => Ok(Some(Raw::N(b[0] as u32 | (b[1] as u32) << 16))),
        ERROR_SUCCESS => Ok(Some(Raw::S(crate::native::wide(&b)))),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        _ => Err(UNREADABLE),
    }
}

/// Écrit une valeur du compte, ou la retire.
fn write(v: &Value, to: &Option<Raw>) -> bool {
    let (key, name) = (HSTRING::from(v.key), HSTRING::from(v.name));
    let gone = |r| matches!(r, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND);
    // SAFETY : textes terminés par zéro, et chaque taille est celle de la donnée passée.
    unsafe {
        match to {
            Some(Raw::N(n)) => {
                RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_DWORD.0, Some((&raw const *n).cast()), 4) == ERROR_SUCCESS
            }
            Some(Raw::S(s)) => {
                let s: Vec<u16> = s.encode_utf16().chain([0]).collect();
                let size = size_of_val(&s[..]) as u32;
                RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(s.as_ptr().cast()), size) == ERROR_SUCCESS
            }
            // Valeur par défaut d'une clé : c'est l'existence de la clé qui compte, et elle n'existait pas.
            None if v.name.is_empty() => gone(RegDeleteTreeW(HKEY_CURRENT_USER, &key)),
            None => gone(RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name)),
        }
    }
}

/// Un service que ce PC n'a pas : ne rien créer pour lui.
fn missing_service(v: &Value) -> bool {
    let service = v.root == Root::Machine && v.key.contains(r"\Services\") && v.name == "Start";
    service && read(v) == Ok(None)
}

/// Les valeurs qui comptent sur ce PC. Aucune : le réglage n'a pas de sens ici.
fn values(t: &'static Tweak) -> Vec<&'static Value> {
    t.values.iter().filter(|v| !missing_service(v)).collect()
}

fn current(values: &[&'static Value]) -> Result<Vec<Option<Raw>>, &'static str> {
    values.iter().map(|v| read(v)).collect()
}

fn is_on(values: &[&Value], now: &[Option<Raw>]) -> bool {
    values.iter().zip(now).all(|(v, n)| if n.is_none() { v.absent_on || v.on == Data::Gone } else { *n == v.on.raw() })
}

type Change = (&'static Value, Option<Raw>);

/// L'état noté pour `t`, tant que le PC est encore dans ce qu'Orbit y a mis, même en partie.
fn noted<'a>(t: &Tweak, values: &[&Value], now: &[Option<Raw>], saved: &'a Saved) -> Option<&'a Vec<Option<Raw>>> {
    let before = saved.get(t.id).filter(|b| b.len() == values.len() && *b != now)?;
    let ours = values.iter().zip(before).zip(now).all(|((v, b), n)| n == b || *n == v.on.raw());
    ours.then_some(before)
}

/// Ce qu'il faut écrire pour passer `t` à `on`. Avant d'activer, note l'état actuel dans `saved`.
fn plan(t: &Tweak, values: &[&'static Value], on: bool, now: Vec<Option<Raw>>, saved: &mut Saved) -> Vec<Change> {
    let before = noted(t, values, &now, saved).cloned();
    // Un réglage arrêté en route se finit, ou s'annule.
    if is_on(values, &now) == on && (on || before.is_none()) {
        return Vec::new();
    }
    let to: Vec<Option<Raw>> = if on {
        saved.insert(t.id.into(), before.unwrap_or_else(|| now.clone()));
        values.iter().map(|v| v.on.raw()).collect()
    } else {
        // Le fichier n'est pas protégé : un texte inattendu n'atteint jamais une commande administrateur.
        let safe = |(v, b): (&&Value, &Option<Raw>)| !v.admin() || b.as_ref().is_none_or(plain);
        let before = before.filter(|b| !is_on(values, b) && values.iter().zip(b).all(safe));
        before.unwrap_or_else(|| values.iter().map(|v| v.off.raw()).collect())
    };
    values.iter().copied().zip(to).zip(now).filter(|((_, to), now)| to != now).map(|(change, _)| change).collect()
}

fn plain(r: &Raw) -> bool {
    matches!(r, Raw::N(_)) || matches!(r, Raw::S(s) if s.chars().all(|c| c.is_ascii_alphanumeric() || " .:;_-".contains(c)))
}

/// Applique ces changements (aucun : lit seulement), puis rend l'état réel et ce qui a manqué.
pub fn apply(store: &Store, changes: &[(&'static str, bool)]) -> (States, Option<&'static str>) {
    let mut saved = store.load_tweaks();
    let error = change(store, changes, &mut saved).err();
    let states = ALL.iter().filter_map(|t| {
        let values = values(t);
        let now = current(&values).ok()?;
        (!values.is_empty()).then(|| (t.id, State { on: is_on(&values, &now), ours: noted(t, &values, &now, &saved).is_some() }))
    });
    (states.collect(), error)
}

fn change(store: &Store, changes: &[(&'static str, bool)], saved: &mut Saved) -> Result<(), &'static str> {
    if changes.is_empty() {
        return Ok(());
    }
    let (mut user, mut lines) = (Vec::new(), Vec::new());
    let account = elevated::account().ok_or(UNWRITTEN)?;
    for (id, on) in changes {
        let t = ALL.iter().find(|t| t.id == *id).ok_or(UNWRITTEN)?;
        let values = values(t);
        let todo = plan(t, &values, *on, current(&values)?, saved);
        match t.script {
            Some((enable, disable)) if !todo.is_empty() => lines.push(if *on { enable } else { disable }.to_string()),
            Some(_) => {}
            None => {
                let (machine, mine): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(v, _)| v.admin());
                user.extend(mine);
                lines.extend(machine.iter().map(|c| line(c, &account)));
            }
        }
    }
    // L'état d'avant est sur le disque avant la première écriture.
    store.save_tweaks(saved).map_err(|_| "L’état actuel n’a pas pu être noté : rien n’a changé.")?;
    // Tout en une fois, pour une seule demande d'accord, et avant le reste : un refus ne laisse rien à moitié.
    let done = if lines.is_empty() { Outcome::Done(0) } else { elevated::as_admin(&script(&lines)) };
    if done == Outcome::Refused {
        return Err(REFUSED);
    }
    let written = user.iter().fold(done == Outcome::Done(0), |ok, (v, to)| write(v, to) && ok);
    if !written {
        return Err(UNWRITTEN);
    }
    for (id, _) in changes.iter().filter(|(_, on)| !on) {
        saved.remove(*id);
    }
    let _ = store.save_tweaks(saved);
    Ok(())
}

/// Un refus n'arrête pas les réglages suivants, mais il est signalé à la fin.
fn script(lines: &[String]) -> String {
    let start = r"$e=0; $r=[Environment]::SystemDirectory+'\reg.exe'; function k{ & $r @args >$null 2>&1; if($LASTEXITCODE){$script:e=1} }";
    format!("{start}; {}; exit $e", lines.join("; "))
}

fn line((v, to): &Change, account: &str) -> String {
    let root = match v.root {
        Root::User => format!(r"HKU\{account}"),
        Root::Machine => "HKLM".into(),
        Root::Logon => r"HKU\.DEFAULT".into(),
    };
    let place = format!(r"'{root}\{}' /v {}", v.key, v.name);
    match to {
        Some(Raw::N(n)) => format!("k add {place} /t REG_DWORD /d {n} /f"),
        Some(Raw::S(s)) => format!("k add {place} /t REG_SZ /d '{s}' /f"),
        None => format!("k delete {place} /f"),
    }
}

/// Windows ignore sans le dire une demande faite moins de 24 h après la précédente : on compare les numéros.
const RESTORE: &str = "$ErrorActionPreference='Stop'; try { \
    $a = (Get-ComputerRestorePoint | Select-Object -Last 1).SequenceNumber; \
    if (-not $a) { Enable-ComputerRestore -Drive $Env:SystemDrive }; \
    Checkpoint-Computer -Description 'Orbit' -RestorePointType MODIFY_SETTINGS; \
    $b = (Get-ComputerRestorePoint | Select-Object -Last 1).SequenceNumber; \
    if ($a -eq $b) { exit 2 } else { exit 0 } } catch { exit 1 }";

/// Crée un point de restauration et rend le message à montrer.
pub fn restore_point() -> &'static str {
    match elevated::as_admin(RESTORE) {
        Outcome::Done(0) => "Point de restauration créé.",
        Outcome::Done(2) => "Windows n’en crée qu’un par 24 heures : le dernier est encore récent.",
        Outcome::Done(_) => "Point de restauration refusé. La protection du système est peut-être désactivée.",
        Outcome::Refused => "Accord administrateur refusé : aucun point de restauration créé.",
    }
}

#[cfg(test)]
mod tests {
    use super::Data::{Gone, N, S};
    use super::*;

    fn tweak(id: &str) -> (&'static Tweak, Vec<&'static Value>) {
        let t = ALL.iter().find(|t| t.id == id).unwrap();
        (t, t.values.iter().collect())
    }
    fn to(p: &[Change]) -> Vec<Option<Raw>> {
        p.iter().map(|x| x.1.clone()).collect()
    }
    const fn value(key: &'static str, name: &'static str) -> Value {
        Value { root: Root::User, key, name, on: N(1), off: Gone, absent_on: false }
    }
    fn n(n: u32) -> Option<Raw> {
        Some(Raw::N(n))
    }

    #[test]
    fn annuler_remet_exactement_l_etat_d_avant() {
        let ((t, v), mut saved) = (tweak("game-capture"), Saved::new());
        // Une valeur absente, l'autre déjà bonne : seule la première change, puis elle est retirée.
        assert_eq!(to(&plan(t, &v, true, vec![None, n(0)], &mut saved)), [n(0)]);
        assert_eq!(to(&plan(t, &v, false, vec![n(0), n(0)], &mut saved)), [None]);
        // Déjà actif avant Orbit : rien à noter, et l'arrêt met la valeur de Windows.
        saved.clear();
        assert!(plan(t, &v, true, vec![n(0), n(0)], &mut saved).is_empty() && saved.is_empty());
        assert_eq!(to(&plan(t, &v, false, vec![n(0), n(0)], &mut saved)), [n(1), n(1)]);
        // Un fichier abîmé ne fait pas écrire n'importe quoi.
        saved.insert(t.id.into(), vec![n(7)]);
        assert_eq!(to(&plan(t, &v, false, vec![n(0), n(0)], &mut saved)), [n(1), n(1)]);
    }

    #[test]
    fn un_changement_arrete_en_route_garde_l_etat_d_avant() {
        let ((t, v), mut saved) = (tweak("game-capture"), Saved::new());
        saved.insert(t.id.into(), vec![n(5), None]);
        // La première valeur seulement a été écrite : recommencer ne note pas cet état bancal.
        let half = || vec![n(0), None];
        assert!(noted(t, &v, &half(), &saved).is_some());
        assert_eq!(to(&plan(t, &v, false, half(), &mut saved)), [n(5)]);
        assert_eq!(to(&plan(t, &v, true, half(), &mut saved)), [n(0)]);
        assert_eq!(saved[t.id], [n(5), None]);
        // Changé ailleurs depuis : ce n'est plus à Orbit.
        assert!(noted(t, &v, &[n(9), None], &saved).is_none());
        assert!(plan(t, &v, false, vec![n(9), None], &mut saved).is_empty());
    }

    #[test]
    fn les_cles_protegees_passent_par_l_accord() {
        let admin = |id: &str| tweak(id).0.admin();
        assert!(admin("bing") && admin("settings-home") && admin("copilot") && admin("num-lock") && admin("hibernation"));
        assert!(!admin("dark") && !admin("game-capture"));
    }

    #[test]
    fn un_texte_piege_n_atteint_pas_la_commande_administrateur() {
        let ((t, v), mut saved) = (tweak("fast-kill"), Saved::new());
        let now = || vec![Some(Raw::S("2000".into()))];
        saved.insert(t.id.into(), vec![Some(Raw::S("1'; calc; '".into()))]);
        assert_eq!(to(&plan(t, &v, false, now(), &mut saved)), [Some(Raw::S("5000".into()))]);
        saved.insert(t.id.into(), vec![Some(Raw::S("7000".into()))]);
        assert_eq!(to(&plan(t, &v, false, now(), &mut saved)), [Some(Raw::S("7000".into()))]);
    }

    #[test]
    fn une_valeur_absente_suit_windows() {
        let on = |id| is_on(&tweak(id).1, &vec![None; tweak(id).1.len()]);
        assert!(on("game-mode") && ALL.iter().filter(|t| on(t.id)).count() == 1);
    }

    #[test]
    fn catalogue_coherent() {
        let mut seen = std::collections::BTreeMap::new();
        for (i, t) in ALL.iter().enumerate() {
            assert!(ALL[..i].iter().all(|o| o.id != t.id) && !t.values.is_empty(), "{}", t.id);
            assert!(GROUPS.contains(&t.group) && !t.effect.is_empty() && t.risk.ends_with('.'), "{}", t.id);
            for v in t.values {
                assert!(v.on != v.off && v.on != Gone, "{}", v.name);
                assert!(!v.name.contains([' ', '"', '\'']) && !v.key.contains(['"', '\'']), "{}", v.name);
                assert!([v.on, v.off].iter().all(|d| !matches!(d, S(s) if !plain(&Raw::S((*s).into())))), "{}", v.name);
                // Une valeur vide par défaut n'est gérée que dans le compte.
                assert!(!v.name.is_empty() || v.root == Root::User, "{}", v.key);
                // Deux réglages sur la même valeur s'annuleraient l'un l'autre. Les trois d'IPv6 s'excluent exprès.
                let other = seen.insert((v.root as u8, v.key.to_lowercase(), v.name), t.id);
                assert!(other.is_none() || v.name == "DisabledComponents", "{} : {} et {other:?}", v.name, t.id);
            }
        }
        // Rangés par groupe, dans l'ordre annoncé.
        let mut order: Vec<_> = ALL.iter().map(|t| t.group).collect();
        order.dedup();
        assert_eq!(order, GROUPS);
        assert!(ALL.iter().any(|t| t.advised) && ALL.iter().all(|t| !t.advised || t.group != GROUPS[10]));
    }

    #[test]
    fn ecrit_et_retire_dans_le_registre() {
        // Jamais un vrai réglage : une clé jetée à la fin.
        let key: &'static str = format!(r"Software\Orbit essai réglages {}", std::process::id()).leak();
        let v = value(key, "Essai");
        assert_eq!(read(&v), Ok(None));
        assert!(write(&v, &None), "retirer une valeur absente n'est pas une erreur");
        for x in [n(u32::MAX), Some(Raw::S("été".into())), None] {
            assert!(write(&v, &x));
            assert_eq!(read(&v), Ok(x));
        }
        // La valeur par défaut d'une clé : l'annulation retire la clé entière.
        let sub = value(format!(r"{key}\sous").leak(), "");
        assert!(write(&sub, &Some(Raw::S(String::new()))));
        assert_eq!(read(&sub), Ok(Some(Raw::S(String::new()))));
        assert!(write(&sub, &None));
        // SAFETY : la clé créée par ce test, rien d'autre.
        let left = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(sub.key)) };
        assert_eq!(left, ERROR_FILE_NOT_FOUND);
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }

    /// Le vrai script passe par PowerShell et reg, mais sur une clé du compte et sans droits administrateur.
    #[test]
    fn le_script_administrateur_est_compris_par_windows() {
        let key: &'static str = format!(r"Software\Orbit essai script {}", std::process::id()).leak();
        let v = ["A", "B", "C"].map(|name| &*Box::leak(Box::new(value(key, name))));
        assert!(write(v[1], &n(3)));
        let run = |changes: &[Change]| {
            let lines: Vec<_> = changes.iter().map(|c| line(c, &elevated::account().unwrap())).collect();
            elevated::as_user(&script(&lines))
        };
        let text = || Some(Raw::S("hide:home".into()));
        assert_eq!(run(&[(v[0], n(u32::MAX)), (v[1], None), (v[2], text())]), Outcome::Done(0));
        assert_eq!(v.map(read), [Ok(n(u32::MAX)), Ok(None), Ok(text())]);
        assert_eq!(run(&[(v[1], None), (v[2], n(4))]), Outcome::Done(1), "un refus est signalé");
        assert_eq!(read(v[2]), Ok(n(4)), "sans arrêter la suite");
        // SAFETY : la clé créée par ce test, rien d'autre.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }

    #[test]
    fn tout_tient_dans_une_commande() {
        let lines: Vec<_> = ALL.iter().flat_map(|t| t.values).map(|v| line(&(v, v.on.raw()), &"S".repeat(50))).collect();
        assert!(script(&lines).len() < 30_000, "{}", script(&lines).len());
    }

    #[test]
    #[ignore = "lit les réglages de ce PC, sans rien changer"]
    fn lit_ce_pc() {
        let dir = std::env::temp_dir().join(format!("orbit-reglages-{}", std::process::id()));
        let (states, error) = apply(&Store::new(dir), &[]);
        assert!(error.is_none());
        for t in ALL {
            println!("{:<18} {:?}", t.id, states.get(t.id).map(|s| s.on));
        }
    }
}
