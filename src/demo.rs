//! Un PC inventé pour les tests et les captures : aucune donnée réelle.
use crate::core::{Bootstrap, Core, Event};
use crate::diagnostics::lab::{LabMetric, LabPoint, LabSession};
use crate::model::*;
use crate::ui::Shell;
use rust_glass::prelude::*;
use std::sync::mpsc::{Receiver, channel};

fn m(v: f64, unit: &'static str) -> Metric<f64> {
    Metric::new(Some(v), "Démo").unit(unit)
}
fn none(state: MetricState) -> Metric<f64> {
    Metric::new(None, "Démo").missing(state)
}
const GO: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn device(i: u32, name: &str, category: Category, connection: Connection, battery: Option<f64>) -> Peripheral {
    Peripheral {
        id: format!("{i:024x}"),
        name: name.into(),
        manufacturer: "Fabricant de démo".into(),
        category,
        connection,
        presence: if connection == Connection::WirelessReceiver { Presence::ReceiverPresent } else { Presence::Connected },
        battery: Metric::new(battery, "Démo").unit("%"),
        last_seen: now(),
        vendor_id: Some("1A2B".into()),
        product_id: Some(format!("{i:04X}")),
        instance_ids: vec![format!("HID\\VID_1A2B&PID_{i:04X}\\DEMO")],
        interfaces: 3,
        identification: "Regroupé par conteneur Windows.".into(),
    }
}

pub fn inventory() -> Inventory {
    let display = |id: &str, name: &str, x, w, h, hz, hdr| Display {
        id: id.into(),
        name: name.into(),
        manufacturer: "DMO".into(),
        device_name: format!("\\\\.\\{id}"),
        primary: x == 0,
        x,
        y: 0,
        width: w,
        height: h,
        refresh: m(hz, "Hz"),
        scale: m(100.0, "%"),
        orientation: "Paysage".into(),
        connection: "DisplayPort".into(),
        native_width: m(w as f64, "px"),
        native_height: m(h as f64, "px"),
        width_cm: m(59.0, "cm"),
        height_cm: m(33.0, "cm"),
        hdr: Metric::new(Some(hdr), "Démo"),
        hdr_supported: Metric::new(Some(hdr), "Démo"),
        bits: m(10.0, "bits"),
        modes: vec![format!("{w} × {h} · {hz} Hz"), format!("{w} × {h} · 60 Hz")],
        edid: "DEMO".into(),
    };
    let module = |slot: &str| MemoryModule {
        slot: slot.into(),
        capacity: Some(16 * GO as u64),
        manufacturer: "Samsung".into(),
        part: "DEMO-16G-3600".into(),
        kind: "DDR4".into(),
        rated_mts: m(3600.0, "MT/s"),
        configured_mts: m(3600.0, "MT/s"),
    };
    let disk = |id: &str, model: &str, capacity: f64, media: &str, bus: &str, volumes: &[&str]| PhysicalDisk {
        id: id.into(),
        model: model.into(),
        manufacturer: "Démo".into(),
        capacity: Some((capacity * GO) as u64),
        bus: bus.into(),
        media: media.into(),
        health: Metric::new(Some("Sain".to_string()), "Démo"),
        temperature: if bus == "NVMe" { m(41.0, "°C") } else { none(MetricState::PermissionRequired) },
        volumes: volumes.iter().map(|v| v.to_string()).collect(),
    };
    let volume = |id: &str, label: &str, total: f64, free: f64, disk: &str| Volume {
        id: id.into(),
        label: label.into(),
        total: (total * GO) as u64,
        free: (free * GO) as u64,
        filesystem: "NTFS".into(),
        physical_id: Some(disk.into()),
    };
    Inventory {
        timestamp: now(),
        cpu: CpuInfo {
            model: "AMD Ryzen 7 5700X 8-Core Processor".into(),
            manufacturer: "AuthenticAMD".into(),
            architecture: "x64".into(),
            logical: 16,
            physical: m(8.0, "cœurs"),
            nominal_mhz: m(3401.0, "MHz"),
            max_mhz: m(4650.0, "MHz"),
            l2_kib: m(4096.0, "Kio"),
            l3_kib: m(32768.0, "Kio"),
        },
        gpus: vec![GpuInfo {
            id: "luid_0x00000000_0x0000c5c1".into(),
            name: "AMD Radeon RX 9070 XT".into(),
            vendor: "AMD".into(),
            driver: "32.0.21000.1".into(),
            driver_date: "01/12/2026".into(),
            dedicated: m(16.0 * GO, "octets"),
            hardware_id: "PCI\\VEN_1002&DEV_7550".into(),
        }],
        memory: vec![module("DIMM_A2"), module("DIMM_B2")],
        system: SystemInfo {
            hostname: "PC-DEMO".into(),
            username: "demo".into(),
            display_name: "Camille Démo".into(),
            os: "Windows 11".into(),
            edition: "Professionnel".into(),
            build: "26300".into(),
            architecture: "x64".into(),
            machine_type: "Ordinateur de bureau".into(),
            boot_time: now() - 11_520_000,
            account_type: "Compte local".into(),
            photo: None,
        },
        board: BoardInfo {
            manufacturer: "ASUSTeK COMPUTER INC.".into(),
            model: "PRIME B550-PLUS".into(),
            revision: "Rev X.0x".into(),
            bios: "3636".into(),
            bios_date: "10/15/2026".into(),
            uefi: Metric::new(Some(true), "Démo"),
            tpm: Metric::new(Some("2.0".to_string()), "Démo"),
            secure_boot: Metric::new(Some(true), "Démo"),
            chipset: Metric::new(Some("AMD B550".to_string()), "Démo"),
        },
        volumes: vec![
            volume("C:\\", "Windows", 931.0, 212.0, "0"),
            volume("D:\\", "Jeux", 1863.0, 118.0, "1"),
            volume("E:\\", "Archives", 3726.0, 2610.0, "2"),
        ],
        disks: vec![
            disk("0", "Démo NVMe 1 To", 931.0, "SSD", "NVMe", &["C:\\"]),
            disk("1", "Démo NVMe 2 To", 1863.0, "SSD", "NVMe", &["D:\\"]),
            disk("2", "Démo HDD 4 To", 3726.0, "HDD", "SATA", &["E:\\"]),
        ],
        devices: vec![
            device(1, "Clavier mécanique 75 %", Category::Keyboard, Connection::Usb, None),
            device(2, "Souris sans fil légère", Category::Mouse, Connection::WirelessReceiver, None),
            device(3, "Casque Bluetooth", Category::Headset, Connection::Bluetooth, Some(68.0)),
            device(4, "Manette sans fil", Category::Controller, Connection::Bluetooth, Some(14.0)),
            device(5, "Microphone USB", Category::Audio, Connection::Usb, None),
        ],
        displays: vec![display("DISPLAY1", "OLED 27 pouces", 0, 2560, 1440, 239.96, true), display("DISPLAY2", "Écran secondaire", 2560, 1920, 1080, 60.0, false)],
        adapters: vec![
            Adapter {
                id: "eth".into(),
                name: "Ethernet".into(),
                kind: "Ethernet".into(),
                status: "Connecté".into(),
                speed: 1_000_000_000,
                ipv4: vec!["192.0.2.10".into()],
                received: 48_000_000_000,
                sent: 5_100_000_000,
            },
            Adapter { id: "wifi".into(), name: "Wi-Fi".into(), kind: "Wi-Fi".into(), status: "Connecté".into(), speed: 866_000_000, ipv4: vec!["192.0.2.11".into()], received: 1_000_000, sent: 400_000 },
        ],
        wifi: Metric::new(Some(WifiInfo { ssid: "Réseau de démo".into(), signal: 82.0, rx: 866.0, tx: 780.0, band: "5 GHz".into() }), "Démo"),
        bluetooth_present: true,
        vpn: Metric::new(Some(vec![VpnProfile { name: "VPN de démo".into(), connected: Some(false) }]), "Démo"),
        sensors: vec![Sensor { name: "Ventilateur avant".into(), kind: "Fan".into(), value: 780.0, unit: "tr/min".into(), source: "Démo".into() }],
        issues: vec![Issue { collector: "sensors".into(), state: MetricState::Unsupported }],
    }
}

