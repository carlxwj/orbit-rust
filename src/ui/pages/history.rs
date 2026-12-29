//! Historique : les mesures gardées en mémoire et leur enregistrement facultatif.
use crate::core::{Command, ExportFormat};
use crate::model::now;
use crate::ui::chart::{self, Series, Unit};
use crate::ui::kit::{self, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

const MINUTES: [i64; 4] = [5, 15, 30, 60];
const METRICS: [Series; 4] = [Series::Cpu, Series::Gpu, Series::Ram, Series::Disk];

pub struct State {
    pub(super) period: usize,
    metric: usize,
    /// La demande de confirmation est ouverte.
    pub(super) clearing: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { period: 1, metric: 0, clearing: false }
    }
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    kit::panel(ui, Icon::Wave, "Explorer les mesures", |ui| {
        ui.space(2.0);
        let r = ui.allocate(vec2(ui.available_width(), 34.0));
        ui.in_rect("metric", r, |ui| {
            let s = ui.add(Segmented::new(&mut st.metric, &METRICS.map(Series::label)).fit().width(r.width().min(420.0)));
            ui.ctx.access_label(s.id, "Mesure");
        });
        // Trop étroit pour deux sélecteurs côte à côte : la période passe dessous.
        let w = (r.width() - 432.0).min(300.0);
        let r = if w >= 240.0 { Rect { min: vec2(r.right() - w, r.top()), max: r.max } } else { ui.allocate(vec2(300.0, 34.0)) };
        ui.in_rect("period", r, |ui| {
            let s = ui.add(Segmented::new(&mut st.period, &["5 min", "15 min", "30 min", "1 h"]).width(r.width()));
            ui.ctx.access_label(s.id, "Période");
        });
        let samples = chart::since(&app.history, now(), MINUTES[st.period.min(3)] * 60_000);
        let line = METRICS[st.metric.min(3)].line(samples, 0);
        let stats = line.stats();
        let missing = line.points.iter().filter(|p| p.1.is_none()).count();
        ui.space(4.0);
        ui.grid(4, 16.0, |ui, i| {
            let (label, value) = match i {
                0 => ("Minimum", Unit::Percent.show(stats.map(|s| s.0))),
                1 => ("Moyenne", Unit::Percent.show(stats.map(|s| s.1))),
                2 => ("Maximum", Unit::Percent.show(stats.map(|s| s.2))),
                _ => ("Mesures", crate::format::number((line.points.len() - missing) as f64, 0)),
            };
            let r = ui.allocate(vec2(ui.available_width(), 50.0));
            text(ui, r.min, label, 13.0, Weight::Regular, MUTED, r.width());
            let used = text(ui, r.min + vec2(0.0, 18.0), &value, 24.0, Weight::Bold, INK, r.width());
            if i == 3 && missing > 0 {
                let t = format!("+ {missing} inconnue{}", if missing > 1 { "s" } else { "" });
                text(ui, r.min + vec2(used + 8.0, 29.0), &t, 12.5, Weight::Regular, FAINT, r.width() - used - 8.0);
            }
        });
        if samples.is_empty() && !app.history.is_empty() {
            kit::empty(ui, "Aucune mesure sur cette période", "Choisissez une période plus longue.", false);
        } else {
            chart::plain(ui, "history", &[line], Unit::Percent, 280.0);
        }
    });

    kit::panel(ui, Icon::Disk, "Conservation", |ui| {
        let mut on = app.prefs.history;
        let t = "Une heure de mesures au plus (1 200 points), sur ce PC uniquement. Désactiver l’option efface le fichier existant.";
        if kit::switch(ui, "Enregistrer l’historique sur ce PC", t, &mut on) {
            app.edit(|p| p.history = on);
        }
        ui.separator();
        ui.space(2.0);
        let empty = app.history.is_empty();
        ui.horizontal(|ui| {
            ui.add_enabled(app.prefs.history && !empty, |ui| {
                for (label, format) in [("Exporter en JSON", ExportFormat::Json), ("Exporter en CSV", ExportFormat::Csv)] {
                    if ui.add(Button::new(label).icon(Icon::Download)).clicked() {
                        app.core.send(Command::HistoryExport(format));
                    }
                }
            });
            ui.add_enabled(!empty, |ui| {
                if ui.add(Button::new("Effacer…").icon(Icon::Trash)).clicked() {
                    st.clearing = true;
                }
            });
        });
        if !app.prefs.history {
            kit::note(
                ui,
                "L’historique est désactivé : les mesures ci-dessus restent en mémoire et disparaissent à la fermeture d’Orbit. \
                 Activez l’enregistrement pour les garder et les exporter.",
            );
        }
    });

    let message = "Les mesures en mémoire et le fichier enregistré seront supprimés. Vos préférences ne changent pas.";
    if super::settings::confirm(ui.ctx, "history-clear", &mut st.clearing, "Effacer l’historique ?", message, "Effacer") {
        app.core.send(Command::HistoryClear);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Page;
    use crate::ui::pages::overview::tests::Robot;

    #[test]
    fn effacer_demande_confirmation() {
        let mut r = Robot::new(Page::History);
        r.press("Effacer…");
        assert!(r.shell.pages.history.clearing);
        assert_eq!(r.sent.try_iter().last(), None);
        r.press("Annuler");
        assert_eq!(r.sent.try_iter().last(), None);
        r.press("Effacer…");
        r.press("Effacer");
        assert_eq!(r.sent.try_iter().last(), Some(Command::HistoryClear));
    }

    #[test]
    fn exporter_seulement_si_l_historique_est_enregistre() {
        let mut r = Robot::new(Page::History);
        r.press("Exporter en CSV");
        assert_eq!(r.sent.try_iter().last(), None);
        r.press("Enregistrer l’historique");
        assert!(r.shell.app.prefs.history);
        r.press("Exporter en CSV");
        assert_eq!(r.sent.try_iter().last(), Some(Command::HistoryExport(ExportFormat::Csv)));
    }
}
