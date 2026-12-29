//! Les volumes et les disques physiques, sans les confondre.
use super::hardware::{links, meter, pairs, percent, reading, reason};
use crate::core::Command;
use crate::format::{self, rate, size};
use crate::model::*;
use crate::ui::kit::{self, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {}

/// Part occupée, de 0 à 1 ; absente pour un volume de taille nulle.
fn usage(total: u64, free: u64) -> Option<f64> {
    (total > 0).then(|| total.saturating_sub(free) as f64 / total as f64)
}

/// Couleur de la barre et avertissement écrit.
fn level(usage: Option<f64>) -> (Color, &'static str) {
    match usage {
        Some(u) if u >= 0.95 => (RED, " · presque plein"),
        Some(u) if u >= 0.85 => (ORANGE, " · se remplit"),
        _ => (DISK, ""),
    }
}

/// « D: Jeux » : la lettre d'abord, pour rester lisible si le nom est coupé.
fn title(v: &Volume) -> String {
    let label = if v.label.trim().is_empty() { "Disque local" } else { &v.label };
    format!("{} {label}", v.id.trim_end_matches('\\'))
}

pub fn show(ui: &mut Ui, app: &mut AppState, _: &mut State) {
    let Some(inv) = app.inventory.as_deref() else {
        kit::empty(ui, "Lecture de vos disques…", "", true);
        return;
    };
    let volumes = &inv.volumes;
    if volumes.is_empty() {
        kit::panel(ui, Icon::Disk, "Volumes", |ui| kit::empty(ui, "Aucun volume accessible", "", false));
    } else {
        let total = volumes.iter().map(|v| v.total).fold(0, u64::saturating_add);
        let free = volumes.iter().map(|v| v.free).fold(0, u64::saturating_add);
        kit::panel(ui, Icon::Disk, "Espace total", |ui| {
            let r = ui.allocate(vec2(ui.available_width(), 38.0));
            let used = text(ui, r.min, &size(Some(free as f64)), 28.0, Weight::Bold, INK, r.width() * 0.5);
            let s = if volumes.len() > 1 { "s" } else { "" };
            let about = format!("libres sur {}, {} volume{s}", size(Some(total as f64)), volumes.len());
            text(ui, r.min + vec2(used + 10.0, 14.0), &about, 14.0, Weight::Regular, MUTED, r.width() - used - 10.0);
            meter(ui, "Espace total utilisé", usage(total, free).map(|u| u as f32), DISK);
        });
    }
    kit::tiles(ui, 296.0, 3, volumes.len(), |ui, i| volume(ui, app, &volumes[i]));
    kit::panel(ui, Icon::Layers, "Disques physiques", |ui| {
        if inv.disks.is_empty() {
            kit::empty(ui, "Disques physiques non accessibles", "Les volumes ci-dessus restent mesurés séparément.", false);
        }
        for (i, d) in inv.disks.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            disk(ui, d, app.prefs.temperatures);
        }
    });
    kit::panel(ui, Icon::Wave, "Activité en direct", |ui| {
        let live = app.live.as_deref();
        pairs(
            ui,
            &[
                ("Lecture", rate(live.and_then(|l| l.disk_read.value))),
                ("Écriture", rate(live.and_then(|l| l.disk_write.value))),
                ("Temps d’activité", reading(live.map(|l| &l.disk_activity))),
            ],
        );
    });
    links(ui, app, &[("Gérer le stockage", SettingsTarget::Storage), ("Assistant de stockage", SettingsTarget::Cleanup)]);
    kit::note(
        ui,
        "Orbit ne supprime aucun fichier. Le lien entre un volume et son disque n’est affiché que s’il est vérifié, \
         et la température dépend du pilote du disque.",
    );
}

fn volume(ui: &mut Ui, app: &AppState, v: &Volume) {
    if kit::panel_action(ui, Icon::Disk, &title(v), Some("Ouvrir"), |ui| {
        let used = usage(v.total, v.free);
        let (color, warning) = level(used);
        let r = ui.allocate(vec2(ui.available_width(), 50.0));
        text(ui, r.min, &size(Some(v.free as f64)), 24.0, Weight::Bold, INK, r.width());
        text(ui, r.min + vec2(0.0, 32.0), &format!("libres sur {}", size(Some(v.total as f64))), 13.0, Weight::Regular, MUTED, r.width());
        meter(ui, "Espace utilisé", used.map(|u| u as f32), color);
        let label = used.map_or("Taille inconnue".into(), |u| format!("{} utilisés{warning}", percent(Some(u * 100.0))));
        let tone = if warning.is_empty() { MUTED } else { color };
        kit::line(ui, &label, 13.0, Weight::Medium, tone);
        ui.spacing = 5.0;
        kit::detail(ui, "Format", &v.filesystem);
        kit::detail(ui, "Disque physique", &v.physical_id.as_ref().map_or(String::new(), |d| format!("Disque {d}")));
    }) {
        app.core.send(Command::OpenVolume(v.id.clone()));
    }
}

fn disk(ui: &mut Ui, d: &PhysicalDisk, heat: bool) {
    let head = ui.allocate(vec2(ui.available_width(), 42.0));
    ui.painter().icon(vec2(head.left() + 13.0, head.center().y), 24.0, Icon::Disk, MUTED);
    let x = head.left() + 40.0;
    text(ui, vec2(x, head.top() + 1.0), format::or_unavailable(&d.model), 15.0, Weight::Semibold, INK, head.right() - x);
    let about: Vec<&str> = [d.media.as_str(), &d.bus, &d.manufacturer].into_iter().filter(|t| !t.trim().is_empty() && *t != format::UNAVAILABLE).collect();
    text(
        ui,
        vec2(x, head.top() + 22.0),
        &format!("Disque {} · {}", d.id, about.join(" · ")),
        13.0,
        Weight::Regular,
        MUTED,
        head.right() - x,
    );
    let mut rows = vec![
        ("Capacité", d.capacity.map_or(String::new(), |c| size(Some(c as f64)))),
        ("Santé selon Windows", d.health.value.clone().unwrap_or_else(|| reason(d.health.state))),
        ("Volumes", d.volumes.iter().map(|v| v.trim_end_matches('\\')).collect::<Vec<_>>().join(", ")),
    ];
    // Une clé USB n'a pas de sonde : une ligne vide n'apprendrait rien.
    if heat && (d.temperature.value.is_some() || d.bus != "USB") {
        rows.push(("Température", reading(Some(&d.temperature))));
    }
    pairs(ui, &rows);
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::demo;

    #[test]
    fn niveaux_et_noms() {
        assert_eq!(usage(0, 0), None);
        assert_eq!(usage(100, 200), Some(0.0));
        assert_eq!(level(usage(100, 16)).1, "");
        assert_eq!(level(usage(100, 15)), (ORANGE, " · se remplit"));
        assert_eq!(level(usage(100, 5)), (RED, " · presque plein"));
        let mut v = demo::inventory().volumes.remove(0);
        assert_eq!(title(&v), "C: Windows");
        v.label = " ".into();
        assert_eq!(title(&v), "C: Disque local");
    }

    #[test]
    fn ouvre_le_bon_volume() {
        let mut p = Probe::new(Page::Storage, |s| s.app.inventory.as_mut().unwrap().volumes.truncate(2));
        p.click("Ouvrir");
        assert_eq!(p.commands(), [Command::OpenVolume("D:\\".into())]);
        p.click("Gérer le stockage");
        assert_eq!(p.commands(), [Command::OpenSettings(SettingsTarget::Storage)]);
    }
}