/// `i` : numéro de la mesure ; les courbes ondulent, et la carte graphique a un trou de 95 à 104.
pub fn live(i: usize, timestamp: i64) -> LiveSample {
    let t = i as f64;
    let wave = |period: f64, low: f64, high: f64| low + (high - low) * (0.5 + 0.5 * (t / period).sin() * (t / 7.3).cos());
    let used = wave(40.0, 11.0, 17.0) * GO;
    let gpu = if (95..105).contains(&i) { none(MetricState::TemporarilyUnavailable) } else { m(wave(9.0, 18.0, 96.0), "%") };
    LiveSample {
        timestamp,
        cpu: m(wave(6.0, 8.0, 62.0), "%"),
        per_core: (0..16).map(|c| wave(5.0 + c as f64, 2.0, 88.0)).collect(),
        cpu_mhz: m(4800.0, "MHz"),
        cpu_temperature: none(MetricState::Unsupported),
        cpu_power: m(wave(6.0, 34.0, 96.0), "W"),
        memory: MemorySample { total: (32.0 * GO) as u64, free: (32.0 * GO - used) as u64, used: used as u64, percent: used / (32.0 * GO) * 100.0 },
        gpus: vec![GpuSample {
            id: "luid_0x00000000_0x0000c5c1".into(),
            name: "AMD Radeon RX 9070 XT".into(),
            load: gpu,
            used: m(wave(30.0, 3.0, 11.0) * GO, "octets"),
            total: m(16.0 * GO, "octets"),
            temperature: m(wave(25.0, 48.0, 67.0), "°C"),
            hotspot: m(wave(25.0, 58.0, 84.0), "°C"),
            memory_temperature: m(wave(25.0, 62.0, 82.0), "°C"),
            clock: m(2970.0, "MHz"),
            memory_clock: m(2518.0, "MHz"),
            power: m(wave(9.0, 60.0, 290.0), "W"),
            fan: m(38.0, "%"),
            shared: m(0.4 * GO, "octets"),
        }],
        network: vec![NetworkSample {
            id: "eth".into(),
            name: "Ethernet".into(),
            received: 48_000_000_000,
            sent: 5_100_000_000,
            download: m(wave(4.0, 1.0e5, 2.4e7), "o/s"),
            upload: m(wave(5.0, 5.0e4, 3.0e6), "o/s"),
        }],
        disk_read: m(wave(3.0, 0.0, 3.0e8), "o/s"),
        disk_write: m(wave(8.0, 0.0, 9.0e7), "o/s"),
        disk_activity: m(wave(5.0, 0.0, 45.0), "%"),
        audio: Metric::new(
            Some(AudioState {
                volume: 42,
                muted: false,
                name: "Casque de démo".into(),
                outputs: vec![
                    AudioOutput { id: "a".into(), name: "Casque de démo".into(), is_default: true },
                    AudioOutput { id: "b".into(), name: "Enceintes de démo".into(), is_default: false },
                ],
            }),
            "Démo",
        ),
        battery: none(MetricState::Unsupported),
        uptime: 11_520.0 + t * 3.0,
        collector: Metric::new(Some("Natif".to_string()), "Démo"),
    }
}

