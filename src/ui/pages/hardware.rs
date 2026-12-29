//! Les composants, par onglet. Contient aussi les petites briques partagées avec les pages voisines.
use crate::format;
use crate::model::*;
use crate::ui::kit;
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {
    pub tab: usize,
}

const TABS: [&str; 6] = ["Processeur", "Graphiques", "Mémoire", "Carte mère", "Système", "Capteurs"];

/// Libellés et valeurs, sur deux colonnes quand la largeur le permet.
pub(super) fn pairs(ui: &mut Ui, rows: &[(&str, String)]) {
    let n = kit::columns(ui, 300.0, 2);
    ui.space(6.0);
    let spacing = std::mem::replace(&mut ui.spacing, 5.0);
    for row in rows.chunks(n) {
        ui.grid(n, 40.0, |ui, c| {
            if let Some((label, value)) = row.get(c) {
                kit::detail(ui, label, value);
            }
        });
    }
    ui.spacing = spacing;
}

/// La valeur, sinon la raison de son absence.
pub(super) fn reading(m: Option<&Metric<f64>>) -> String {
    m.map_or(format::UNAVAILABLE.into(), |m| if m.value.is_some() { format::metric(m) } else { reason(m.state) })
}

/// Une valeur absente n'est jamais annoncée « Disponible ».
pub(super) fn reason(s: MetricState) -> String {
    if s == MetricState::Available { format::UNAVAILABLE.into() } else { format::state(s).into() }
}

/// « 42 % », ou un tiret.
pub(super) fn percent(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{} %", format::number(v, 0)))
}

/// Taille, ou « Non disponible » pour rester dans une liste de détails.
fn size(v: Option<f64>) -> String {
    v.map_or(format::UNAVAILABLE.into(), |v| format::size(Some(v)))
}

/// Barre de remplissage sur toute la largeur ; `value` de 0 à 1, vide si absente.
pub(super) fn meter(ui: &mut Ui, name: &str, value: Option<f32>, color: Color) {
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 7.0));
    let id = ui.make_id(("meter", name));
    let v = value.filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
    if let Some(n) = ui.access(id, Role::ProgressIndicator, r) {
        n.label(name).numeric(v as f64, 0.0, 1.0, None);
    }
    let v = ui.ctx.animate(id, v, Tuning::SMOOTH).clamp(0.0, 1.0);
    let mut p = ui.painter();
    p.fill(r, Corner::Capsule, Color::white(0.12));
    if v > 0.001 {
        p.fill(Rect::from_min_size(r.min, vec2((w * v).max(7.0), 7.0)), Corner::Capsule, color);
    }
}

/// Un grand nombre, et ce qu'il mesure dessous.
pub(super) fn figure(ui: &mut Ui, value: &str, caption: &str) {
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 62.0));
    kit::text(ui, r.min, value, 32.0, Weight::Bold, INK, w);
    kit::text(ui, r.min + vec2(0.0, 42.0), caption, 13.0, Weight::Regular, MUTED, w);
}

