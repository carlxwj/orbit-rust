//! Réglages Windows : effet, risque, et retour à l'état d'avant.
use crate::core::Command;
use crate::tweaks::ALL;
use crate::ui::kit;
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

pub fn show(ui: &mut Ui, app: &mut AppState) {
    if !app.tweaks.asked && !app.tweaks.busy {
        app.tweaks.asked = true;
        change(app, Vec::new());
    }
    let ready = !app.tweaks.busy && !app.tweaks.restoring;
    kit::panel(ui, Icon::Shield, "Avant de commencer", |ui| {
        kit::body(
            ui,
            "Orbit note chaque réglage avant de le changer : l’éteindre remet ce qu’il y avait. Un point de restauration protège en plus tout Windows.",
        );
        let off: Vec<_> = ALL.iter().filter(|t| app.tweaks.states.get(t.id).is_some_and(|s| !s.on)).map(|t| (t.id, true)).collect();
        let ours: Vec<_> = app.tweaks.states.iter().filter(|(_, s)| s.ours).map(|(id, _)| (*id, false)).collect();
        let restore = |ui: &mut Ui, app: &mut AppState| {
            ui.add_enabled(ready, |ui| {
                let label = if app.tweaks.restoring { "Création en cours…" } else { "Créer un point de restauration" };
                if ui.add(Button::new(label).icon(Icon::Shield)).clicked() {
                    app.tweaks.restoring = true;
                    app.core.send(Command::RestorePoint);
                }
            });
        };
        let all = |ui: &mut Ui, app: &mut AppState| {
            ui.add_enabled(ready && !off.is_empty(), |ui| {
                if ui.add(Button::new("Tout activer").icon(Icon::Check)).clicked() {
                    change(app, off.clone());
                }
            });
            ui.add_enabled(ready && !ours.is_empty(), |ui| {
                if ui.add(Button::new("Tout annuler").icon(Icon::Close)).clicked() {
                    change(app, ours.clone());
                }
            });
        };
        if ui.available_width() < 600.0 {
            ui.horizontal(|ui| restore(ui, app));
            ui.horizontal(|ui| all(ui, app));
        } else {
            ui.horizontal(|ui| {
                restore(ui, app);
                all(ui, app);
            });
        }
    });
    for list in ALL.chunk_by(|a, b| a.group == b.group) {
        ui.card(|ui| {
            kit::line(ui, list[0].group, 15.0, Weight::Semibold, INK);
            for t in list {
                let state = app.tweaks.states.get(t.id).copied();
                let mut text = format!("{}\nRisque : {}", t.effect, t.risk);
                if state.is_none() && !app.tweaks.busy {
                    text += "\nÉtat non disponible.";
                } else if state.is_some_and(|s| s.ours) {
                    text += "\nActivé par Orbit.";
                }
                let mut on = state.is_some_and(|s| s.on);
                ui.add_enabled(ready && state.is_some(), |ui| {
                    if kit::switch(ui, t.title, &text, &mut on) {
                        change(app, vec![(t.id, on)]);
                    }
                });
            }
        });
    }
    kit::note(ui, "« Tout annuler » ne touche qu’aux réglages activés par Orbit. Ceux qui l’étaient déjà restent en place.");
}

fn change(app: &mut AppState, changes: Vec<(&'static str, bool)>) {
    // Visible tout de suite ; le cœur renvoie ensuite l'état réel.
    for (id, on) in &changes {
        if let Some(s) = app.tweaks.states.get_mut(id) {
            s.on = *on;
        }
    }
    app.tweaks.busy = true;
    app.core.send(Command::Tweaks(changes));
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Event;
    use crate::demo;
    use crate::model::Page;
    use crate::tweaks::{State, States};

    /// Un réglage sur deux actif, un sur quatre par Orbit.
    fn states() -> States {
        ALL.iter().enumerate().map(|(i, t)| (t.id, State { on: i % 2 == 0, ours: i % 4 == 0 })).collect()
    }

    #[test]
    fn active_annule_et_attend_la_reponse() {
        let mut p = Probe::new(Page::Optimize, |_| {});
        p.click("Mode Jeu");
        assert_eq!(p.commands(), [Command::Tweaks(vec![])], "rien ne change avant la première lecture");
        p.receive(Event::Tweaks(states()));
        p.wait(5);
        p.click("Mode Jeu");
        p.click("Mode Jeu");
        assert_eq!(p.commands(), [Command::Tweaks(vec![("game-mode", false)])], "une demande à la fois");
        p.receive(Event::Tweaks(states()));
        p.wait(5);
        p.click("Tout annuler");
        let ours = p.commands();
        assert!(matches!(&ours[..], [Command::Tweaks(c)] if c.len() == 3 && c.iter().all(|c| !c.1)), "{ours:?}");
        p.receive(Event::Tweaks(states()));
        p.wait(5);
        p.click("Créer un point de restauration");
        p.click("Tout activer");
        assert_eq!(p.commands(), [Command::RestorePoint], "les réglages attendent le point de restauration");
        p.receive(Event::RestorePoint);
        p.wait(5);
        p.click("Tout activer");
        assert!(matches!(&p.commands()[..], [Command::Tweaks(c)] if c.len() == 5 && c.iter().all(|c| c.1)));
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_optimisation() {
        for (w, h) in [(1280, 1500), (1280, 820), (640, 480)] {
            demo::capture(&mut demo::shell(Page::Optimize).0, w, h, &format!("Optimisation réglée {w}x{h}"), |h, s| {
                s.app.apply(&mut h.ctx, Event::Tweaks(states()));
            });
        }
    }
}
