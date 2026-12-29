//! Réglages d'Orbit.
use crate::core::Command;
use crate::model::*;
use crate::ui::kit::{self, GAP, clickable, panel, setting, switch, text};
use crate::ui::state::AppState;
use crate::ui::theme::{self, *};
use rust_glass::context::HostCommand;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {
    reset: bool,
}

const INTERVALS: [u32; 4] = [1000, 3000, 5000, 10000];
const ACCENTS: [(Accent, &str); 3] = [(Accent::Graphite, "Graphite"), (Accent::Sand, "Sable"), (Accent::Lavender, "Lavande")];

/// Demande avant d'effacer. À appeler à chaque image, même fermée.
pub(super) fn confirm(ctx: &mut Context, key: &str, open: &mut bool, title: &str, message: &str, yes: &str) -> bool {
    // `alert` écrit en blanc sur la teinte, illisible sur les nôtres : un rouge sombre le temps du dialogue.
    let accent = std::mem::replace(&mut ctx.theme.accent, Color::hex(0xB23A34));
    let picked = alert(ctx, Id::new(key), open, title, message, &["Annuler", yes]);
    ctx.theme.accent = accent;
    picked == Some(1)
}

fn toggle(ui: &mut Ui, app: &mut AppState, title: &str, description: &str, field: fn(&mut Preferences) -> &mut bool) {
    let mut on = *field(&mut app.prefs);
    if switch(ui, title, description, &mut on) {
        app.edit(|p| *field(p) = on);
    }
}

fn accents(ui: &mut Ui, app: &mut AppState) {
    let r = ui.allocate(vec2(ui.available_width(), 20.0));
    text(ui, r.min, "Teinte", 14.0, Weight::Medium, INK, r.width());
    ui.grid(3, 8.0, |ui, i| {
        let (accent, name) = ACCENTS[i];
        let selected = app.prefs.accent == accent;
        let r = ui.allocate(vec2(ui.available_width(), 40.0));
        let label = format!("Teinte {name}{}", if selected { ", choisie" } else { "" });
        let (resp, h) = clickable(ui, ("accent", i), r, &label, 12.0);
        let mut p = ui.painter();
        p.fill(r, 12.0, Color::white(if selected { 0.14 } else { 0.05 + 0.06 * h }));
        if selected {
            p.stroke(r.shrink(0.75), 12.0, 1.5, INK);
        }
        let dot = Rect::from_center_size(vec2(r.left() + 20.0, r.center().y), vec2(20.0, 20.0));
        p.fill(dot, Corner::Capsule, theme::accent(accent));
        if selected {
            p.icon(dot.center(), 13.0, Icon::Check, NIGHT);
        }
        let weight = if selected { Weight::Semibold } else { Weight::Medium };
        text(ui, vec2(r.left() + 38.0, r.top() + 10.5), name, 13.5, weight, if selected { INK } else { MUTED }, r.width() - 44.0);
        if resp.clicked() && !selected {
            app.edit(|p| p.accent = accent);
        }
    });
}

fn left(ui: &mut Ui, app: &mut AppState) {
    panel(ui, Icon::Palette, "Apparence", |ui| {
        accents(ui, app);
        toggle(ui, app, "Transparence", "Un verre plus dense et un fond uni si c’est désactivé.", |p| &mut p.transparency);
        toggle(ui, app, "Réduire les animations", "Les mouvements deviennent courts et sans rebond.", |p| &mut p.reduced_motion);
        toggle(ui, app, "Affichage compact", "Les mêmes informations, plus serrées.", |p| &mut p.compact);
    });
    panel(ui, Icon::Wave, "Mesures", |ui| {
        setting(ui, "Intervalle", "Le temps entre deux mesures, en secondes.", 196.0, |ui| {
            let mut i = INTERVALS.iter().position(|n| *n == app.prefs.interval).unwrap_or(1);
            // Place réservée d'abord : dans une ligne alignée à droite, `Segmented` se réduirait à presque rien.
            let r = ui.allocate(vec2(196.0, 36.0));
            if ui.in_rect("interval", r, |ui| ui.add(Segmented::new(&mut i, &["1", "3", "5", "10"]).width(196.0))).changed() {
                app.edit(|p| p.interval = INTERVALS[i.min(3)]);
            }
        });
        toggle(ui, app, "Économie en arrière-plan", "Une mesure par minute quand la fenêtre est cachée. Aucune pendant la veille.", |p| {
            &mut p.background_eco
        });
        toggle(ui, app, "Afficher les températures", "Seulement si un capteur les donne.", |p| &mut p.temperatures);
        toggle(ui, app, "Informations avancées", "Montre d’où vient chaque donnée et ce qui n’a pas pu être lu.", |p| &mut p.advanced);
        toggle(
            ui,
            app,
            "Conserver l’historique",
            "Une heure et 1 200 mesures au plus, sur ce PC. Désactiver efface les mesures enregistrées.",
            |p| &mut p.history,
        );
    });
    panel(ui, Icon::Moon, "Concentration", |ui| {
        toggle(ui, app, "Notification de fin", "Windows peut la masquer selon ses propres réglages.", |p| &mut p.notifications);
        toggle(
            ui,
            app,
            "Conserver les sessions terminées",
            "100 sessions au plus, sur ce PC. Désactiver efface celles qui sont enregistrées.",
            |p| &mut p.focus_history,
        );
    });
}