/// Liens vers les paramètres Windows, sur autant de lignes qu'il faut.
pub(super) fn links(ui: &mut Ui, app: &AppState, items: &[(&str, SettingsTarget)]) {
    let limit = ui.available_width();
    let mut rows: Vec<(f32, Vec<(&str, SettingsTarget)>)> = Vec::new();
    for item in items {
        let w = ui.layout_text(item.0, &TextStyle::new(14.0).weight(Weight::Semibold)).size.x + 64.0;
        match rows.last_mut() {
            Some((used, row)) if *used + w <= limit => {
                *used += w;
                row.push(*item);
            }
            _ => rows.push((w, vec![*item])),
        }
    }
    let spacing = std::mem::replace(&mut ui.spacing, 10.0);
    for (_, row) in rows {
        ui.horizontal(|ui| {
            for (label, target) in row {
                kit::settings_link(ui, app, label, target);
            }
        });
    }
    ui.spacing = spacing;
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let Some(inv) = app.inventory.as_deref() else {
        kit::empty(ui, "Lecture de votre ordinateur…", "", true);
        return;
    };
    let r = ui.add(Segmented::new(&mut st.tab, &TABS).fit());
    ui.ctx.access_label(r.id, "Catégories matérielles");
    let live = app.live.as_deref();
    let heat = app.prefs.temperatures;
    // Un identifiant par onglet : les animations ne passent pas de l'un à l'autre.
    let id = ui.make_id(("tab", st.tab));
    ui.scope_id(id, |ui| match st.tab {
        0 => cpu(ui, &inv.cpu, live, heat),
        1 => gpus(ui, &inv.gpus, live, heat),
        2 => memory(ui, &inv.memory, live),
        3 => board(ui, &inv.board),
        4 => system(ui, &inv.system, live),
        _ => sensors(ui, inv, heat),
    });
    if app.prefs.advanced {
        kit::panel(ui, Icon::Info, "État des collecteurs", |ui| {
            if inv.issues.is_empty() {
                kit::body(ui, "Tous les collecteurs ont répondu au dernier inventaire.");
            }
            for i in &inv.issues {
                kit::detail(ui, &i.collector, &reason(i.state));
            }
        });
    }
    kit::note(
        ui,
        "Certaines informations demandent un pilote ou un fournisseur de capteurs compatible. \
         Orbit n’installe aucun pilote et ne demande pas les droits administrateur.",
    );
}

fn cpu(ui: &mut Ui, cpu: &CpuInfo, live: Option<&LiveSample>, heat: bool) {
    kit::panel(ui, Icon::Cpu, format::or_unavailable(&cpu.model), |ui| {
        let load = live.and_then(|l| l.cpu.value);
        figure(ui, &percent(load), "d’utilisation");
        cores(ui, live.map_or(&[], |l| l.per_core.as_slice()));
        ui.space(4.0);
        let mut rows = vec![
            ("Fabricant", cpu.manufacturer.clone()),
            ("Architecture", cpu.architecture.clone()),
            ("Cœurs physiques", cpu.physical.value.map_or_else(|| reason(cpu.physical.state), |v| format::number(v, 0))),
            ("Processeurs logiques", cpu.logical.to_string()),
            ("Fréquence actuelle", reading(live.map(|l| &l.cpu_mhz))),
            ("Fréquence de base", reading(Some(&cpu.nominal_mhz))),
            ("Fréquence maximale déclarée", reading(Some(&cpu.max_mhz))),
        ];
        if heat {
            rows.push(("Température", cpu_heat(live)));
        }
        rows.push(("Consommation", reading(live.map(|l| &l.cpu_power))));
        rows.push(("Cache L2", reading(Some(&cpu.l2_kib))));
        rows.push(("Cache L3", reading(Some(&cpu.l3_kib))));
        pairs(ui, &rows);
        kit::note(ui, "La fréquence maximale est celle déclarée par le BIOS : elle ne tient pas compte d’un overclock.");
        if heat && live.is_some_and(|l| l.cpu_temperature.value.is_none()) {
            kit::note(ui, HEAT_HELP);
        }
    });
}

const HEAT_HELP: &str = "Windows ne donne pas la température du processeur. Orbit la lit dans LibreHardwareMonitor s’il est lancé \
     avec son serveur web (menu Options, Remote Web Server, Run).";

/// La température du processeur, ou ce qu'il faut pour l'avoir.
pub(super) fn cpu_heat(live: Option<&LiveSample>) -> String {
    match live.map(|l| &l.cpu_temperature) {
        Some(t) if t.value.is_none() && t.state == MetricState::Unsupported => "LibreHardwareMonitor requis".into(),
        t => reading(t),
    }
}

