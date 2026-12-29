//! Les fichiers d'Orbit dans `%APPDATA%\Orbit Rust`. Écriture dans un fichier temporaire puis renommage.
use crate::diagnostics::lab::LabSession;
use crate::logic::{MAX_DEVICES, MAX_MONITORS, valid_device_id, valid_device_image, validate_preferences};
use crate::model::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

const PREFERENCES: &str = "preferences.json";
const WINDOW: &str = "window.json";
const LAB: &str = "performance-lab.json";
const HISTORY: &str = "metrics-history.json";
const FOCUS: &str = "focus-history.json";
const TWEAKS: &str = "windows-tweaks.json";
const LOG: &str = "diagnostics.log";
const AVATAR: &str = "avatar.png";

/// Au-dessus du plus gros fichier qu'Orbit peut écrire (12 sessions pleines) : au-delà, ce n'est pas le sien.
const MAX_JSON: u64 = 32 << 20;
const MAX_LOG: u64 = 256 << 10;
const MAX_IMAGE: u64 = 10 << 20;
const HOUR: i64 = 3_600_000;
const MAX_SAMPLES: usize = 1200;
const MAX_SESSIONS: usize = 12;
const MAX_POINTS: usize = 3600;

pub struct Store {
    pub dir: PathBuf,
}

/// Position et taille de la fenêtre, en points.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

/// `%APPDATA%\Orbit Rust`
pub fn default_dir() -> PathBuf {
    std::env::var_os("APPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("Orbit Rust")
}

/// Le contenu du fichier s'il ne dépasse pas `limit` octets. La taille est comptée en lisant, pas crue sur parole.
fn read_bounded(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut data = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    Ok((data.len() as u64 <= limit).then_some(data))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = with_suffix(path, ".tmp");
    // `sync_all` avant de renommer : une coupure de courant laisse l'ancien fichier ou le nouveau, jamais un fichier vide.
    let done = File::create(&tmp).and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all())).and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Garde ce qui est bon dans un fichier de préférences, champ par champ.
fn tolerant_preferences(input: &Map<String, Value>) -> Preferences {
    let ok = |v: Value| serde_json::from_value::<Preferences>(v).is_ok_and(|p| validate_preferences(&p).is_ok());
    let mut kept = Map::new();
    for (key, value) in input {
        match (key.as_str(), value) {
            ("devices", Value::Object(devices)) => {
                let good = devices.iter().filter_map(|(id, fields)| {
                    let fields = fields.as_object()?.iter().filter(|(k, v)| ok(json!({ "devices": { id: { k.as_str(): v } } })));
                    let fields: Map<String, Value> = fields.map(|(k, v)| (k.clone(), v.clone())).collect();
                    (!fields.is_empty()).then(|| (id.clone(), fields.into()))
                });
                kept.insert(key.clone(), Value::Object(good.take(MAX_DEVICES).collect()));
            }
            ("monitorNames" | "monitorPanels", Value::Object(names)) => {
                let good = names.iter().filter(|(k, v)| ok(json!({ key: { k.as_str(): v } })));
                kept.insert(key.clone(), Value::Object(good.take(MAX_MONITORS).map(|(k, v)| (k.clone(), v.clone())).collect()));
            }
            _ if ok(json!({ key: value })) => {
                kept.insert(key.clone(), value.clone());
            }
            _ => {}
        }
    }
    serde_json::from_value(kept.into()).unwrap_or_default()
}

/// Une heure et 1200 mesures au plus.
fn recent(history: &[LiveSample], now: i64) -> &[LiveSample] {
    let start = history.iter().position(|s| s.timestamp > now - HOUR).unwrap_or(history.len());
    &history[start.max(history.len().saturating_sub(MAX_SAMPLES))..]
}

