//! Règles pures : validation, taux, regroupement des périphériques, recherche.
use crate::model::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Temps cumulés d'un cœur, en unités de 100 ns. `total` comprend `idle`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuTimes {
    pub idle: u64,
    pub total: u64,
}

/// Charge totale (0 à 100) et par cœur entre deux relevés. Aucun relevé comparable : `None` et aucun cœur.
pub fn cpu_delta(before: &[CpuTimes], after: &[CpuTimes]) -> (Option<f64>, Vec<f64>) {
    let load = |wait: u64, total: u64| ((1.0 - wait as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
    let (mut idle, mut total) = (0, 0);
    let cores = after
        .iter()
        .enumerate()
        .map(|(i, cpu)| {
            let delta = before.get(i).and_then(|old| Some((cpu.idle.checked_sub(old.idle)?, cpu.total.checked_sub(old.total)?)));
            let Some((wait, all)) = delta.filter(|d| d.1 > 0) else { return 0.0 };
            idle += wait;
            total += all;
            load(wait, all)
        })
        .collect();
    if total > 0 { (Some(load(idle, total)), cores) } else { (None, Vec::new()) }
}

/// `value` si elle est comprise entre 0 et 100, sinon absente. Unité « % ».
pub fn percent(value: Option<f64>, source: &'static str) -> Metric<f64> {
    Metric::new(value.filter(|v| (0.0..=100.0).contains(v)), source).unit("%")
}

/// Débits entre deux relevés des compteurs réseau : `(horodatage ms, cartes)`.
pub fn network_rates(previous: Option<&(i64, Vec<Adapter>)>, current: &(i64, Vec<Adapter>)) -> Vec<NetworkSample> {
    let seconds = previous.map_or(0.0, |p| (current.0 - p.0) as f64 / 1000.0);
    let rate = |delta: Option<u64>| {
        Metric::new(delta.map(|d| d as f64 / seconds), "Compteurs réseau de Windows")
            .unit("o/s")
            .missing(MetricState::TemporarilyUnavailable)
    };
    current
        .1
        .iter()
        .map(|a| {
            let delta = previous
                .filter(|_| seconds > 0.0)
                .and_then(|p| p.1.iter().find(|o| o.id == a.id))
                .and_then(|o| Some((a.received.checked_sub(o.received)?, a.sent.checked_sub(o.sent)?)));
            NetworkSample {
                id: a.id.clone(),
                name: a.name.clone(),
                received: a.received,
                sent: a.sent,
                download: rate(delta.map(|d| d.0)),
                upload: rate(delta.map(|d| d.1)),
            }
        })
        .collect()
}

pub const MAX_DEVICES: usize = 500;
pub const MAX_MONITORS: usize = 50;

/// 24 caractères hexadécimaux en minuscules.
pub fn valid_device_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `device-<id>.png` et rien d'autre : jamais un chemin.
pub fn valid_device_image(name: &str) -> bool {
    name.strip_prefix("device-").and_then(|n| n.strip_suffix(".png")).is_some_and(valid_device_id)
}

/// Refuse les préférences hors limites (intervalle, noms trop longs, ids et noms d'image invalides).
pub fn validate_preferences(p: &Preferences) -> Result<(), &'static str> {
    if ![1000, 3000, 5000, 10000].contains(&p.interval) {
        return Err("Intervalle invalide.");
    }
    if p.devices.len() > MAX_DEVICES {
        return Err("Trop de périphériques enregistrés.");
    }
    for (id, d) in &p.devices {
        if !valid_device_id(id) {
            return Err("Identifiant de périphérique invalide.");
        }
        if d.name.as_ref().is_some_and(|n| n.chars().count() > 100) {
            return Err("Nom trop long : 100 caractères au plus.");
        }
        if d.image.as_ref().is_some_and(|i| !valid_device_image(i)) {
            return Err("Image invalide.");
        }
    }
    for names in [&p.monitor_names, &p.monitor_panels] {
        if names.len() > MAX_MONITORS || names.iter().any(|(k, v)| k.chars().count() > 200 || v.chars().count() > 100) {
            return Err("Noms d’écran invalides.");
        }
    }
    Ok(())
}

/// Délai avant la prochaine mesure ; `None` pendant la veille.
pub fn effective_interval(interval: u32, visible: bool, eco: bool, suspended: bool) -> Option<u32> {
    (!suspended).then_some(if !visible && eco { 60_000 } else { interval })
}

/// Une entrée de la recherche (Ctrl+K).
#[derive(Clone, Debug, PartialEq)]
pub struct SearchItem<T> {
    pub title: String,
    pub description: String,
    pub keywords: String,
    pub action: T,
}

/// Minuscules sans accents.
// shortcut: lettres du français et des langues voisines, à étendre si Orbit est traduit.
pub fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à'..='å' => 'a',
            'ç' => 'c',
            'è'..='ë' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' => 'o',
            'ù'..='ü' => 'u',
            'ý' | 'ÿ' => 'y',
            c => c,
        })
        .collect()
}