/// Une barre par processeur logique ; le survol donne la valeur exacte.
fn cores(ui: &mut Ui, loads: &[f64]) {
    if loads.is_empty() {
        kit::body(ui, "La charge par cœur n’est pas encore disponible.");
        return;
    }
    let w = ui.available_width();
    let head = ui.allocate(vec2(w, 18.0));
    let r = ui.allocate(vec2(w, 60.0));
    let n = loads.len() as f32;
    let gap = if loads.len() > 32 { 2.0 } else { 6.0 };
    let bar = ((w - gap * (n - 1.0)) / n).max(1.0);
    let id = ui.make_id("cores");
    let hover = ui.interact(id, r, Sense::Hover);
    if let Some(a) = ui.access(id, Role::Label, r) {
        let list: Vec<_> = loads.iter().map(|v| percent(Some(*v))).collect();
        a.label(format!("Charge par processeur logique : {}", list.join(", ")));
    }
    let over = hover.pointer.filter(|_| hover.hovered).map(|p| ((p.x - r.left()) / (bar + gap)) as usize);
    for (i, v) in loads.iter().enumerate() {
        let x = r.left() + i as f32 * (bar + gap);
        let h = (r.height() * (*v as f32 / 100.0).clamp(0.0, 1.0)).max(2.0);
        let corner = (bar * 0.3).min(5.0);
        let mut p = ui.painter();
        p.fill(rect(x, r.top(), bar, r.height()), corner, Color::white(if over == Some(i) { 0.16 } else { 0.07 }));
        p.fill(rect(x, r.bottom() - h, bar, h), corner, CPU.fade(0.85));
    }
    let text = match over.and_then(|i| loads.get(i).map(|v| (i, v))) {
        Some((i, v)) => format!("Processeur logique {} : {}", i + 1, percent(Some(*v))),
        None => "Charge par processeur logique".into(),
    };
    kit::text(ui, head.min, &text, 13.0, Weight::Medium, MUTED, w);
}

fn gpus(ui: &mut Ui, gpus: &[GpuInfo], live: Option<&LiveSample>, heat: bool) {
    if gpus.is_empty() {
        kit::panel(ui, Icon::Gpu, "Carte graphique", |ui| {
            kit::empty(ui, "Carte graphique non accessible", "Windows n’a renvoyé aucune carte exploitable.", false);
        });
    }
    for g in gpus {
        let now = live.and_then(|l| l.gpus.iter().find(|x| x.id == g.id));
        let total = now.and_then(|n| n.total.value).or(g.dedicated.value);
        let used = now.and_then(|n| n.used.value);
        kit::panel(ui, Icon::Gpu, format::or_unavailable(&g.name), |ui| {
            let load = now.and_then(|n| n.load.value);
            let share = used.zip(total).filter(|(_, t)| *t > 0.0).map(|(u, t)| (u / t) as f32);
            ui.grid(2, 40.0, |ui, c| {
                if c == 0 {
                    figure(ui, &percent(load), "d’utilisation");
                    meter(ui, "Utilisation", load.map(|v| v as f32 / 100.0), GPU);
                } else {
                    let caption =
                        total.map_or("de mémoire dédiée utilisés".into(), |t| format!("utilisés sur {} dédiés", format::size(Some(t))));
                    figure(ui, &format::size(used), &caption);
                    meter(ui, "Mémoire dédiée utilisée", share, VRAM);
                }
            });
            let m = |f: fn(&GpuSample) -> &Metric<f64>| reading(now.map(f));
            let mut rows = vec![
                ("Fabricant", g.vendor.clone()),
                ("Mémoire dédiée libre", size(used.zip(total).map(|(u, t)| (t - u).max(0.0)))),
                ("Mémoire partagée utilisée", size(now.and_then(|n| n.shared.value))),
                ("Fréquence de la puce", m(|n| &n.clock)),
                ("Fréquence de la mémoire", m(|n| &n.memory_clock)),
                ("Consommation", m(|n| &n.power)),
                ("Ventilateur", m(|n| &n.fan)),
            ];
            if heat {
                rows.push(("Température", m(|n| &n.temperature)));
                // Peu de pilotes les donnent : pas de ligne vide pour les autres.
                for (label, f) in [("Point chaud", (|n| &n.hotspot) as fn(&GpuSample) -> &Metric<f64>), ("Température de la mémoire", |n| &n.memory_temperature)] {
                    if now.is_some_and(|n| f(n).value.is_some()) {
                        rows.push((label, m(f)));
                    }
                }
            }
            rows.push(("Pilote", g.driver.clone()));
            rows.push(("Date du pilote", g.driver_date.clone()));
            pairs(ui, &rows);
        });
    }
    if !gpus.is_empty() {
        kit::note(
            ui,
            "Les capteurs dépendent de ce que le pilote accepte de communiquer. \
         Une valeur qu’il ne donne pas reste indisponible.",
        );
    }
}

