//! Le profil Windows et l'image choisie pour Orbit.
use crate::core::Command;
use crate::model::*;
use crate::ui::kit::{self, avatar, clickable, line, panel};
use crate::ui::state::{AVATAR, AppState};
use crate::ui::theme::*;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {}

pub fn show(ui: &mut Ui, app: &mut AppState, _: &mut State) {
    let system = app.inventory.as_ref().map(|i| i.system.clone());
    let has_image = app.images.contains_key(AVATAR);
    ui.card(|ui| {
        ui.space(4.0);
        ui.horizontal(|ui| {
            let r = ui.allocate(vec2(96.0, 96.0));
            avatar(ui, r, app);
            let (resp, h) = clickable(ui, "photo", r, "Choisir une image de profil", 48.0);
            if h > 0.01 {
                let mut p = ui.painter();
                p.fill(r, Corner::Capsule, Color::black(0.5 * h));
                p.icon(r.center(), 26.0, Icon::Camera, INK.fade(h));
            }
            if resp.on_hover_text(ui, "Choisir une image").clicked() {
                app.core.send(Command::ChooseImage(ImageTarget::Avatar));
            }
            ui.space(8.0);
            let w = (ui.available_width() - 114.0).max(120.0);
            ui.vertical(w, |ui| {
                ui.spacing = 4.0;
                let name = system.as_ref().map_or("Lecture du profil…", |s| {
                    if s.display_name.trim().is_empty() { "Votre profil" } else { &s.display_name }
                });
                line(ui, name, 24.0, Weight::Bold, INK);
                line(ui, if has_image { "Photo du profil" } else { "Aucune photo" }, 13.5, Weight::Regular, MUTED);
                ui.space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    if ui.add(Button::new("Choisir une image").icon(Icon::Photo)).clicked() {
                        app.core.send(Command::ChooseImage(ImageTarget::Avatar));
                    }
                    if has_image && ui.add(Button::new("Retirer").icon(Icon::Trash)).clicked() {
                        app.core.send(Command::RemoveAvatar);
                    }
                });
            });
        });
        ui.space(4.0);
        kit::note(ui, "Cette image sert seulement dans Orbit. Votre compte Windows ne change pas.");
    });
    panel(ui, Icon::User, "Votre compte Windows", |ui| {
        let Some(s) = &system else {
            kit::empty(ui, "Lecture de votre ordinateur…", "", true);
            return;
        };
        let spacing = std::mem::replace(&mut ui.spacing, 6.0);
        kit::detail(ui, "Nom affiché", &s.display_name);
        kit::detail(ui, "Nom d’utilisateur", &s.username);
        let kind = if s.account_type.is_empty() || s.account_type == "unknown" { "Non déterminé" } else { &s.account_type };
        kit::detail(ui, "Type de compte", kind);
        kit::detail(ui, "Ordinateur", &s.hostname);
        kit::detail(ui, "Système", &s.os);
        ui.spacing = spacing;
        ui.space(4.0);
        kit::body(ui, "Le profil, l’adresse et la connexion se gèrent dans Windows. Orbit ne demande aucun mot de passe.");
        ui.horizontal(|ui| {
            kit::settings_link(ui, app, "Modifier le profil", SettingsTarget::Account);
            kit::settings_link(ui, app, "Comptes et synchronisation", SettingsTarget::Accounts);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_du_pire_cas() {
        let (mut s, _rx) = demo::shell(Page::Account);
        demo::capture(&mut s, 900, 620, "g account extrême", |_, s| {
            let i = s.app.inventory.as_mut().unwrap();
            i.system.display_name = "N".repeat(100);
            i.system.username = "n".repeat(100);
            i.system.hostname = String::new();
            i.system.account_type = "unknown".into();
        });
        demo::capture(&mut s, 900, 620, "g account vide", |_, s| s.app.inventory = None);
    }
}