/// Entrées qui contiennent tous les mots, les meilleures d'abord ; accents et majuscules ignorés.
pub fn rank_search<T: Clone>(query: &str, items: &[SearchItem<T>]) -> Vec<SearchItem<T>> {
    let query = normalize(query);
    let terms: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u32, &SearchItem<T>)> = items
        .iter()
        .filter_map(|item| {
            let title = normalize(&item.title);
            let rest = normalize(&format!("{} {}", item.description, item.keywords));
            let score = |t: &&str| match () {
                _ if title.starts_with(t) => Some(10),
                _ if title.contains(t) => Some(6),
                _ if rest.contains(t) => Some(2),
                _ => None,
            };
            Some((terms.iter().map(score).sum::<Option<u32>>()?, item))
        })
        .collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, item)| item.clone()).collect()
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|t| t.eq_ignore_ascii_case(prefix))
}

/// Conteneur vide, ou celui que Windows donne à ce qui n'en a pas.
fn no_container(container: &str) -> bool {
    container.is_empty() || container == "00000000-0000-0000-0000-000000000000"
}

/// Nom passe-partout de Windows, qui ne décrit pas l'appareil. `text` en minuscules.
fn generic(text: &str) -> bool {
    any(text, &["hid", "usb input device", "usb composite", "périphérique", "standard", "conforme", "compliant", "generic"])
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// « 2.4 GHz », « 2,4G ». `text` en minuscules.
fn mentions_2_4_ghz(text: &str) -> bool {
    ["2.4", "2,4"].iter().any(|n| {
        text.match_indices(n).any(|(i, _)| {
            let rest = text[i + n.len()..].trim_start();
            rest.starts_with("ghz") || rest.strip_prefix('g').is_some_and(|r| !r.starts_with(is_word))
        })
    })
}

/// `text` en minuscules.
fn mentions_keyboard(text: &str) -> bool {
    any(text, &["keyboard", "clavier", "keyz"])
        || text.split(|c| !is_word(c)).any(|w| w == "kb")
        || text.match_indices("gaming").any(|(i, w)| text[i + w.len()..].trim_start().starts_with("kb"))
}

/// Les 4 chiffres hexadécimaux qui suivent `VID_` puis `PID_` dans un même identifiant.
fn usb_ids(text: &str) -> Option<(String, String)> {
    let hex_after = |text: &str, tag: &str| {
        text.match_indices(tag).find_map(|(i, _)| {
            let start = i + tag.len();
            let hex = text.get(start..start + 4).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            Some((hex.to_string(), start + 4))
        })
    };
    let text = text.to_ascii_uppercase();
    let (vendor, end) = hex_after(&text, "VID_")?;
    Some((vendor, hex_after(&text[end..], "PID_")?.0))
}

/// Un périphérique par conteneur Windows. `Peripheral::id` = 24 premiers caractères du SHA-256 de la clé.
pub fn group_devices(rows: Vec<RawDevice>) -> Vec<Peripheral> {
    let mut groups: Vec<(String, Vec<RawDevice>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for row in rows {
        // Même clé que l'ancienne version (GUID en minuscules, sans accolades) : les préférences par appareil restent valables.
        let container = row.container.trim().trim_matches(['{', '}']).to_lowercase();
        let key = if !no_container(&container) {
            container
        } else if starts_with_ignore_case(&row.instance_id, "HID\\") && starts_with_ignore_case(&row.parent, "USB\\") {
            row.parent.clone()
        } else {
            row.instance_id.clone()
        };
        let i = *index.entry(key.clone()).or_insert(groups.len());
        if i == groups.len() {
            groups.push((key, Vec::new()));
        }
        groups[i].1.push(row);
    }
    groups.into_iter().filter_map(|(key, group)| peripheral(&key, &group)).collect()
}

fn peripheral(key: &str, group: &[RawDevice]) -> Option<Peripheral> {
    let score = |r: &RawDevice| {
        let useful = |text: &str, points| if generic(&text.to_lowercase()) { 0 } else { points };
        useful(&r.name, 20) + useful(&r.manufacturer, 5) + i32::from(r.class_name != "USB")
    };
    // `max_by_key` rend le dernier ex æquo ; à l'envers, c'est le premier qui gagne.
    let best = group.iter().rev().max_by_key(|r| score(r))?;
    let name = best.name.to_lowercase();
    let names = group.iter().map(|r| r.name.to_lowercase()).collect::<Vec<_>>().join(" ");
    let all = group
        .iter()
        .map(|r| format!("{} {} {} {}", r.name, r.class_name, r.instance_id, r.parent).to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let receiver = any(&names, &["receiver", "récepteur", "dongle"]);
    let mouse = group.iter().any(|r| r.class_name == "Mouse");
    let keyboard = group.iter().any(|r| r.class_name == "Keyboard");
    let category = if any(&name, &["headset", "casque"]) {
        Category::Headset
    } else if any(&name, &["gamepad", "controller", "manette"]) {
        Category::Controller
    } else if any(&name, &["mouse", "souris"]) && !generic(&name) {
        Category::Mouse
    } else if mentions_keyboard(&name) && !generic(&name) {
        Category::Keyboard
    } else if mouse && !keyboard {
        Category::Mouse
    } else if keyboard && !mouse {
        Category::Keyboard
    } else if any(&all, &["audioendpoint", "media"]) {
        Category::Audio
    } else if receiver {
        Category::Receiver
    } else {
        Category::Other
    };
    // Windows range tout ce qui est soudé dans un seul groupe, contrôleurs USB compris : l'appareil retenu décide.
    let link = format!("{} {}", best.instance_id, best.parent).to_lowercase();
    let connection = if any(&all, &["bthenum", "bthle"]) {
        Connection::Bluetooth
    } else if mentions_2_4_ghz(&names) {
        Connection::Wireless24
    } else if receiver {
        Connection::WirelessReceiver
    } else if any(&link, &["hdaudio\\func_01&ven_1002", "hdaudio\\func_01&ven_10de"]) {
        Connection::Display
    } else if link.contains("hdaudio\\") {
        Connection::Internal
    } else if all.contains("usb\\") {
        Connection::Usb
    } else if group.iter().all(|r| starts_with_ignore_case(&r.instance_id, "ROOT\\") || starts_with_ignore_case(&r.parent, "ROOT\\")) {
        Connection::Virtual
    } else {
        Connection::Unknown
    };
    let charged = group.iter().find(|r| r.battery.is_some_and(|b| (0.0..=100.0).contains(&b)));
    let source = charged.and_then(|r| r.battery_source).unwrap_or("Propriété de périphérique Windows");
    let mut battery = percent(charged.and_then(|r| r.battery), source);
    let failed = |states: &[MetricState]| group.iter().filter_map(|r| r.battery_state).find(|s| states.contains(s));
    if let Some(state) =
        failed(&[MetricState::PermissionRequired]).or_else(|| failed(&[MetricState::TemporarilyUnavailable, MetricState::Error]))
    {
        battery = battery.missing(state);
    }
    let ids = group.iter().find_map(|r| usb_ids(&r.instance_id).or_else(|| usb_ids(&r.parent)));
    let mut identification = "Nom déclaré par Windows ou par l’appareil ; modèle commercial non certifié.".to_string();
    if connection == Connection::Usb {
        identification.push_str(" Le bus USB ne distingue pas ici le câble d’un récepteur.");
    }
    let mut id = format!("{:x}", Sha256::digest(key));
    id.truncate(24);
    Some(Peripheral {
        id,
        name: if best.name.is_empty() { "Périphérique".into() } else { best.name.clone() },
        manufacturer: best.manufacturer.clone(),
        category,
        connection,
        presence: if receiver { Presence::ReceiverPresent } else { Presence::Connected },
        battery,
        last_seen: now(),
        vendor_id: ids.as_ref().map(|i| i.0.clone()),
        product_id: ids.map(|i| i.1),
        instance_ids: group.iter().map(|r| r.instance_id.clone()).collect(),
        interfaces: group.len(),
        identification,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(idle: u64, total: u64) -> [CpuTimes; 1] {
        [CpuTimes { idle, total }]
    }

    #[test]
    fn cpu_vraie_difference_zero_reel_et_releve_absent() {
        assert_eq!(cpu_delta(&cpu(100, 100), &cpu(150, 200)), (Some(50.0), vec![50.0]));
        assert_eq!(cpu_delta(&cpu(100, 100), &cpu(200, 200)), (Some(0.0), vec![0.0]));
        assert_eq!(cpu_delta(&cpu(100, 100), &cpu(100, 100)), (None, vec![]));
        assert_eq!(cpu_delta(&cpu(100, 100), &cpu(0, 0)), (None, vec![]));
        assert_eq!(cpu_delta(&[], &cpu(10, 20)), (None, vec![]));
        let two = [CpuTimes { idle: 0, total: 0 }; 2];
        let after = [CpuTimes { idle: 0, total: 100 }, CpuTimes { idle: 100, total: 100 }];
        assert_eq!(cpu_delta(&two, &after), (Some(50.0), vec![100.0, 0.0]));
    }

    #[test]
    fn batterie_absente_differente_de_batterie_vide() {
        assert_eq!((percent(None, "t").value, percent(None, "t").state), (None, MetricState::Unsupported));
        assert_eq!((percent(Some(0.0), "t").value, percent(Some(0.0), "t").state), (Some(0.0), MetricState::Available));
        for v in [-1.0, 101.0, f64::NAN, f64::INFINITY] {
            assert_eq!(percent(Some(v), "t").value, None);
        }
    }

    #[test]
    fn reseau_intervalle_reel_changement_de_carte_et_remise_a_zero() {
        let eth = |id: &str, received, sent| vec![Adapter { id: id.into(), name: "Ethernet".into(), received, sent, ..Default::default() }];
        let previous = (1000, eth("eth", 100, 50));
        let sample = network_rates(Some(&previous), &(3000, eth("eth", 2100, 250)));
        assert_eq!((sample[0].download.value, sample[0].upload.value), (Some(1000.0), Some(100.0)));
        let missing = [
            network_rates(None, &(3000, eth("eth", 2100, 250))),
            network_rates(Some(&previous), &(3000, eth("new", 2100, 250))),
            network_rates(Some(&previous), &(3000, eth("eth", 1, 250))),
            network_rates(Some(&previous), &(1000, eth("eth", 2100, 250))),
        ];
        for s in missing {
            assert_eq!((s[0].download.value, s[0].upload.value), (None, None));
            assert_eq!(s[0].download.state, MetricState::TemporarilyUnavailable);
        }
    }

    fn row() -> RawDevice {
        RawDevice {
            instance_id: "HID\\VID_1234&PID_5678\\A".into(),
            container: "11111111-1111-1111-1111-111111111111".into(),
            name: "Souris HID".into(),
            manufacturer: "Déclaré".into(),
            class_name: "Mouse".into(),
            ..Default::default()
        }
    }
    fn named(name: &str) -> RawDevice {
        RawDevice { name: name.into(), ..row() }
    }

    #[test]
    fn interfaces_regroupees_par_conteneur() {
        let grouped = group_devices(vec![
            row(),
            RawDevice { instance_id: "HID\\VID_1234&PID_5678&COL02\\A".into(), class_name: "HIDClass".into(), ..row() },
            RawDevice {
                instance_id: "HID\\VID_1234&PID_5678\\B".into(),
                container: "22222222-2222-2222-2222-222222222222".into(),
                ..row()
            },
        ]);
        assert_eq!(grouped.len(), 2);
        assert_eq!((grouped[0].interfaces, grouped[0].battery.value), (2, None));
        assert_eq!((grouped[0].vendor_id.as_deref(), grouped[0].product_id.as_deref()), (Some("1234"), Some("5678")));
    }

    #[test]
    fn id_identique_a_l_ancienne_version() {
        // SHA-256 de « 11111111-1111-1111-1111-111111111111 », calculé avec sha256sum.
        let id = &group_devices(vec![row()])[0].id;
        assert_eq!(id, "bafde89c041e1756082b933a");
        assert!(valid_device_id(id));
        let braces = RawDevice { container: "{ABCDEF11-1111-1111-1111-111111111111}".into(), ..row() };
        let bare = RawDevice { container: "abcdef11-1111-1111-1111-111111111111".into(), ..row() };
        assert_eq!(group_devices(vec![braces, bare]).len(), 1);
    }

    #[test]
    fn sans_conteneur_aucune_invention() {
        let usb = |i: &str| RawDevice {
            container: String::new(),
            instance_id: format!("USB\\VID_1234&PID_0001\\{i}"),
            ..named("USB receiver")
        };
        let grouped = group_devices(vec![usb("A"), usb("B")]);
        assert_eq!(grouped.len(), 2);
        assert_eq!((grouped[0].connection, grouped[0].presence), (Connection::WirelessReceiver, Presence::ReceiverPresent));
        assert_eq!((grouped[0].name.as_str(), grouped[0].battery.value), ("USB receiver", None));
        // Sans conteneur, une interface HID rejoint son parent USB.
        let zero = "00000000-0000-0000-0000-000000000000".to_string();
        let hid = |i: &str| RawDevice { container: zero.clone(), instance_id: format!("hid\\{i}"), parent: "USB\\P".into(), ..row() };
        assert_eq!(group_devices(vec![hid("1"), hid("2")]).len(), 1);
        assert!(group_devices(vec![]).is_empty());
    }

    #[test]
    fn categories_et_connexions() {
        let one = |r: RawDevice| group_devices(vec![r]).remove(0);
        assert_eq!(one(RawDevice { instance_id: "BTHLEDEVICE\\TEST".into(), ..row() }).connection, Connection::Bluetooth);
        let both = |name: &str| {
            let keyboard = RawDevice { class_name: "Keyboard".into(), instance_id: "HID\\SECOND".into(), ..named(name) };
            group_devices(vec![named(name), keyboard])[0].category
        };
        assert_eq!(both("Pulsar Mouse IR update"), Category::Mouse);
        assert_eq!(both("Gaming KB"), Category::Keyboard);
        assert_eq!(both("KB_test"), Category::Other);
        assert_eq!(one(named("Casque Bluetooth")).category, Category::Headset);
        assert_eq!(one(named("Clé 2,4 GHz")).connection, Connection::Wireless24);
        let sound = |parent: &str| RawDevice { class_name: "AudioEndpoint".into(), instance_id: "SWD\\MMDEVAPI\\X".into(), parent: parent.into(), ..row() };
        assert_eq!(one(sound("HDAUDIO\\FUNC_01&VEN_1002&DEV_AA01")).connection, Connection::Display);
        assert_eq!(one(sound("HDAUDIO\\FUNC_01&VEN_10EC&DEV_0897")).connection, Connection::Internal);
        assert_eq!(one(sound("ROOT\\STEAMSTREAMINGSPEAKERS")).connection, Connection::Virtual);
        assert_eq!(one(sound("USB\\VID_1234&PID_5678")).connection, Connection::Usb);
        assert_eq!(one(named("Clé 2.4G")).connection, Connection::Wireless24);
        assert_eq!(one(named("Version 2.4 gold")).connection, Connection::Unknown);
        assert_eq!(one(named("")).name, "Périphérique");
    }

    #[test]
    fn batterie_du_groupe_et_raison_de_son_absence() {
        let state = |s| RawDevice { battery_state: Some(s), ..row() };
        let refused = group_devices(vec![state(MetricState::Error), state(MetricState::PermissionRequired)]).remove(0);
        assert_eq!((refused.battery.value, refused.battery.state), (None, MetricState::PermissionRequired));
        let charged = RawDevice { battery: Some(0.0), battery_source: Some("GATT"), ..row() };
        let b = group_devices(vec![state(MetricState::Error), charged]).remove(0).battery;
        assert_eq!((b.value, b.state, b.source.as_ref()), (Some(0.0), MetricState::Available, "GATT"));
        assert_eq!(group_devices(vec![RawDevice { battery: Some(255.0), ..row() }])[0].battery.value, None);
    }

    #[test]
    fn preferences_bornees() {
        assert!(validate_preferences(&Preferences { interval: 1000, ..Default::default() }).is_ok());
        assert!(validate_preferences(&Preferences { interval: 0, ..Default::default() }).is_err());
        let device = |id: &str, d: DevicePreference| Preferences { devices: [(id.to_string(), d)].into(), ..Default::default() };
        let id = "a".repeat(24);
        let image = |i: &str| DevicePreference { image: Some(i.into()), ..Default::default() };
        let name = |n: usize| DevicePreference { name: Some("é".repeat(n)), ..Default::default() };
        assert!(validate_preferences(&device("bad", name(3))).is_err());
        assert!(validate_preferences(&device(&id, name(100))).is_ok());
        assert!(validate_preferences(&device(&id, name(101))).is_err());
        assert!(validate_preferences(&device(&id, image(&format!("device-{id}.png")))).is_ok());
        for bad in ["../../secret", "C:\\x.png", "avatar.png", "device-..\\..\\aaaaaaaaaaaaaaaaaaa.png", ""] {
            assert!(validate_preferences(&device(&id, image(bad))).is_err(), "{bad}");
        }
        let monitors = Preferences { monitor_names: (0..51).map(|i| (i.to_string(), String::new())).collect(), ..Default::default() };
        assert!(validate_preferences(&monitors).is_err());
    }

    #[test]
    fn economie_en_arriere_plan_et_en_veille() {
        assert_eq!(effective_interval(1000, true, true, false), Some(1000));
        assert_eq!(effective_interval(1000, false, true, false), Some(60_000));
        assert_eq!(effective_interval(3000, false, false, false), Some(3000));
        assert_eq!(effective_interval(1000, true, true, true), None);
    }

    #[test]
    fn recherche_accents_et_pertinence() {
        let item = |action, title: &str, description: &str, keywords: &str| SearchItem {
            title: title.into(),
            description: description.into(),
            keywords: keywords.into(),
            action,
        };
        let data = [item(1, "Écrans", "Page", "moniteur"), item(2, "Carte RTX réelle", "GPU", "écran")];
        let ids = |q: &str| rank_search(q, &data).iter().map(|i| i.action).collect::<Vec<_>>();
        assert_eq!(ids("ecran"), [1, 2]);
        assert_eq!(ids("ÉCRAN"), [1, 2]);
        assert_eq!(ids("e\u{301}cran rtx"), [2]);
        assert_eq!(ids("RTX"), [2]);
        assert_eq!(ids("  "), [1, 2]);
        assert!(ids("inconnu").is_empty());
        // Un mot absent exclut l'entrée, même après beaucoup de mots trouvés.
        assert!(ids(&format!("{}inconnu", "carte ".repeat(12))).is_empty());
    }
}