fn memory(ui: &mut Ui, modules: &[MemoryModule], live: Option<&LiveSample>) {
    // Une barrette de capacité inconnue rend la somme fausse : elle n'est alors pas affichée.
    let installed = modules.iter().map(|m| m.capacity).sum::<Option<u64>>().filter(|v| *v > 0);
    let m = live.map(|l| l.memory).filter(|m| m.total > 0);
    kit::panel(ui, Icon::Memory, "Mémoire de l’ordinateur", |ui| {
        let caption = m.map_or("de mémoire utilisés".into(), |m| format!("utilisés sur {}", format::size(Some(m.total as f64))));
        figure(ui, &format::size(m.map(|m| m.used as f64)), &caption);
        meter(ui, "Mémoire utilisée", m.map(|m| m.percent as f32 / 100.0), RAM);
        pairs(
            ui,
            &[
                ("Mémoire installée", size(installed.map(|v| v as f64))),
                ("Utilisable par Windows", size(m.map(|m| m.total as f64))),
                ("Mémoire libre", size(m.map(|m| m.free as f64))),
                ("Barrettes détectées", if modules.is_empty() { String::new() } else { modules.len().to_string() }),
            ],
        );
    });
    if modules.is_empty() {
        kit::panel(ui, Icon::Memory, "Barrettes", |ui| {
            kit::empty(ui, "Détails des barrettes non accessibles", "La mémoire utilisée reste mesurée directement.", false);
        });
        return;
    }
    let named = |text: &str| if text.trim().is_empty() { "Non indiqué".into() } else { text.to_string() };
    kit::tiles(ui, 290.0, 3, modules.len(), |ui, i| {
        let m = &modules[i];
        let slot = if m.slot.trim().is_empty() { format!("Barrette {}", i + 1) } else { m.slot.clone() };
        kit::panel(ui, Icon::Memory, &slot, |ui| {
            ui.space(6.0);
            ui.spacing = 5.0;
            for (label, value) in [
                ("Capacité", size(m.capacity.map(|v| v as f64))),
                ("Type", m.kind.clone()),
                ("Fabricant", named(&m.manufacturer)),
                ("Référence", named(&m.part)),
                ("Débit annoncé", reading(Some(&m.rated_mts))),
                ("Débit configuré", reading(Some(&m.configured_mts))),
            ] {
                kit::detail(ui, label, &value);
            }
        });
    });
    kit::note(
        ui,
        "Le débit de la mémoire est en MT/s (millions de transferts par seconde). \
         La fréquence d’horloge en MHz est deux fois plus basse.",
    );
    if modules.iter().any(|m| m.manufacturer.trim().is_empty() || m.part.trim().is_empty()) {
        kit::note(ui, "« Non indiqué » : le BIOS ne connaît pas le fabricant ou la référence de cette barrette.");
    }
}

