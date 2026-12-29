//! Accueil : l'état du PC d'un coup d'œil, puis ce qu'on ouvre le plus souvent.
use crate::core::Command;
use crate::format;
use crate::model::*;
use crate::ui::chart::{self, Series, Unit};
use crate::ui::kit::{self, clickable, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

const TREND: [Series; 3] = [Series::Cpu, Series::Gpu, Series::Ram];
const MINUTES: [i64; 3] = [1, 5, 10];
const READING: &str = "Lecture de votre ordinateur…";

pub struct State {
    /// Courbes affichées, dans l'ordre de `TREND`.
    shown: [bool; 3],
    period: usize,
}

impl Default for State {
    fn default() -> Self {
        Self { shown: [true; 3], period: 1 }
    }
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let mut go = metrics(ui, app);
    let w = ui.available_width();
    if w >= 920.0 {
        let side = (w * 0.35).clamp(330.0, 420.0);
        let at = ui.next_pos();
        let column = |x: f32, w: f32| Rect { min: vec2(x, at.y), max: vec2(x + w, 1.0e5) };
        let (a, left) = ui.in_rect_sized("main", column(at.x, w - side - kit::GAP), |ui| {
            trend(ui, app, st);
            connected(ui, app)
        });
        let (b, right) = ui.in_rect_sized("side", column(at.x + w - side, side), |ui| aside(ui, app));
        ui.allocate(vec2(w, left.y.max(right.y)));
        go = go.or(a).or(b);
    } else {
        trend(ui, app, st);
        go = go.or(connected(ui, app));
        go = go.or(aside(ui, app));
    }
    ui.horizontal(|ui| {
        kit::settings_link(ui, app, "Windows Update", SettingsTarget::Updates);
        kit::settings_link(ui, app, "Sécurité Windows", SettingsTarget::Security);
    });
    kit::note(ui, "Vos mesures restent sur ce PC. Seule la page Installation va sur Internet, à votre demande.");
    if let Some(p) = go {
        app.navigate(p);
        ui.ctx.request_relayout();
    }
}

struct Cell {
    page: Page,
    icon: Icon,
    title: &'static str,
    value: String,
    unit: String,
    caption: String,
}

/// Les quatre mesures, dans une seule carte.
fn metrics(ui: &mut Ui, app: &AppState) -> Option<Page> {
    let live = app.live.as_deref();
    let inv = app.inventory.as_deref();
    let gpu = live.and_then(|l| l.gpus.first());
    let one = |v: Option<f64>| v.map_or("—".into(), |v| format!("{v:.1}").replace('.', ","));
    let volumes = inv.map_or(&[][..], |i| &i.volumes);
    let (free, total) = volumes.iter().fold((0.0, 0.0), |(f, t), v| (f + v.free as f64, t + v.total as f64));
    let free = format::size((total > 0.0).then_some(free));
    let (free, unit) = free.rsplit_once(' ').unwrap_or((&free, ""));
    let gpu_name = gpu.map(|g| &g.name).or(inv.and_then(|i| i.gpus.first()).map(|g| &g.name));
    let ram = live.map(|l| l.memory).filter(|m| m.total > 0);
    let cells = [
        Cell {
            page: Page::Hardware,
            icon: Icon::Cpu,
            title: "Processeur",
            value: one(live.and_then(|l| l.cpu.value)),
            unit: "%".into(),
            caption: inv.map_or(READING, |i| format::or_unavailable(&i.cpu.model)).into(),
        },
        Cell {
            page: Page::Performance,
            icon: Icon::Gpu,
            title: "Graphiques",
            value: one(gpu.and_then(|g| g.load.value)),
            unit: "%".into(),
            caption: gpu_name.map_or(if live.is_none() || inv.is_none() { READING } else { "Carte graphique non détectée" }, |n| n).into(),
        },
        Cell {
            page: Page::Hardware,
            icon: Icon::Memory,
            title: "Mémoire",
            value: one(ram.map(|m| m.used as f64 / 1024f64.powi(3))),
            unit: "Go".into(),
            caption: ram.map_or(READING.into(), |m| {
                format!("{} % de {}", format::number(m.percent, 0), format::size(Some(m.total as f64)))
            }),
        },
        Cell {
            page: Page::Storage,
            icon: Icon::Disk,
            title: "Stockage libre",
            value: free.into(),
            unit: unit.into(),
            caption: match (inv, volumes.len()) {
                (None, _) => "Lecture des volumes…".into(),
                (_, 0) => "Aucun volume détecté".into(),
                (_, n) => format!("sur {}, {n} volume{}", format::size(Some(total)), if n > 1 { "s" } else { "" }),
            },
        },
    ];
    let recent = &app.history[app.history.len().saturating_sub(60)..];
    let mut go = None;
    ui.card(|ui| {
        let n = if ui.available_width() >= 560.0 { 4 } else { 2 };
        ui.spacing = 24.0;
        for (row, cells) in cells.chunks(n).enumerate() {
            let r = ui.allocate(vec2(ui.available_width(), 138.0));
            let w = (r.width() + 32.0) / n as f32;
            for (i, m) in cells.iter().enumerate() {
                let c = rect(r.left() + i as f32 * w, r.top(), w - 32.0, r.height());
                if i > 0 {
                    ui.painter().fill(rect((c.left() - 16.0).round(), c.top() + 4.0, 1.0, c.height() - 8.0), 0.0, Color::white(0.09));
                }
                let spoken = format!("{} : {} {}. {}", m.title, m.value, m.unit, m.caption);
                let zone = c.expand2(vec2(10.0, 8.0));
                let (resp, h) = clickable(ui, ("metric", row, i), zone, &spoken, 14.0);
                let mut p = ui.painter();
                p.fill(zone, 14.0, Color::white(0.06 * h));
                p.icon(vec2(c.left() + 8.0, c.top() + 10.0), 16.0, m.icon, MUTED);
                p.icon(vec2(c.right() - 7.0, c.top() + 10.0), 13.0, Icon::ChevronRight, FAINT.lerp(INK, h));
                text(ui, c.min + vec2(24.0, 0.0), m.title, 13.5, Weight::Medium, MUTED, c.width() - 42.0);
                let unit = if m.value == "—" { "" } else { &m.unit };
                let uw = ui.layout_text(unit, &TextStyle::new(15.0).weight(Weight::Medium)).size.x;
                let used = text(ui, c.min + vec2(0.0, 24.0), &m.value, 32.0, Weight::Bold, INK, c.width() - uw - 6.0);
                text(ui, c.min + vec2(used + 6.0, 42.0), unit, 15.0, Weight::Medium, MUTED, uw + 1.0);
                text(ui, c.min + vec2(0.0, 69.0), &m.caption, 12.5, Weight::Regular, FAINT, c.width());
                let zone = rect(c.left(), c.top() + 96.0, c.width(), 42.0);
                match TREND.get(row * n + i) {
                    Some(s) => chart::sparkline(ui, zone, recent, 0, *s),
                    None => usage(ui, zone, volumes),
                }
                if resp.clicked() {
                    go = Some(m.page);
                }
            }
        }
    });
    go
}

/// Occupation des trois premiers volumes ; orange sous 10 % libres.
fn usage(ui: &mut Ui, zone: Rect, volumes: &[Volume]) {
    for (i, v) in volumes.iter().filter(|v| v.total > 0).take(3).enumerate() {
        let y = zone.top() + i as f32 * 14.0;
        let used = 1.0 - (v.free as f64 / v.total as f64).clamp(0.0, 1.0) as f32;
        text(ui, vec2(zone.left(), y - 1.0), v.id.trim_end_matches('\\'), 11.0, Weight::Medium, FAINT, 20.0);
        let bar = rect(zone.left() + 22.0, y + 5.0, (zone.width() - 22.0).max(0.0), 4.0);
        let mut p = ui.painter();
        p.fill(bar, Corner::Capsule, Color::white(0.12));
        p.fill(rect(bar.left(), bar.top(), bar.width() * used, 4.0), Corner::Capsule, if used > 0.9 { ORANGE } else { MUTED });
    }
}

fn trend(ui: &mut Ui, app: &AppState, st: &mut State) {
    kit::panel(ui, Icon::Wave, "Activité du système", |ui| {
        // La période tient sur la ligne du titre.
        let at = ui.available();
        ui.in_rect("period", rect(at.right() - 186.0, at.top() - 28.0, 186.0, 30.0), |ui| {
            let r = ui.add(Segmented::new(&mut st.period, &["1 min", "5 min", "10 min"]).width(186.0).scale(0.88));
            ui.ctx.access_label(r.id, "Période affichée");
        });
        ui.space(2.0);
        let end = app.history.last().map_or(0, |s| s.timestamp);
        let samples = chart::since(&app.history, end, MINUTES[st.period.min(2)] * 60_000);
        let lines = TREND.map(|s| s.line(samples, 0));
        let r = ui.allocate(vec2(ui.available_width(), 30.0));
        let mut x = r.left();
        let bold = TextStyle::new(13.0).weight(Weight::Semibold);
        // Place réservée à la plus longue valeur : les pastilles ne bougent pas.
        let room = ui.layout_text("100,0\u{a0}%", &bold).size.x;
        for (i, l) in lines.iter().enumerate() {
            let on = st.shown[i];
            let value = Unit::Percent.show(l.points.last().and_then(|p| p.1));
            let name = ui.layout_text(&l.label, &TextStyle::new(13.0).weight(Weight::Medium)).size.x;
            let c = rect(x, r.top(), name + room + 48.0, 30.0);
            let spoken = format!("{} : {value}, courbe {}", l.label, if on { "affichée" } else { "masquée" });
            let (resp, h) = clickable(ui, ("series", i), c, &spoken, 15.0);
            let mut p = ui.painter();
            p.fill(c, Corner::Capsule, Color::white(if on { 0.11 } else { 0.03 } + 0.05 * h));
            p.fill(rect(x + 12.0, r.top() + 13.5, 12.0, 3.0), Corner::Capsule, if on { l.color } else { Color::white(0.2) });
            let (a, b) = if on { (MUTED, INK) } else { (FAINT, FAINT) };
            text(ui, vec2(x + 31.0, r.top() + 6.0), &l.label, 13.0, Weight::Medium, a, name + 1.0);
            text(ui, vec2(x + 37.0 + name, r.top() + 6.0), &value, 13.0, Weight::Semibold, b, room + 1.0);
            // Toujours au moins une courbe.
            if resp.clicked() && (!on || st.shown.iter().filter(|s| **s).count() > 1) {
                st.shown[i] = !on;
                ui.ctx.request_relayout();
            }
            x = c.right() + 8.0;
        }
        let shown: Vec<_> = lines.into_iter().zip(st.shown).filter(|(_, on)| *on).map(|(l, _)| l).collect();
        chart::plain(ui, "trend", &shown, Unit::Percent, 236.0);
    });
}

fn connected(ui: &mut Ui, app: &AppState) -> Option<Page> {
    let inv = app.inventory.as_deref();
    let find = |c: Category| {
        inv?.devices.iter().find(|d| d.presence != Presence::Disconnected && !app.device_hidden(d) && app.device_category(d) == c)
    };
    // Un récepteur sans fil se déclare souris et clavier à la fois : sans souris reconnue, c'est lui le plus probable.
    let device = |c: Category| match find(c).or_else(|| find(Category::Receiver).filter(|_| c == Category::Mouse)) {
        Some(d) => [
            app.device_name(d).to_string(),
            format::connection(app.device_connection(d)).into(),
            d.battery.value.map_or(String::new(), |b| format!("{} % de batterie", format::number(b, 0))),
        ],
        None => [format::category(c).into(), if inv.is_some() { "Aucun appareil identifié" } else { "Lecture…" }.into(), String::new()],
    };
    let screen = match inv.and_then(|i| i.displays.iter().find(|d| d.primary).or(i.displays.first())) {
        Some(d) => [app.display_name(d).to_string(), format!("{} × {}", d.width, d.height), format::metric(&d.refresh)],
        None => ["Écran principal".into(), if inv.is_some() { "Aucun écran identifié" } else { "Lecture…" }.into(), String::new()],
    };
    let cells = [
        (Icon::Keyboard, Page::Devices, device(Category::Keyboard)),
        (Icon::Mouse, Page::Devices, device(Category::Mouse)),
        (Icon::Desktop, Page::Displays, screen),
    ];
    let mut go = None;
    let all = kit::panel_action(ui, Icon::Devices, "Espace connecté", Some("Voir les appareils"), |ui| {
        let r = ui.allocate(vec2(ui.available_width(), 74.0));
        let w = (r.width() + 24.0) / 3.0;
        for (i, (icon, page, [name, a, b])) in cells.into_iter().enumerate() {
            let c = rect(r.left() + i as f32 * w, r.top(), w - 24.0, r.height());
            let zone = c.expand2(vec2(8.0, 4.0));
            let (resp, h) = clickable(ui, ("connected", i), zone, &format!("{name}. {a}. {b}"), 14.0);
            ui.painter().fill(zone, 14.0, Color::white(0.07 * h));
            ui.painter().icon(vec2(c.left() + 13.0, c.top() + 18.0), 26.0, icon, INK);
            let room = c.width() - 38.0;
            text(ui, c.min + vec2(38.0, 8.0), &name, 14.0, Weight::Semibold, INK, room);
            text(ui, c.min + vec2(38.0, 28.0), &a, 12.5, Weight::Regular, MUTED, room);
            text(ui, c.min + vec2(38.0, 46.0), &b, 12.5, Weight::Regular, FAINT, room);
            if resp.clicked() {
                go = Some(page);
            }
        }
    });
    go.or(all.then_some(Page::Devices))
}

/// Ligne cliquable : icône, nom, état à droite.
fn entry(ui: &mut Ui, icon: Icon, title: &str, detail: &str, to: Icon) -> bool {
    let r = ui.allocate(vec2(ui.available_width(), 38.0));
    let zone = r.expand2(vec2(8.0, 0.0));
    let (resp, h) = clickable(ui, title, zone, &format!("{title}. {detail}"), 12.0);
    let mut p = ui.painter();
    p.fill(zone, 12.0, Color::white(0.08 * h));
    p.icon(vec2(r.left() + 10.0, r.center().y), 18.0, icon, INK);
    p.icon(vec2(r.right() - 7.0, r.center().y), 13.0, to, FAINT.lerp(INK, h));
    let used = text(ui, vec2(r.left() + 32.0, r.center().y - 9.5), title, 14.0, Weight::Medium, INK, r.width() * 0.6);
    let room = r.width() - used - 68.0;
    let w = ui.layout_text(detail, &TextStyle::new(12.5)).size.x.min(room);
    text(ui, vec2(r.right() - 22.0 - w, r.center().y - 8.5), detail, 12.5, Weight::Regular, FAINT, w + 0.5);
    resp.clicked()
}

fn aside(ui: &mut Ui, app: &AppState) -> Option<Page> {
    let inv = app.inventory.as_deref();
    let live = app.live.as_deref();
    let mut go = None;
    kit::panel(ui, Icon::Sliders, "Réglages Windows", |ui| {
        ui.spacing = 2.0;
        ui.space(2.0);
        let wifi = inv.and_then(|i| i.wifi.value.as_ref()).map_or("Réseaux disponibles", |w| &w.ssid);
        let bluetooth = if inv.is_some_and(|i| i.bluetooth_present) { "Adaptateur détecté" } else { "Appareils et radio" };
        let vpn = inv
            .and_then(|i| i.vpn.value.as_ref()?.iter().find(|v| v.connected == Some(true)))
            .map_or("Profils et connexion".into(), |v| format!("{} connecté", v.name));
        for (icon, name, detail, target) in [
            (Icon::Wifi, "Wi-Fi", wifi, SettingsTarget::Wifi),
            (Icon::Bluetooth, "Bluetooth", bluetooth, SettingsTarget::Bluetooth),
            (Icon::Lock, "VPN", &vpn, SettingsTarget::Vpn),
            (Icon::Plane, "Mode avion", "Radios sans fil", SettingsTarget::Airplane),
        ] {
            if entry(ui, icon, name, detail, Icon::External) {
                app.core.send(Command::OpenSettings(target));
            }
        }
    });
    kit::panel(ui, Icon::Desktop, "Ce PC", |ui| {
        ui.spacing = 2.0;
        ui.space(4.0);
        kit::detail(ui, "Ordinateur", inv.map_or("—", |i| &i.system.hostname));
        kit::detail(ui, "Système", inv.map_or("—", |i| &i.system.os));
        kit::detail(ui, "Allumé depuis", &live.map_or("—".into(), |l| format::uptime(l.uptime)));
        ui.space(6.0);
        ui.separator();
        ui.space(4.0);
        let audio = live.and_then(|l| l.audio.value.as_ref());
        let muted = audio.is_some_and(|a| a.muted);
        let sound = audio.map_or(format::UNAVAILABLE.into(), |a| {
            if muted { format!("Muet · {}", a.name) } else { format!("{} % · {}", a.volume, a.name) }
        });
        if entry(ui, if muted { Icon::VolumeX } else { Icon::Volume }, "Audio", &sound, Icon::ChevronRight) {
            go = Some(Page::Audio);
        }
        let f = &app.focus;
        let left = f.deadline.filter(|_| f.running).map_or(f.remaining as i64, |d| (d - now()).max(0) / 1000);
        let left = (left + 59) / 60;
        let focus = if f.running {
            format!("{left} min restantes")
        } else if f.remaining < f.duration {
            format!("En pause, {left} min")
        } else {
            format!("Séance de {} min", f.duration / 60)
        };
        if entry(ui, Icon::Moon, "Concentration", &focus, Icon::ChevronRight) {
            go = Some(Page::Focus);
        }
        if entry(ui, Icon::Cpu, "Matériel", "Tous les composants", Icon::ChevronRight) {
            go = Some(Page::Hardware);
        }
    });
    go
}

/// Clics par nom, comme un lecteur d'écran, sans carte graphique. Sert aussi à l'historique et à la recherche.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::demo;
    use crate::ui::Shell;
    use rust_glass::headless::HeadlessSoftware;
    use rust_glass::input::Event;
    use std::sync::mpsc::Receiver;

    pub(crate) struct Robot {
        h: HeadlessSoftware,
        pub shell: Shell,
        pub sent: Receiver<Command>,
    }

    impl Robot {
        pub fn new(page: Page) -> Self {
            let (shell, sent) = demo::shell(page);
            let mut r = Self { h: HeadlessSoftware::new(1280, 1400), shell, sent };
            r.h.ctx.set_accessibility(true);
            r.step(&[]);
            r
        }
        pub fn step(&mut self, events: &[Event]) {
            for e in events.iter().map(std::slice::from_ref).chain(std::iter::repeat_n(&[][..], 30)) {
                self.h.step(&mut self.shell, 1.0 / 30.0, e);
            }
        }
        pub fn press(&mut self, name: &str) {
            let node = self.h.ctx.access_nodes().iter().rev().find(|n| n.label.starts_with(name));
            let at = node.unwrap_or_else(|| panic!("« {name} » introuvable")).rect.center();
            self.step(&[Event::PointerMoved(at)]);
            self.step(&[Event::PointerDown, Event::PointerUp]);
        }
    }

    #[test]
    fn les_mesures_ouvrent_leur_page() {
        for (name, page) in [("Stockage libre", Page::Storage), ("Audio. ", Page::Audio), ("OLED", Page::Displays)] {
            let mut r = Robot::new(Page::Overview);
            r.press(name);
            assert_eq!(r.shell.app.prefs.page, page, "{name}");
        }
    }

    #[test]
    fn les_acces_rapides_ouvrent_windows() {
        let mut r = Robot::new(Page::Overview);
        r.press("Mode avion");
        assert_eq!(r.sent.try_iter().last(), Some(Command::OpenSettings(SettingsTarget::Airplane)));
    }

    #[test]
    fn une_courbe_reste_toujours_affichee() {
        let mut r = Robot::new(Page::Overview);
        // Les pastilles viennent après les mesures du haut : la dernière du même nom est la bonne.
        for name in ["Processeur : ", "Graphiques : ", "Mémoire : "] {
            r.press(name);
        }
        assert_eq!(r.shell.pages.overview.shown, [false, false, true]);
    }

    /// Le pire cas : textes sans espace, valeurs énormes, rien, et une petite fenêtre.
    pub(crate) fn extreme(shell: &mut Shell) {
        let long = "Périphériqueaunomtrèslong".repeat(6);
        shell.app.prefs.monitor_names.insert("DISPLAY1".into(), "Écran".repeat(30));
        if let Some(i) = &mut shell.app.inventory {
            i.cpu.model = long.clone();
            i.system.hostname = long.clone();
            i.devices[0].name = long.clone();
            i.volumes = (0..30).map(|n| Volume { total: 1 << 50, free: 1 << (20 + n), ..i.volumes[0].clone() }).collect();
            if let Some(w) = &mut i.wifi.value {
                w.ssid = long.clone();
            }
        }
        if let Some(l) = &mut shell.app.live {
            l.gpus[0].name = long.clone();
            l.per_core = vec![100.0; 128];
            if let Some(a) = &mut l.audio.value {
                a.name = long;
            }
        }
        for (i, s) in shell.app.history.iter_mut().enumerate() {
            s.network[0].download.value = Some(1.2e12);
            s.gpus[0].temperature.value = None;
            if i < 60 {
                s.timestamp -= 240_000;
            }
        }
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_extremes() {
        for (page, name) in [(Page::Overview, "Accueil"), (Page::Performance, "Performances"), (Page::History, "Historique")] {
            for (w, h) in [(1280, 1900), (900, 2400)] {
                demo::capture(&mut demo::shell(page).0, w, h, &format!("{name} long {w}"), |_, _| {});
                demo::capture(&mut demo::shell(page).0, w, h, &format!("{name} extrême {w}"), |_, s| extreme(s));
            }
            demo::capture(&mut demo::shell(page).0, 1280, 1000, &format!("{name} vide"), |_, s| {
                s.app.inventory = None;
                s.app.live = None;
                s.app.history.clear();
            });
        }
        demo::capture(&mut demo::shell(Page::Performance).0, 1280, 820, "Performances 2 cartes", |_, s| {
            let live = s.app.live.as_mut().unwrap();
            live.gpus.push(GpuSample { id: "gpu-2".into(), name: "Carte graphique intégrée".into(), ..live.gpus[0].clone() });
        });
        demo::capture(&mut demo::shell(Page::History).0, 1280, 820, "Historique effacer", |_, s| {
            s.app.prefs.history = true;
            s.pages.history.clearing = true;
        });
        // Une heure à une mesure par seconde : la réduction doit garder l'interface rapide.
        demo::capture(&mut demo::shell(Page::History).0, 1280, 820, "Historique 3600", |h, s| {
            s.pages.history.period = 3;
            let end = s.app.history.last().unwrap().timestamp;
            s.app.history = (0..3600).map(|i| LiveSample { timestamp: end - (3599 - i as i64) * 1000, ..demo::live(i, 0) }).collect();
            h.settle(s, 0.5);
            println!("3600 mesures : {:.2} ms d'interface", h.info.ui_ms);
        });
        demo::capture(&mut demo::shell(Page::Overview).0, 1280, 820, "Accueil survol", |h, s| {
            h.step(s, 0.02, &[Event::PointerMoved(vec2(560.0, 480.0))]);
        });
    }
}
