//! Les cartes réseau, le Wi-Fi, le Bluetooth et les VPN.
use super::hardware::{links, pairs, percent, reason};
use crate::format::{self, rate};
use crate::model::*;
use crate::ui::chart::{Series, Unit, chart};
use crate::ui::kit::{self, round_button, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {}

/// Somme des débits connus ; absente si aucune carte n'en donne.
fn total(live: Option<&LiveSample>, f: fn(&NetworkSample) -> &Metric<f64>) -> Option<f64> {
    live?.network.iter().filter_map(|n| f(n).value).reduce(|a, b| a + b)
}

/// Vitesse de liaison, en bits par seconde.
fn link_speed(bits: u64) -> String {
    // Windows met tous les bits à 1 quand il ne connaît pas la vitesse.
    match bits {
        0 | u64::MAX => "Vitesse inconnue".into(),
        b if b >= 1_000_000_000 => format!("{} Gbit/s", format::number(b as f64 / 1e9, 1)),
        b => format!("{} Mbit/s", format::number(b as f64 / 1e6, 1)),
    }
}

pub fn show(ui: &mut Ui, app: &mut AppState, _: &mut State) {
    let live = app.live.as_deref();
    kit::panel(ui, Icon::Wave, "Activité réseau", |ui| {
        ui.grid(2, 20.0, |ui, c| {
            let (icon, label, color, value) = if c == 0 {
                (Icon::ArrowDown, "Réception", Series::Download.color(), total(live, |n| &n.download))
            } else {
                (Icon::ArrowUp, "Envoi", Series::Upload.color(), total(live, |n| &n.upload))
            };
            let r = ui.allocate(vec2(ui.available_width(), 56.0));
            ui.painter().icon(vec2(r.left() + 9.0, r.top() + 10.0), 16.0, icon, color);
            text(ui, r.min + vec2(24.0, 1.0), label, 13.5, Weight::Regular, MUTED, r.width() - 24.0);
            text(ui, r.min + vec2(0.0, 22.0), &rate(value), 26.0, Weight::Bold, INK, r.width());
        });
        chart(ui, "network", &app.history, 0, &[Series::Download, Series::Upload], Unit::BytesPerSecond, 200.0);
    });
    let Some(inv) = app.inventory.as_deref() else {
        kit::empty(ui, "Lecture de vos connexions…", "", true);
        return;
    };
    kit::panel(ui, Icon::Network, "Cartes réseau actives", |ui| {
        if inv.adapters.is_empty() {
            kit::empty(ui, "Aucune carte réseau active", "", false);
        }
        for (i, a) in inv.adapters.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            adapter(ui, a, live.and_then(|l| l.network.iter().find(|n| n.id == a.id)));
        }
        if !inv.adapters.is_empty() {
            kit::note(ui, "Après une nouvelle connexion, le débit apparaît à la deuxième mesure.");
        }
    });
    kit::tiles(ui, 296.0, 3, 3, |ui, i| match i {
        0 => wifi(ui, &inv.wifi),
        1 => kit::panel(ui, Icon::Bluetooth, "Bluetooth", |ui| {
            kit::detail(ui, "Adaptateur", if inv.bluetooth_present { "Détecté" } else { "Non détecté" });
            kit::note(ui, "Un adaptateur détecté peut être éteint : son interrupteur est dans les paramètres Windows.");
        }),
        _ => vpn(ui, &inv.vpn),
    });
    links(
        ui,
        app,
        &[
            ("Réseau", SettingsTarget::Network),
            ("Wi-Fi", SettingsTarget::Wifi),
            ("Bluetooth", SettingsTarget::Bluetooth),
            ("VPN", SettingsTarget::Vpn),
        ],
    );
}

