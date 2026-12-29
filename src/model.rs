//! Les données échangées entre la collecte, le cœur et l'interface.
//! Une donnée absente reste absente : `Metric::value` vaut `None`, jamais 0.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Heure courante, en ms depuis 1970.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricState {
    Available,
    Unsupported,
    PermissionRequired,
    TemporarilyUnavailable,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metric<T> {
    pub value: Option<T>,
    pub state: MetricState,
    pub source: Cow<'static, str>,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Cow<'static, str>>,
}

impl<T> Metric<T> {
    /// Disponible si `value` existe, « non pris en charge » sinon.
    pub fn new(value: Option<T>, source: &'static str) -> Self {
        let state = if value.is_some() { MetricState::Available } else { MetricState::Unsupported };
        Self { value, state, source: source.into(), updated_at: now(), unit: None }
    }
    pub fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit.into());
        self
    }
    /// Donnée absente des mesures enregistrées par une version plus ancienne.
    fn absent() -> Self {
        Self::new(None, "")
    }
    /// État à donner quand la valeur manque (sans effet si elle est là).
    pub fn missing(mut self, state: MetricState) -> Self {
        if self.value.is_none() {
            self.state = state;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    #[default]
    Overview,
    Performance,
    Hardware,
    Devices,
    Displays,
    Storage,
    Network,
    Audio,
    Account,
    Focus,
    Settings,
    Diagnostics,
    Lab,
    Topology,
    Install,
    Optimize,
    Maintain,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Keyboard,
    Mouse,
    Headset,
    Controller,
    Audio,
    Receiver,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Connection {
    #[serde(rename = "usb")]
    Usb,
    #[serde(rename = "bluetooth")]
    Bluetooth,
    #[serde(rename = "wireless_2_4g")]
    Wireless24,
    #[serde(rename = "wireless_receiver")]
    WirelessReceiver,
    /// Soudé à la carte mère.
    #[serde(rename = "internal")]
    Internal,
    /// Son envoyé à un écran par la carte graphique.
    #[serde(rename = "display")]
    Display,
    /// Créé par un logiciel.
    #[serde(rename = "virtual")]
    Virtual,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Connected,
    ReceiverPresent,
    Disconnected,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Peripheral {
    /// 24 caractères hexadécimaux, stable d'un démarrage à l'autre.
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub category: Category,
    pub connection: Connection,
    pub presence: Presence,
    pub battery: Metric<f64>,
    pub last_seen: i64,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub instance_ids: Vec<String>,
    pub interfaces: usize,
    pub identification: String,
}

/// Une ligne brute de périphérique Windows, avant regroupement (`logic::group_devices`).
#[derive(Clone, Debug, Default)]
pub struct RawDevice {
    pub instance_id: String,
    pub container: String,
    pub parent: String,
    pub name: String,
    pub manufacturer: String,
    pub class_name: String,
    pub battery: Option<f64>,
    pub battery_source: Option<&'static str>,
    pub battery_state: Option<MetricState>,
    pub hardware_ids: String,
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DevicePreference {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// Nom de fichier dans le dossier `media`, jamais un chemin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
}

/// Teinte de l'interface. Pas de bleu : choix de design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    #[serde(alias = "blue")]
    Graphite,
    Sand,
    Lavender,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub accent: Accent,
    pub transparency: bool,
    pub reduced_motion: bool,
    pub compact: bool,
    pub collapsed_sidebar: bool,
    pub page: Page,
    /// 1000, 3000, 5000 ou 10000 ms.
    pub interval: u32,
    pub temperatures: bool,
    pub advanced: bool,
    pub background_eco: bool,
    pub history: bool,
    pub focus_history: bool,
    pub notifications: bool,
    pub start_at_login: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub devices: BTreeMap<String, DevicePreference>,
    pub monitor_names: BTreeMap<String, String>,
    pub monitor_panels: BTreeMap<String, String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            accent: Accent::Graphite,
            transparency: true,
            reduced_motion: false,
            compact: false,
            collapsed_sidebar: false,
            page: Page::Overview,
            interval: 3000,
            temperatures: true,
            advanced: false,
            background_eco: true,
            history: false,
            focus_history: false,
            notifications: true,
            start_at_login: false,
            start_minimized: false,
            close_to_tray: false,
            devices: BTreeMap::new(),
            monitor_names: BTreeMap::new(),
            monitor_panels: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CpuInfo {
    pub model: String,
    pub manufacturer: String,
    pub architecture: String,
    pub logical: usize,
    pub physical: Metric<f64>,
    pub nominal_mhz: Metric<f64>,
    pub max_mhz: Metric<f64>,
    pub l2_kib: Metric<f64>,
    pub l3_kib: Metric<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuInfo {
    /// `luid_0x........_0x........`, tel que dans les compteurs Windows.
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub driver: String,
    pub driver_date: String,
    pub dedicated: Metric<f64>,
    pub hardware_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryModule {
    pub slot: String,
    pub capacity: Option<u64>,
    pub manufacturer: String,
    pub part: String,
    pub kind: String,
    pub rated_mts: Metric<f64>,
    pub configured_mts: Metric<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalDisk {
    pub id: String,
    pub model: String,
    pub manufacturer: String,
    pub capacity: Option<u64>,
    pub bus: String,
    pub media: String,
    pub health: Metric<String>,
    pub temperature: Metric<f64>,
    pub volumes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// `C:\`
    pub id: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub filesystem: String,
    pub physical_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub device_name: String,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh: Metric<f64>,
    pub scale: Metric<f64>,
    pub orientation: String,
    pub connection: String,
    pub native_width: Metric<f64>,
    pub native_height: Metric<f64>,
    pub width_cm: Metric<f64>,
    pub height_cm: Metric<f64>,
    pub hdr: Metric<bool>,
    pub hdr_supported: Metric<bool>,
    pub bits: Metric<f64>,
    pub modes: Vec<String>,
    pub edid: String,
}

/// Une carte réseau active, avec ses compteurs bruts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub speed: u64,
    pub ipv4: Vec<String>,
    pub received: u64,
    pub sent: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetworkSample {
    pub id: String,
    pub name: String,
    pub received: u64,
    pub sent: u64,
    pub download: Metric<f64>,
    pub upload: Metric<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutput {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioState {
    /// 0 à 100.
    pub volume: u8,
    pub muted: bool,
    pub name: String,
    pub outputs: Vec<AudioOutput>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSample {
    pub id: String,
    pub name: String,
    pub load: Metric<f64>,
    pub used: Metric<f64>,
    pub total: Metric<f64>,
    pub temperature: Metric<f64>,
    #[serde(default = "Metric::absent")]
    pub hotspot: Metric<f64>,
    #[serde(default = "Metric::absent")]
    pub memory_temperature: Metric<f64>,
    pub clock: Metric<f64>,
    pub memory_clock: Metric<f64>,
    pub power: Metric<f64>,
    pub fan: Metric<f64>,
    pub shared: Metric<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemorySample {
    pub total: u64,
    pub free: u64,
    pub used: u64,
    pub percent: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSample {
    pub timestamp: i64,
    pub cpu: Metric<f64>,
    pub per_core: Vec<f64>,
    pub cpu_mhz: Metric<f64>,
    pub cpu_temperature: Metric<f64>,
    #[serde(default = "Metric::absent")]
    pub cpu_power: Metric<f64>,
    pub memory: MemorySample,
    pub gpus: Vec<GpuSample>,
    pub network: Vec<NetworkSample>,
    pub disk_read: Metric<f64>,
    pub disk_write: Metric<f64>,
    pub disk_activity: Metric<f64>,
    pub audio: Metric<AudioState>,
    pub battery: Metric<f64>,
    /// Secondes depuis le démarrage.
    pub uptime: f64,
    pub collector: Metric<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemInfo {
    pub hostname: String,
    pub username: String,
    pub display_name: String,
    pub os: String,
    pub edition: String,
    pub build: String,
    pub architecture: String,
    pub machine_type: String,
    pub boot_time: i64,
    pub account_type: String,
    /// Chemin de la photo du compte Windows, si elle est lisible.
    pub photo: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoardInfo {
    pub manufacturer: String,
    pub model: String,
    pub revision: String,
    pub bios: String,
    pub bios_date: String,
    pub uefi: Metric<bool>,
    pub tpm: Metric<String>,
    pub secure_boot: Metric<bool>,
    pub chipset: Metric<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WifiInfo {
    pub ssid: String,
    pub signal: f64,
    pub rx: f64,
    pub tx: f64,
    pub band: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VpnProfile {
    pub name: String,
    pub connected: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    pub name: String,
    /// `Temperature` ou `Fan`.
    pub kind: String,
    pub value: f64,
    pub unit: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub collector: String,
    pub state: MetricState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inventory {
    pub timestamp: i64,
    pub cpu: CpuInfo,
    pub gpus: Vec<GpuInfo>,
    pub memory: Vec<MemoryModule>,
    pub system: SystemInfo,
    pub board: BoardInfo,
    pub volumes: Vec<Volume>,
    pub disks: Vec<PhysicalDisk>,
    pub devices: Vec<Peripheral>,
    pub displays: Vec<Display>,
    pub adapters: Vec<Adapter>,
    pub wifi: Metric<WifiInfo>,
    pub bluetooth_present: bool,
    pub vpn: Metric<Vec<VpnProfile>>,
    pub sensors: Vec<Sensor>,
    pub issues: Vec<Issue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusEntry {
    pub ended_at: i64,
    pub minutes: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusState {
    /// Secondes.
    pub duration: u32,
    pub remaining: u32,
    pub deadline: Option<i64>,
    pub running: bool,
    pub completed: u32,
    pub history: Vec<FocusEntry>,
}

impl Default for FocusState {
    fn default() -> Self {
        Self { duration: 1500, remaining: 1500, deadline: None, running: false, completed: 0, history: Vec::new() }
    }
}

/// Une page des paramètres Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTarget {
    Wifi,
    Bluetooth,
    Vpn,
    Airplane,
    Sound,
    Display,
    Graphics,
    Hdr,
    AdvancedDisplay,
    Storage,
    Cleanup,
    Account,
    Accounts,
    Security,
    Updates,
    Notifications,
    Power,
    Network,
    Focus,
    Accessibility,
    Personalization,
}

/// Image RGBA prête à envoyer à la carte graphique.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// À qui appartient une image choisie : le profil ou un périphérique (son id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageTarget {
    Avatar,
    Device(String),
}