fn image_file(target: &ImageTarget) -> Option<String> {
    match target {
        ImageTarget::Avatar => Some(AVATAR.into()),
        ImageTarget::Device(id) => valid_device_id(id).then(|| format!("device-{id}.png")),
    }
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn media(&self, name: &str) -> PathBuf {
        self.dir.join("media").join(name)
    }

    /// `None` si le fichier manque ou est illisible. S'il est corrompu, il est d'abord copié en `.bak`.
    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let path = self.dir.join(name);
        let data = read_bounded(&path, MAX_JSON).ok()?;
        let value = data.and_then(|d| serde_json::from_slice(&d).ok());
        if value.is_none() {
            self.backup(name);
        }
        value
    }

    fn backup(&self, name: &str) {
        let path = self.dir.join(name);
        let _ = fs::copy(&path, with_suffix(&path, ".bak"));
    }

    /// Les éléments lisibles d'une liste ; si certains ne le sont pas, le fichier d'origine est gardé en `.bak`.
    fn read_list<T: DeserializeOwned>(&self, name: &str) -> Vec<T> {
        let all: Vec<Value> = self.read(name).unwrap_or_default();
        let total = all.len();
        let good: Vec<T> = all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
        if good.len() < total {
            self.backup(name);
        }
        good
    }

    fn save<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> io::Result<()> {
        write(&self.dir.join(name), &serde_json::to_vec(value)?)
    }

    /// Supprime un fichier et ses traces (copie de secours, écriture interrompue).
    fn remove(&self, name: &str) {
        let path = self.dir.join(name);
        for file in [with_suffix(&path, ".bak"), with_suffix(&path, ".tmp"), path] {
            let _ = fs::remove_file(file);
        }
    }

    /// Au premier lancement, reprend `..\Orbit\preferences.json` de l'ancienne version (sans les images).
    pub fn load_preferences(&self) -> Preferences {
        if self.dir.join(PREFERENCES).exists() {
            return self.read(PREFERENCES).map_or_else(Preferences::default, |m| tolerant_preferences(&m));
        }
        let old = self.dir.parent().and_then(|p| read_bounded(&p.join("Orbit").join(PREFERENCES), MAX_JSON).ok()).flatten();
        let Some(old) = old.and_then(|d| serde_json::from_slice(&d).ok()) else { return Preferences::default() };
        let mut p = tolerant_preferences(&old);
        for d in p.devices.values_mut() {
            d.image = None;
        }
        p.devices.retain(|_, d| *d != DevicePreference::default());
        // Enregistré tout de suite : la reprise ne se fait qu'une fois.
        let _ = self.save_preferences(&p);
        p
    }

    pub fn save_preferences(&self, p: &Preferences) -> io::Result<()> {
        write(&self.dir.join(PREFERENCES), &serde_json::to_vec_pretty(p)?)
    }

    pub fn load_window(&self) -> Option<WindowBounds> {
        self.read(WINDOW).filter(|b: &WindowBounds| b.width > 0.0 && b.height > 0.0)
    }

    pub fn save_window(&self, b: WindowBounds) -> io::Result<()> {
        self.save(WINDOW, &b)
    }

    /// Les 12 dernières sessions. Une session coupée par un arrêt brutal finit à sa dernière mesure.
    pub fn load_lab(&self) -> Vec<LabSession> {
        let mut all: Vec<LabSession> = self.read_list(LAB);
        all.drain(..all.len().saturating_sub(MAX_SESSIONS));
        for s in &mut all {
            s.points.truncate(MAX_POINTS);
            s.ended_at = s.ended_at.or(s.points.last().map(|p| p.timestamp)).or(Some(s.started_at));
        }
        all
    }

    pub fn save_lab(&self, s: &[LabSession]) -> io::Result<()> {
        self.save(LAB, s)
    }

    pub fn load_history(&self) -> Vec<LiveSample> {
        let mut all: Vec<LiveSample> = self.read_list(HISTORY);
        let now = now();
        // Des mesures « futures » (horloge corrigée depuis) fausseraient les courbes.
        all.retain(|s| s.timestamp <= now);
        recent(&all, now).to_vec()
    }

    pub fn save_history(&self, h: &[LiveSample]) -> io::Result<()> {
        self.save(HISTORY, recent(h, h.last().map_or(0, |s| s.timestamp)))
    }

    pub fn load_focus(&self) -> Vec<FocusEntry> {
        let mut all: Vec<FocusEntry> = self.read_list(FOCUS);
        all.drain(..all.len().saturating_sub(100));
        all
    }

    pub fn save_focus(&self, h: &[FocusEntry]) -> io::Result<()> {
        self.save(FOCUS, h)
    }

    /// Supprime l'historique des mesures.
    /// L'état d'avant des réglages Windows. « Effacer les données » le garde : sans lui, on ne saurait plus annuler.
    pub fn load_tweaks(&self) -> crate::tweaks::Saved {
        self.read(TWEAKS).unwrap_or_default()
    }
    pub fn save_tweaks(&self, s: &crate::tweaks::Saved) -> io::Result<()> {
        self.save(TWEAKS, s)
    }

    pub fn clear_history(&self) {
        self.remove(HISTORY);
    }

    pub fn clear_focus(&self) {
        self.remove(FOCUS);
    }

    /// Images enregistrées : l'avatar et celles des périphériques présentes dans les préférences.
    pub fn load_images(&self, p: &Preferences) -> Vec<(ImageTarget, Picture)> {
        let devices = p.devices.iter().filter_map(|(id, d)| {
            let name = d.image.clone().filter(|n| valid_device_image(n))?;
            Some((ImageTarget::Device(id.clone()), name))
        });
        std::iter::once((ImageTarget::Avatar, AVATAR.to_string()))
            .chain(devices)
            .filter_map(|(target, name)| Some((target, decode_image(&self.media(&name))?)))
            .collect()
    }

    /// Réduit à 256 px de large au plus, enregistre en PNG et rend l'image et le nom du fichier.
    pub fn import_image(&self, source: &Path, target: &ImageTarget) -> Result<(Picture, String), &'static str> {
        let name = image_file(target).ok_or("Périphérique inconnu.")?;
        let picture = decode_image(source).ok_or("Image illisible, trop grande ou de plus de 10 Mo.")?;
        let mut png = Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut png,
            &picture.rgba,
            picture.width,
            picture.height,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|_| "Impossible de convertir l’image.")?;
        write(&self.media(&name), png.get_ref()).map_err(|_| "Impossible d’enregistrer l’image.")?;
        Ok((picture, name))
    }

    pub fn remove_avatar(&self) {
        let _ = fs::remove_file(self.media(AVATAR));
    }

    /// Ajoute l'état des collecteurs au journal borné, seulement s'il a changé. Aucune donnée personnelle.
    pub fn log_issues(&self, issues: &[Issue]) {
        let safe = |i: &&Issue| (1..=32).contains(&i.collector.len()) && i.collector.bytes().all(|b| b.is_ascii_alphabetic());
        let providers: Vec<Value> =
            issues.iter().filter(safe).map(|i| json!({ "provider": i.collector, "state": i.state })).collect();
        let path = self.dir.join(LOG);
        // Trop gros ou absent : on repart d'un journal vide.
        let mut log = read_bounded(&path, MAX_LOG).ok().flatten().unwrap_or_default();
        let last = log.split(|b| *b == b'\n').rfind(|l| !l.is_empty());
        let last = last.and_then(|l| serde_json::from_slice::<Value>(l).ok());
        if last.is_some_and(|l| l["providers"].as_array() == Some(&providers)) {
            return;
        }
        log.extend(format!("{}\n", json!({ "timestamp": now(), "providers": providers })).bytes());
        let _ = write(&path, &log);
    }

    /// Efface les fichiers d'Orbit, et seulement eux ; `TWEAKS` reste, il sert à annuler.
    pub fn reset(&self) {
        for name in [WINDOW, LAB, HISTORY, FOCUS, LOG, PREFERENCES] {
            self.remove(name);
        }
        for file in fs::read_dir(self.dir.join("media")).into_iter().flatten().flatten() {
            let name = file.file_name();
            let name = name.to_str().map(|n| n.strip_suffix(".tmp").unwrap_or(n));
            if name.is_some_and(|n| n == AVATAR || valid_device_image(n)) {
                let _ = fs::remove_file(file.path());
            }
        }
        // Sans ce fichier, le prochain lancement reprendrait les réglages de l'ancienne version.
        let _ = self.save_preferences(&Preferences::default());
    }
}