fn adapter(ui: &mut Ui, a: &Adapter, now: Option<&NetworkSample>) {
    let head = ui.allocate(vec2(ui.available_width(), 42.0));
    let wireless = ["wi-fi", "wifi", "wireless", "sans fil"].iter().any(|w| a.kind.to_lowercase().contains(w));
    ui.painter().icon(vec2(head.left() + 13.0, head.center().y), 24.0, if wireless { Icon::Wifi } else { Icon::Network }, MUTED);
    let speed = link_speed(a.speed);
    let w = ui.layout_text(&speed, &TextStyle::new(13.5).weight(Weight::Medium)).size.x;
    text(ui, vec2(head.right() - w, head.top() + 3.0), &speed, 13.5, Weight::Medium, MUTED, w + 1.0);
    let x = head.left() + 40.0;
    text(ui, vec2(x, head.top() + 1.0), format::or_unavailable(&a.name), 15.0, Weight::Semibold, INK, head.right() - w - 16.0 - x);
    let about: Vec<&str> = [a.kind.as_str(), &a.status].into_iter().filter(|t| !t.trim().is_empty()).collect();
    text(ui, vec2(x, head.top() + 22.0), &about.join(" · "), 13.0, Weight::Regular, MUTED, head.right() - w - 16.0 - x);
    pairs(ui, &[("Réception", rate(now.and_then(|n| n.download.value))), ("Envoi", rate(now.and_then(|n| n.upload.value)))]);
    if a.ipv4.is_empty() {
        kit::detail(ui, "Adresse IPv4 locale", "");
    }
    for ip in &a.ipv4 {
        let r = ui.allocate(vec2(ui.available_width(), 28.0));
        text(ui, r.min + vec2(0.0, 5.0), "Adresse IPv4 locale", 13.5, Weight::Regular, MUTED, r.width() * 0.5);
        let w = ui.layout_text(ip, &TextStyle::new(13.5).weight(Weight::Medium)).size.x;
        text(ui, vec2(r.right() - 38.0 - w, r.top() + 5.0), ip, 13.5, Weight::Medium, INK, w + 1.0);
        let copy = rect(r.right() - 28.0, r.top(), 28.0, 28.0);
        if round_button(ui, ("copy", &a.id, ip), copy, Icon::Copy, "Copier l’adresse") {
            ui.ctx.copy_text(ip.as_str());
            ui.ctx.toast(Some(Icon::Check), "Adresse copiée");
        }
    }
}

fn wifi(ui: &mut Ui, w: &Metric<WifiInfo>) {
    kit::panel(ui, Icon::Wifi, "Wi-Fi", |ui| match &w.value {
        Some(w) => {
            ui.space(6.0);
            ui.spacing = 5.0;
            kit::detail(ui, "Réseau", &w.ssid);
            kit::detail(ui, "Signal", &percent(Some(w.signal)));
            kit::detail(ui, "Bande", &w.band);
            kit::detail(ui, "Réception max.", &format!("{} Mbit/s", format::number(w.rx, 1)));
            kit::detail(ui, "Envoi max.", &format!("{} Mbit/s", format::number(w.tx, 1)));
        }
        None if matches!(w.state, MetricState::PermissionRequired | MetricState::Error) => {
            kit::detail(ui, "État", &reason(w.state));
            kit::note(ui, "Windows demande parfois l’accès à la localisation pour donner le nom du réseau.");
        }
        None => kit::body(ui, "Aucun réseau Wi-Fi connecté."),
    });
}

fn vpn(ui: &mut Ui, v: &Metric<Vec<VpnProfile>>) {
    kit::panel(ui, Icon::Shield, "VPN de Windows", |ui| {
        match v.value.as_deref() {
            Some([]) => kit::body(ui, "Aucun profil VPN enregistré."),
            Some(list) => {
                for p in list {
                    let state = match p.connected {
                        Some(true) => "Connecté",
                        Some(false) => "Non connecté",
                        None => "État inconnu",
                    };
                    kit::detail(ui, &p.name, state);
                }
            }
            None => kit::body(ui, "Les profils VPN ne sont pas accessibles."),
        }
        kit::note(ui, "Un VPN installé par une autre application peut ne pas figurer ici.");
    });
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Command;
    use crate::demo;

    #[test]
    fn debit_total_absent_sans_mesure() {
        let mut l = demo::live(1, 1000);
        l.network[0].download = Metric::new(Some(10.0), "x");
        l.network.push(NetworkSample { download: Metric::new(None, "x"), ..l.network[0].clone() });
        assert_eq!(total(Some(&l), |n| &n.download), Some(10.0));
        l.network.remove(0);
        assert_eq!(total(Some(&l), |n| &n.download), None);
        assert_eq!(total(None, |n| &n.download), None);
    }

    #[test]
    fn vitesses() {
        assert_eq!(link_speed(2_500_000_000), "2,5 Gbit/s");
        assert_eq!(link_speed(866_000_000), "866 Mbit/s");
        assert_eq!(link_speed(u64::MAX), "Vitesse inconnue");
    }

    #[test]
    fn copie_et_liens() {
        let mut p = Probe::new(Page::Network, |_| {});
        p.click("Copier l’adresse");
        assert!(p.commands().is_empty(), "l'adresse ne quitte pas l'interface");
        p.click("VPN");
        assert_eq!(p.commands(), [Command::OpenSettings(SettingsTarget::Vpn)]);
    }
}