fn board(ui: &mut Ui, b: &BoardInfo) {
    let text = |m: &Metric<String>| m.value.clone().unwrap_or_else(|| reason(m.state));
    let flag = |m: &Metric<bool>| if m.value.is_some() { format::yes_no(m) } else { reason(m.state) };
    kit::panel(ui, Icon::Layers, "Carte mère et BIOS", |ui| {
        pairs(
            ui,
            &[
                ("Fabricant", b.manufacturer.clone()),
                ("Modèle", b.model.clone()),
                ("Révision", b.revision.clone()),
                ("Chipset", text(&b.chipset)),
                ("Version du BIOS", b.bios.clone()),
                ("Date du BIOS", b.bios_date.clone()),
                ("Mode UEFI", flag(&b.uefi)),
                ("Démarrage sécurisé", flag(&b.secure_boot)),
                ("Version du TPM", text(&b.tpm)),
            ],
        );
        kit::note(ui, "Orbit ne lit pas les numéros de série de la carte mère et du BIOS.");
    });
}

fn system(ui: &mut Ui, s: &SystemInfo, live: Option<&LiveSample>) {
    kit::panel(ui, Icon::Desktop, "Système", |ui| {
        pairs(
            ui,
            &[
                ("Nom du PC", s.hostname.clone()),
                ("Windows", s.os.clone()),
                ("Édition", s.edition.clone()),
                ("Version de build", s.build.clone()),
                ("Architecture", s.architecture.clone()),
                ("Type de machine", s.machine_type.clone()),
                ("Dernier démarrage", if s.boot_time > 0 { format::date_time(s.boot_time) } else { String::new() }),
                ("Allumé depuis", live.map_or(String::new(), |l| format::uptime(l.uptime))),
            ],
        );
    });
}

fn sensors(ui: &mut Ui, inv: &Inventory, heat: bool) {
    kit::panel(ui, Icon::Drop, "Capteurs", |ui| {
        let rows: Vec<_> = inv
            .sensors
            .iter()
            .filter(|s| heat || s.kind != "Temperature")
            .map(|s| (s.name.as_str(), format!("{} {}", format::number(s.value, 1), s.unit)))
            .collect();
        if rows.is_empty() {
            let why = "Les mesures de la carte graphique restent dans l’onglet Graphiques.";
            kit::empty(ui, "Aucun capteur accessible", why, false);
        } else {
            pairs(ui, &rows);
            kit::note(ui, &format!("Valeurs relevées à {}, avec l’inventaire.", format::hour(inv.timestamp)));
        }
    });
    kit::note(ui, "Ces capteurs viennent de LibreHardwareMonitor, s’il est lancé avec son serveur web (menu Options, Remote Web Server, Run).");
}

/// Conduit l'interface sans fenêtre ni carte graphique : trouve les contrôles par leur nom d'accessibilité.
#[cfg(test)]
pub(super) mod probe {
    use crate::core::{Command, Event as CoreEvent};
    use crate::demo;
    use crate::model::*;
    use crate::ui::Shell;
    use rust_glass::accessibility::Action;
    use rust_glass::headless::HeadlessSoftware;
    use rust_glass::input::Event;
    use rust_glass::prelude::*;
    use std::sync::mpsc::Receiver;

    pub struct Probe {
        pub shell: Shell,
        pub sent: Receiver<Command>,
        h: HeadlessSoftware,
    }