fn right(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    panel(ui, Icon::Window, "Démarrage et fermeture", |ui| {
        toggle(ui, app, "Lancer Orbit avec Windows", "Sans droits administrateur.", |p| &mut p.start_at_login);
        toggle(ui, app, "Démarrer discrètement", "Avec Windows, Orbit s’ouvre dans la zone de notification.", |p| &mut p.start_minimized);
        toggle(ui, app, "Garder Orbit à la fermeture", "Le bouton Fermer range Orbit dans la zone de notification.", |p| {
            &mut p.close_to_tray
        });
        if ui.add(Button::new("Quitter complètement Orbit").icon(Icon::Close)).clicked() {
            app.core.send(Command::Shutdown);
            ui.ctx.host_commands.push(HostCommand::Close);
        }
    });
    panel(ui, Icon::Keyboard, "Périphériques", |ui| {
        kit::body(ui, "Noms, images, favoris et appareils masqués se règlent sur la page Périphériques.");
        if ui.add(Button::new("Ouvrir Périphériques").icon(Icon::Keyboard)).clicked() {
            app.navigate(Page::Devices);
            ui.ctx.request_relayout();
        }
        kit::note(ui, "Certains appareils ne donnent pas leur batterie à Windows. Une mesure absente ne veut pas dire une batterie vide.");
    });
    panel(ui, Icon::Shield, "Confidentialité", |ui| {
        kit::body(
            ui,
            "Matériel, images et préférences restent sur votre ordinateur. Seule la page Installation va sur Internet, par winget, quand vous le demandez.",
        );
        kit::detail(ui, "Langue", "Français");
        setting(ui, "Effacer les données d’Orbit", "Préférences, images choisies et historiques.", 156.0, |ui| {
            if ui.add(Button::new("Réinitialiser…").icon(Icon::Trash)).clicked() {
                st.reset = true;
            }
        });
    });
    panel(ui, Icon::Info, "À propos", |ui| {
        kit::detail(ui, "Orbit 4.0, écrit en Rust", concat!("Version ", env!("CARGO_PKG_VERSION")));
        kit::note(
            ui,
            "L’application n’est pas signée numériquement. Elle fonctionne sans Internet. Les capteurs et les batteries \
             lisibles dépendent du matériel et de ses pilotes.",
        );
    });
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    if ui.available_width() >= 860.0 {
        let spacing = ui.spacing;
        ui.grid(2, GAP, |ui, c| {
            ui.spacing = spacing;
            if c == 0 { left(ui, app) } else { right(ui, app, st) }
        });
    } else {
        left(ui, app);
        right(ui, app, st);
    }
    let message = "Les préférences, les images choisies et les historiques seront effacés. Les réglages de Windows ne changent pas.";
    if confirm(ui.ctx, "reset orbit", &mut st.reset, "Réinitialiser Orbit ?", message, "Réinitialiser") {
        app.core.send(Command::Reset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn reglages_quitter_et_reinitialiser() {
        let (mut s, rx) = demo::shell(Page::Settings);
        let mut screen = crate::ui::pages::diagnostics::Screen::new(1280, 1000);
        screen.click(&mut s, "Teinte Sable");
        assert_eq!(s.app.prefs.accent, Accent::Sand);
        screen.click(&mut s, "Conserver l’historique");
        assert!(s.app.prefs.history);
        assert_eq!(rx.try_iter().filter(|c| matches!(c, Command::Preferences(_))).count(), 2);
        screen.click(&mut s, "Réinitialiser…");
        assert!(rx.try_recv().is_err(), "rien n'est effacé avant la confirmation");
        screen.click(&mut s, "Réinitialiser");
        assert_eq!(rx.try_recv(), Ok(Command::Reset));
        screen.click(&mut s, "Quitter complètement Orbit");
        assert_eq!(rx.try_recv(), Ok(Command::Shutdown));
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn capture_reinitialisation() {
        let (mut s, _rx) = demo::shell(Page::Settings);
        s.app.prefs.accent = Accent::Lavender;
        demo::capture(&mut s, 900, 2050, "g settings entier", |_, _| {});
        demo::capture(&mut s, 900, 620, "g settings alerte", |_, s| s.pages.settings.reset = true);
    }
}