pub fn history(n: usize) -> Vec<LiveSample> {
    let end = now();
    (0..n).map(|i| live(i, end - (n - 1 - i) as i64 * 3000)).collect()
}

pub fn lab(id: &str, name: &str, finished: bool) -> LabSession {
    let start = now() - 90_000;
    LabSession {
        id: id.into(),
        name: name.into(),
        started_at: start,
        ended_at: finished.then_some(start + 60_000),
        duration_ms: 60_000,
        interval_ms: 1000,
        metrics: LabMetric::ALL.to_vec(),
        points: (0..60)
            .map(|i| {
                let s = live(i, start + i as i64 * 1000);
                LabPoint {
                    timestamp: s.timestamp,
                    cpu: s.cpu.value,
                    gpu: s.gpus[0].load.value,
                    ram: Some(s.memory.percent),
                    vram: Some(42.0),
                    disk: s.disk_activity.value,
                    network: s.network[0].download.value,
                    orbit_cpu: Some(0.6),
                    orbit_memory: Some(6.4e7),
                    collector_duration: Some(14.0),
                    collector_ok: i != 12,
                }
            })
            .collect(),
        version: 1,
    }
}

/// L'interface remplie de données de démo. Garder le récepteur : il montre ce que l'interface demande au cœur.
pub fn shell(page: Page) -> (Shell, Receiver<crate::core::Command>) {
    let (commands, received) = channel();
    let (events, rx) = channel();
    let b = Bootstrap {
        preferences: Preferences { page, ..Default::default() },
        history: history(180),
        lab: vec![lab("1", "Jeu, réglages d’usine", true), lab("2", "Jeu, undervolt", true)],
        ..Default::default()
    };
    let _ = events.send(Event::Inventory(Box::new(inventory())));
    let _ = events.send(Event::Live(Box::new(live(180, now()))));
    (Shell::new(Core(commands), rx, b), received)
}

/// Dessine sans fenêtre et enregistre `captures/<name>.png`. `act` agit entre deux images (clics, touches, état).
pub fn capture(app: &mut Shell, width: u32, height: u32, name: &str, act: impl FnOnce(&mut rust_glass::headless::Headless, &mut Shell)) {
    let mut h = rust_glass::headless::Headless::new(width, height, 1.0).expect("carte graphique");
    app.setup(&mut h.ctx);
    h.settle(app, 1.5);
    act(&mut h, app);
    h.settle(app, 1.5);
    std::fs::create_dir_all("captures").unwrap();
    image::save_buffer(format!("captures/{name}.png"), &h.pixels(), width, height, image::ColorType::Rgba8).unwrap();
}

/// `cargo test captures -- --ignored` ; `PAGE=Accueil` pour une seule page.
#[test]
#[ignore = "demande une carte graphique"]
fn captures() {
    let only = std::env::var("PAGE").ok();
    for p in crate::ui::pages::ALL {
        let name = crate::ui::pages::title(p);
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        for (w, h) in [(1280, 820), (900, 620)] {
            capture(&mut shell(p).0, w, h, &format!("{name} {w}"), |_, _| {});
        }
    }
}

/// L'historique d'une version plus ancienne n'a pas ces champs : il doit rester lisible.
#[test]
fn mesure_enregistree_avant_les_nouveaux_capteurs() {
    let mut old = serde_json::to_value(live(0, 1000)).unwrap();
    old.as_object_mut().unwrap().remove("cpuPower").unwrap();
    let gpu = old["gpus"][0].as_object_mut().unwrap();
    gpu.remove("hotspot").unwrap();
    gpu.remove("memoryTemperature").unwrap();
    let read: LiveSample = serde_json::from_value(old).unwrap();
    assert_eq!((read.cpu_power.value, read.gpus[0].hotspot.value, read.gpus[0].temperature.value.is_some()), (None, None, true));
}