/// Décode une image (10 Mo au plus) réduite à 256 px de large. Sert aussi pour la photo du compte Windows.
pub fn decode_image(path: &Path) -> Option<Picture> {
    let data = read_bounded(path, MAX_IMAGE).ok()??;
    let mut reader = image::ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
    // Une petite image compressée peut annoncer des gigaoctets de pixels : refusée avant le décodage.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    // Hauteur bornée aussi : une image très étroite dépasserait la taille de texture de la carte graphique.
    const HEIGHT: u32 = 1024;
    if image.width() > 256 || image.height() > HEIGHT {
        image = image.resize(256, HEIGHT, image::imageops::FilterType::CatmullRom);
    }
    let rgba = image.into_rgba8();
    Some(Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    /// `<temp>/orbit-a-<pid>-<nom>/Orbit Rust`, effacé à la fin même si le test échoue.
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> (Self, Store) {
            let root = std::env::temp_dir().join(format!("orbit-a-{}-{name}", std::process::id()));
            fs::create_dir_all(&root).unwrap();
            let store = Store::new(root.join("Orbit Rust"));
            (Self(root), store)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn put(store: &Store, name: &str, content: &str) {
        fs::create_dir_all(&store.dir).unwrap();
        fs::write(store.dir.join(name), content).unwrap();
    }
    fn id(c: &str) -> String {
        c.repeat(24)
    }

    #[test]
    fn preferences_ecrites_puis_relues() {
        let (_t, store) = Temp::new("prefs");
        assert_eq!(store.load_preferences(), Preferences::default());
        assert!(!store.dir.exists());
        let device = DevicePreference { name: Some("Souris".into()), connection: Some(Connection::Wireless24), ..Default::default() };
        let p = Preferences { interval: 5000, accent: Accent::Sand, devices: [(id("a"), device)].into(), ..Default::default() };
        store.save_preferences(&p).unwrap();
        store.save_preferences(&p).unwrap();
        assert_eq!(store.load_preferences(), p);
        assert!(!store.dir.join("preferences.json.tmp").exists());
    }

    #[test]
    fn un_champ_invalide_ne_perd_pas_les_autres() {
        let (_t, store) = Temp::new("tolerant");
        let (a, b) = (id("a"), id("b"));
        let content = json!({
            "accent": "rainbow", "interval": 7, "compact": true, "history": "oui", "page": "lab", "inconnu": 1,
            "devices": {
                &a: { "name": "Clavier", "image": "../../secret", "category": "keyboard", "command": "x" },
                &b: "texte", "bad": { "name": "x" }
            },
            "monitorNames": { "1": "Gauche", "2": 3 }, "monitorPanels": [],
        });
        put(&store, PREFERENCES, &content.to_string());
        let device = DevicePreference { name: Some("Clavier".into()), category: Some(Category::Keyboard), ..Default::default() };
        let expected = Preferences {
            compact: true,
            page: Page::Lab,
            devices: [(a, device)].into(),
            monitor_names: [("1".into(), "Gauche".into())].into(),
            ..Default::default()
        };
        assert_eq!(store.load_preferences(), expected);
    }

    #[test]
    fn listes_trop_longues_tronquees() {
        let (_t, store) = Temp::new("caps");
        let names: Map<String, Value> = (0..60).map(|i| (i.to_string(), "x".into())).collect();
        let devices: Map<String, Value> = (0..600).map(|i| (format!("{i:024x}"), json!({ "hidden": true }))).collect();
        put(&store, PREFERENCES, &json!({ "monitorNames": names, "devices": devices, "compact": true }).to_string());
        let p = store.load_preferences();
        assert_eq!((p.monitor_names.len(), p.devices.len(), p.compact), (50, 500, true));
        assert!(validate_preferences(&p).is_ok());
    }

    #[test]
    fn fichier_corrompu_garde_en_copie() {
        let (_t, store) = Temp::new("corrompu");
        for name in [PREFERENCES, WINDOW, LAB, HISTORY, FOCUS] {
            put(&store, name, "{broken");
        }
        assert_eq!(store.load_preferences(), Preferences::default());
        assert_eq!(store.load_window(), None);
        assert!(store.load_lab().is_empty() && store.load_history().is_empty() && store.load_focus().is_empty());
        store.save_preferences(&Preferences::default()).unwrap();
        for name in [PREFERENCES, WINDOW, LAB, HISTORY, FOCUS] {
            assert_eq!(fs::read_to_string(store.dir.join(format!("{name}.bak"))).unwrap(), "{broken");
        }
        put(&store, PREFERENCES, "[1, 2]");
        assert_eq!(store.load_preferences(), Preferences::default());
    }

    #[test]
    fn reprise_unique_de_l_ancienne_version() {
        let (t, store) = Temp::new("ancien");
        let old = t.0.join("Orbit");
        fs::create_dir_all(&old).unwrap();
        let (a, b) = (id("a"), id("b"));
        let content = json!({
            "theme": "dark", "accent": "blue", "transparency": false, "interval": 1000, "page": "history", "collapsedSidebar": true,
            "devices": {
                &a: { "name": "Casque", "favorite": true, "connection": "wireless_2_4g", "image": format!("device-{a}.png") },
                &b: { "image": format!("device-{b}.png") }
            },
            "monitorPanels": { "ecran": "OLED" },
        })
        .to_string();
        fs::write(old.join(PREFERENCES), &content).unwrap();
        let p = store.load_preferences();
        assert_eq!((p.accent, p.transparency, p.interval, p.page), (Accent::Graphite, false, 1000, Page::History));
        assert!(p.collapsed_sidebar);
        assert_eq!(p.monitor_panels["ecran"], "OLED");
        assert_eq!(p.devices.len(), 1);
        assert_eq!((p.devices[&a].name.as_deref(), p.devices[&a].image.as_ref()), (Some("Casque"), None));
        assert_eq!(p.devices[&a].connection, Some(Connection::Wireless24));
        // Ensuite, l'ancien fichier ne compte plus, même après une réinitialisation.
        store.reset();
        assert_eq!(store.load_preferences(), Preferences::default());
        assert_eq!(fs::read_to_string(old.join(PREFERENCES)).unwrap(), content);
        assert_eq!(fs::read_dir(&old).unwrap().count(), 1);
    }

    #[test]
    fn fenetre() {
        let (_t, store) = Temp::new("fenetre");
        assert_eq!(store.load_window(), None);
        let b = WindowBounds { x: -12.5, y: 0.0, width: 900.0, height: 620.0, maximized: true };
        store.save_window(b).unwrap();
        assert_eq!(store.load_window(), Some(b));
        store.save_window(WindowBounds { width: 0.0, ..b }).unwrap();
        assert_eq!(store.load_window(), None);
    }

    #[test]
    fn labo_relu_et_borne() {
        let (_t, store) = Temp::new("labo");
        let mut cut = demo::lab("x", "Coupée", false);
        store.save_lab(&(0..14).map(|i| demo::lab(&i.to_string(), "Test", true)).chain([cut.clone()]).collect::<Vec<_>>()).unwrap();
        let all = store.load_lab();
        assert_eq!((all.len(), all[0].id.as_str()), (12, "3"));
        // Bornes et nombres seulement : la relecture JSON d'un décimal peut différer au dernier chiffre.
        let ended = cut.points.last().map(|p| p.timestamp);
        assert_eq!((all[11].id.as_str(), all[11].ended_at, all[11].points.len()), ("x", ended, 60));
        cut.points.clear();
        // Une session illisible n'emporte pas les autres.
        let mixed = json!([{ "id": 3 }, &cut]);
        put(&store, LAB, &mixed.to_string());
        assert_eq!(store.load_lab(), [LabSession { ended_at: Some(cut.started_at), ..cut }]);
        assert_eq!(fs::read_to_string(store.dir.join("performance-lab.json.bak")).unwrap(), mixed.to_string());
    }

    #[test]
    fn historique_une_heure_et_1200_mesures() {
        let (_t, store) = Temp::new("historique");
        let end = now();
        let every = |n: i64, step: i64| (0..n).map(|i| demo::live(i as usize, end - (n - 1 - i) * step)).collect::<Vec<_>>();
        let dense = every(1300, 1000);
        store.save_history(&dense).unwrap();
        let times = |h: &[LiveSample]| h.iter().map(|s| s.timestamp).collect::<Vec<_>>();
        assert_eq!(times(&store.load_history()), times(&dense[100..]));
        store.save_history(&every(10, 1_000_000)).unwrap();
        assert_eq!(store.load_history().len(), 4);
        let mut future = every(2, 1000);
        future[1].timestamp = end + 9_000_000;
        put(&store, HISTORY, &serde_json::to_string(&future).unwrap());
        assert_eq!(store.load_history().len(), 1);
        store.save_history(&[]).unwrap();
        assert!(store.load_history().is_empty());
        put(&store, "metrics-history.json.bak", "x");
        store.clear_history();
        assert_eq!(fs::read_dir(&store.dir).unwrap().count(), 0);
    }

    #[test]
    fn concentration() {
        let (_t, store) = Temp::new("concentration");
        let all: Vec<_> = (0..120).map(|i| FocusEntry { ended_at: i, minutes: 25.0 }).collect();
        store.save_focus(&all).unwrap();
        assert_eq!(store.load_focus(), all[20..]);
        store.clear_focus();
        assert!(store.load_focus().is_empty());
    }

    #[test]
    fn journal_expurge_sans_doublon_et_borne() {
        let (_t, store) = Temp::new("journal");
        let issue = |c: &str, state| Issue { collector: c.into(), state };
        let refused = [issue("cpu", MetricState::PermissionRequired), issue("192.0.2.10", MetricState::Error)];
        let lines = || fs::read_to_string(store.dir.join(LOG)).unwrap().lines().map(String::from).collect::<Vec<_>>();
        store.log_issues(&refused);
        store.log_issues(&refused);
        assert_eq!(lines().len(), 1);
        assert!(!lines()[0].contains("192.0.2.10"));
        let line: Value = serde_json::from_str(&lines()[0]).unwrap();
        assert_eq!(line["providers"], json!([{ "provider": "cpu", "state": "permission_required" }]));
        store.log_issues(&[]);
        assert_eq!(lines().len(), 2);
        put(&store, LOG, &"x".repeat(MAX_LOG as usize + 1));
        store.log_issues(&refused);
        assert_eq!(lines().len(), 1);
    }

    fn picture_file(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
        let path = dir.join(name);
        image::RgbaImage::from_pixel(width, height, image::Rgba([200, 100, 50, 255])).save(&path).unwrap();
        path
    }

    #[test]
    fn images_reduites_et_relues() {
        let (t, store) = Temp::new("images");
        let device = ImageTarget::Device(id("c"));
        let (p, name) = store.import_image(&picture_file(&t.0, "a.png", 512, 256), &device).unwrap();
        assert_eq!((p.width, p.height, p.rgba.len()), (256, 128, 256 * 128 * 4));
        assert_eq!(&p.rgba[..4], [200, 100, 50, 255]);
        assert_eq!(name, format!("device-{}.png", id("c")));
        let (small, avatar) = store.import_image(&picture_file(&t.0, "b.png", 10, 20), &ImageTarget::Avatar).unwrap();
        assert_eq!((small.width, small.height, avatar.as_str()), (10, 20, "avatar.png"));
        let narrow = decode_image(&picture_file(&t.0, "c.png", 2, 9000)).unwrap();
        assert_eq!((narrow.width, narrow.height), (1, 1024));

        let with = |image: &str| {
            let d = DevicePreference { image: Some(image.into()), ..Default::default() };
            Preferences { devices: [(id("c"), d)].into(), ..Default::default() }
        };
        assert_eq!(store.load_images(&with(&name)), [(ImageTarget::Avatar, small), (device, p)]);
        store.remove_avatar();
        assert!(store.load_images(&with("..\\media\\avatar.png")).is_empty());
    }

    #[test]
    fn images_refusees() {
        let (t, store) = Temp::new("refus");
        let good = picture_file(&t.0, "a.png", 4, 4);
        for bad in ["", "..", "../../x", "C:\\x", &id("G")] {
            assert!(store.import_image(&good, &ImageTarget::Device(bad.into())).is_err(), "{bad}");
        }
        let wide = picture_file(&t.0, "large.png", 16_385, 1);
        let text = t.0.join("texte.png");
        fs::write(&text, "pas une image").unwrap();
        let big = t.0.join("lourde.png");
        File::create(&big).unwrap().set_len(MAX_IMAGE + 1).unwrap();
        // Un vrai PNG dont l'en-tête annonce 16000 × 16000 pixels : 1 Go une fois décodé.
        let mut bomb = fs::read(&good).unwrap();
        bomb[16..24].copy_from_slice(&[0, 0, 0x3e, 0x80, 0, 0, 0x3e, 0x80]);
        let crc = crc32(&bomb[12..29]);
        bomb[29..33].copy_from_slice(&crc.to_be_bytes());
        let bomb_file = t.0.join("bombe.png");
        fs::write(&bomb_file, bomb).unwrap();
        for bad in [wide, text, big, bomb_file, t.0.join("absente.png")] {
            assert!(store.import_image(&bad, &ImageTarget::Avatar).is_err(), "{}", bad.file_name().unwrap().display());
        }
        assert!(!store.dir.exists());
    }
    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
    }

    #[test]
    fn reinitialisation_limitee_aux_fichiers_d_orbit() {
        let (t, store) = Temp::new("reset");
        store.save_preferences(&Preferences { compact: true, ..Default::default() }).unwrap();
        store.save_focus(&[]).unwrap();
        store.save_lab(&[]).unwrap();
        store.save_history(&[]).unwrap();
        store.log_issues(&[]);
        store.import_image(&picture_file(&t.0, "a.png", 4, 4), &ImageTarget::Avatar).unwrap();
        store.import_image(&t.0.join("a.png"), &ImageTarget::Device(id("d"))).unwrap();
        put(&store, "notes.txt", "à moi");
        fs::write(store.media("photo.png"), "à moi").unwrap();
        store.reset();
        let names = |dir: &Path| {
            let mut all: Vec<_> = fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        };
        assert_eq!(names(&store.dir), ["media", "notes.txt", "preferences.json"]);
        assert_eq!(names(&store.dir.join("media")), ["photo.png"]);
        assert_eq!(store.load_preferences(), Preferences::default());
    }
}