    impl Probe {
        pub fn new(page: Page, change: impl FnOnce(&mut Shell)) -> Self {
            let (mut shell, sent) = demo::shell(page);
            let mut h = HeadlessSoftware::new(1280, 2400);
            h.ctx.set_accessibility(true);
            shell.setup(&mut h.ctx);
            h.step(&mut shell, 0.016, &[]);
            change(&mut shell);
            let mut p = Self { shell, sent, h };
            p.wait(30);
            p
        }
        pub fn wait(&mut self, frames: usize) {
            for _ in 0..frames {
                self.step(&[]);
            }
        }
        pub fn step(&mut self, events: &[Event]) {
            self.h.step(&mut self.shell, 0.016, events);
        }
        /// Une mesure ou un inventaire arrive du cœur.
        pub fn receive(&mut self, e: CoreEvent) {
            self.shell.app.apply(&mut self.h.ctx, e);
        }
        pub fn find(&self, label: &str) -> Option<Rect> {
            self.h.ctx.access_nodes().iter().rev().find(|n| n.label == label).map(|n| n.rect)
        }
        pub fn click(&mut self, label: &str) {
            let r = self.find(label).unwrap_or_else(|| panic!("« {label} » introuvable"));
            self.step(&[Event::PointerMoved(r.center())]);
            self.step(&[Event::PointerDown]);
            self.step(&[Event::PointerUp]);
            self.wait(40);
        }
        /// Une touche « flèche droite » donnée au contrôle.
        pub fn increment(&mut self, label: &str) {
            let id = self.h.ctx.access_nodes().iter().rev().find(|n| n.label == label).map(|n| n.id);
            self.step(&[Event::Access(id.unwrap_or_else(|| panic!("« {label} » introuvable")), Action::Increment)]);
            self.wait(10);
        }
        pub fn commands(&self) -> Vec<Command> {
            self.sent.try_iter().collect()
        }
    }

    /// Le pire inventaire : mesures absentes, noms de 100 lettres, `n` éléments partout.
    pub fn extreme(n: usize) -> Inventory {
        let mut i = demo::inventory();
        let long = "W".repeat(100);
        let gone = |m: &mut Metric<f64>, s| *m = Metric::new(None, "Démo").missing(s);
        i.cpu.model = long.clone();
        gone(&mut i.cpu.l2_kib, MetricState::PermissionRequired);
        gone(&mut i.cpu.physical, MetricState::Error);
        i.gpus[0].name = long.clone();
        i.gpus[0].driver = long.clone();
        i.gpus.push(GpuInfo { id: "autre".into(), dedicated: Metric::new(None, "Démo"), ..i.gpus[0].clone() });
        i.board.model = long.clone();
        i.system.hostname = long.clone();
        i.issues.push(Issue { collector: long.clone(), state: MetricState::PermissionRequired });
        let repeat = |k: usize| k..k + n;
        i.memory =
            repeat(0).map(|_| MemoryModule { slot: String::new(), capacity: None, part: long.clone(), ..i.memory[0].clone() }).collect();
        i.sensors = repeat(0).map(|_| Sensor { name: long.clone(), value: 1e12, ..i.sensors[0].clone() }).collect();
        i.volumes = repeat(0)
            .map(|k| Volume {
                id: format!("{}:\\", (b'A' + k as u8 % 26) as char),
                label: long.clone(),
                total: if k == 0 { 0 } else { u64::MAX / 64 },
                free: if k % 2 == 0 { 0 } else { u64::MAX / 600 },
                filesystem: String::new(),
                physical_id: None,
            })
            .collect();
        i.disks =
            repeat(0).map(|k| PhysicalDisk { id: k.to_string(), model: long.clone(), capacity: None, ..i.disks[2].clone() }).collect();
        i.adapters = repeat(0)
            .map(|k| Adapter {
                id: k.to_string(),
                name: long.clone(),
                speed: u64::MAX,
                ipv4: vec!["192.0.2.255".into(); k % 3],
                ..i.adapters[1].clone()
            })
            .collect();
        i.wifi.value = Some(WifiInfo { ssid: long.clone(), signal: 100.0, rx: 1e9, tx: 0.0, band: String::new() });
        i.vpn.value = Some(repeat(0).map(|_| VpnProfile { name: long.clone(), connected: None }).collect());
        i.devices = repeat(1)
            .map(|k| {
                let d = demo::device(k as u32, &long, Category::Other, Connection::Unknown, (k % 2 == 0).then_some(100.0));
                Peripheral { presence: if k % 3 == 0 { Presence::Disconnected } else { Presence::Connected }, ..d }
            })
            .collect();
        i.displays = repeat(0)
            .map(|k| Display {
                id: k.to_string(),
                name: long.clone(),
                x: (k as i32 % 6 - 3) * 1920,
                y: (k as i32 / 6 - 2) * 1080,
                refresh: Metric::new(None, "Démo").missing(MetricState::Error),
                width_cm: Metric::new(Some(0.0), "Démo"),
                modes: vec![],
                ..i.displays[1].clone()
            })
            .collect();
        i
    }
}

#[cfg(test)]
mod tests {
    use super::probe::{Probe, extreme};
    use super::*;
    use crate::core::Event;
    use crate::demo;

    #[test]
    fn une_absence_garde_sa_raison() {
        assert_eq!(reading(None), format::UNAVAILABLE);
        assert_eq!(reading(Some(&Metric::new(None, "x").missing(MetricState::PermissionRequired))), "Accès refusé par Windows");
        assert_eq!(reading(Some(&Metric::new(Some(0.0), "x").unit("%"))), "0 %");
        assert_eq!(reason(MetricState::Available), format::UNAVAILABLE);
        assert_eq!(percent(None), "—");
    }

    const PAGES: [Page; 6] = [Page::Hardware, Page::Devices, Page::Displays, Page::Storage, Page::Network, Page::Audio];

    #[test]
    fn les_pages_tiennent_sans_donnees_et_au_pire_cas() {
        for page in PAGES {
            for (inventory, live) in
                [(None, None), (Some(extreme(0)), None), (Some(extreme(1)), None), (Some(extreme(30)), Some(demo::live(3, now())))]
            {
                let mut p = Probe::new(page, |s| {
                    s.app.inventory = inventory.map(Box::new);
                    s.app.live = live.map(Box::new);
                    s.app.prefs.advanced = true;
                });
                if page == Page::Hardware {
                    for tab in 1..6 {
                        p.shell.pages.hardware.tab = tab;
                        p.wait(3);
                    }
                }
                assert!(p.commands().is_empty(), "{page:?} ne doit rien demander sans clic");
            }
        }
    }

    #[test]
    fn la_carte_graphique_retiree_disparait() {
        let mut p = Probe::new(Page::Hardware, |s| s.pages.hardware.tab = 1);
        let mut i = demo::inventory();
        i.gpus.clear();
        p.receive(Event::Inventory(Box::new(i)));
        p.wait(3);
    }

    /// `cargo test regarde -- --ignored` : pages entières, onglets et pire cas.
    #[test]
    #[ignore = "demande une carte graphique"]
    fn regarde() {
        for (w, h) in [(1280, 1700), (900, 2100)] {
            for page in PAGES {
                let name = crate::ui::pages::title(page);
                demo::capture(&mut demo::shell(page).0, w, h, &format!("long {name} {w}"), |_, _| {});
                for n in [1, 30] {
                    demo::capture(&mut demo::shell(page).0, w, h, &format!("pire {name} {w} {n}"), |_, s| {
                        s.app.inventory = Some(Box::new(extreme(n)));
                        let Some(l) = &mut s.app.live else { return };
                        l.per_core = vec![37.0; if n == 1 { 1 } else { 64 }];
                        if let Some(a) = &mut l.audio.value {
                            a.name = "W".repeat(100);
                            a.muted = n == 1;
                            a.volume = 100;
                            a.outputs = vec![AudioOutput { id: "x".into(), name: "W".repeat(100), is_default: true }; n];
                        }
                    });
                }
                demo::capture(&mut demo::shell(page).0, w, 700, &format!("vide {name} {w}"), |_, s| {
                    (s.app.inventory, s.app.live) = (None, None)
                });
            }
            for tab in 1..6 {
                demo::capture(&mut demo::shell(Page::Hardware).0, w, 1100, &format!("onglet {tab} {w}"), |_, s| {
                    s.pages.hardware.tab = tab;
                    s.app.prefs.advanced = true;
                });
                demo::capture(&mut demo::shell(Page::Hardware).0, w, 1100, &format!("pire onglet {tab} {w}"), |_, s| {
                    s.pages.hardware.tab = tab;
                    s.app.inventory = Some(Box::new(extreme(3)));
                });
            }
        }
    }
}
