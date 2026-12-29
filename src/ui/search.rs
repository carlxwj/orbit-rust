//! Recherche globale (Ctrl+K).
use super::kit::{self, clickable, text};
use super::pages;
use super::state::{AppState, category_icon};
use super::theme::*;
use crate::core::Command;
use crate::format;
use crate::logic::{SearchItem, rank_search};
use crate::model::*;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{scroll_offset, scroll_to, set_scroll_offset};

/// Réglages Windows trouvables, avec d'autres mots pour les chercher.
const SETTINGS: [(SettingsTarget, &str, &str); 14] = [
    (SettingsTarget::Wifi, "Wi-Fi Windows", "ssid réseau internet sans fil"),
    (SettingsTarget::Bluetooth, "Bluetooth Windows", "radio appareil batterie"),
    (SettingsTarget::Vpn, "Connexions VPN", "réseau privé"),
    (SettingsTarget::Airplane, "Mode avion", "radio wifi"),
    (SettingsTarget::Sound, "Paramètres audio Windows", "volume son haut-parleurs microphone"),
    (SettingsTarget::Display, "Affichage Windows", "écran moniteur résolution"),
    (SettingsTarget::AdvancedDisplay, "Affichage avancé", "écran fréquence hz"),
    (SettingsTarget::Hdr, "HDR Windows", "écran couleurs affichage"),
    (SettingsTarget::Power, "Alimentation et veille", "batterie énergie"),
    (SettingsTarget::Notifications, "Notifications Windows", "alertes"),
    (SettingsTarget::Updates, "Windows Update", "mises à jour"),
    (SettingsTarget::Security, "Sécurité Windows", "antivirus"),
    (SettingsTarget::Accessibility, "Accessibilité", "vision audition"),
    (SettingsTarget::Personalization, "Personnalisation Windows", "thème couleurs fond"),
];
const RESULTS: usize = 40;
/// Fondu en bas de la liste, que la ligne choisie doit éviter.
const FADE: f32 = 14.0;
const RING: f32 = 2.0;
const ROW: f32 = 48.0;
const HEIGHT: f32 = 420.0;
const LIST: &str = "results";

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Page(Page, Icon),
    Settings(SettingsTarget),
}

#[derive(Default)]
pub struct State {
    pub query: String,
    pub selected: usize,
    open: bool,
}

/// À appeler à chaque image ; `app.search` dit si elle est ouverte.
pub fn show(ctx: &mut Context, app: &mut AppState, st: &mut State) {
    let mut open = app.search;
    let opened = open && !st.open;
    if opened {
        *st = State::default();
    } else if !open && st.open {
        ctx.set_focus(None);
    }
    st.open = open;
    let mut chosen = None;
    let height = HEIGHT.min(ctx.screen.height() - 150.0);
    kit::dialog(ctx, "search", &mut open, "Rechercher dans Orbit", 580.0, HEIGHT, |ui| {
        ui.spacing = 10.0;
        // Avant le champ, qui prendrait ces touches pour déplacer son curseur.
        let input = &mut ui.ctx.input;
        let (down, up) = (st.open && input.take_key(Key::Down), st.open && input.take_key(Key::Up));
        let enter = st.open && input.take_key(Key::Enter);
        let before = st.query.clone();
        // Le contour du champ dépasse : la fenêtre le rognerait en haut.
        ui.allocate(vec2(1.0, RING));
        let w = ui.available_width();
        let field = ui.add(TextEdit::new(&mut st.query).hint("Page, appareil, écran, réglage Windows…").search().width(w));
        ui.ctx.access_label(field.id, "Recherche");
        if opened {
            ui.ctx.set_focus(Some(field.id));
            ui.ctx.request_repaint();
        }
        let mut results = rank_search(&st.query, &items(app));
        results.truncate(RESULTS);
        let height = height - RING - 36.0 - 18.0 - 3.0 * ui.spacing;
        if st.query != before {
            st.selected = 0;
            set_scroll_offset(ui, LIST, Vec2::ZERO);
        }
        let moved = down != up;
        if moved {
            st.selected = if down { st.selected + 1 } else { st.selected.saturating_sub(1) };
        }
        st.selected = st.selected.min(results.len().saturating_sub(1));
        if moved {
            let (top, now) = (st.selected as f32 * ROW, scroll_offset(ui, LIST).y);
            let to = now.min(top).max(top + ROW + FADE - height);
            if to != now {
                scroll_to(ui, LIST, vec2(0.0, to));
            }
        }
        if results.is_empty() {
            let r = ui.allocate(vec2(w, height));
            ui.in_rect("none", rect(r.left(), r.top() + height * 0.3, w, height * 0.7), |ui| {
                let t = format!("Aucun résultat pour « {} »", st.query.trim());
                let t: String = t.chars().take(120).collect();
                kit::empty(ui, &t, "Essayez un nom d’appareil, une page ou un réglage Windows.", false);
            });
        } else {
            let mut pick = enter.then_some(st.selected);
            // Un pointeur immobile ne reprend pas la sélection pendant qu'on défile au clavier.
            let pointing = ui.ctx.input.delta != Vec2::ZERO;
            ScrollArea::new().id(LIST).height(height).fade(0.0, FADE).show(ui, |ui| {
                ui.spacing = 0.0;
                for (i, item) in results.iter().enumerate() {
                    let r = ui.allocate(vec2(ui.available_width(), ROW));
                    let (resp, _) = clickable(ui, i, r, &format!("{}. {}", item.title, item.description), 14.0);
                    if resp.hovered() && pointing && i != st.selected {
                        st.selected = i;
                        ui.ctx.request_relayout();
                    }
                    let on = i == st.selected;
                    let icon = match item.action {
                        Action::Page(_, icon) => icon,
                        Action::Settings(_) => Icon::External,
                    };
                    let mut p = ui.painter();
                    p.fill(r, 14.0, Color::white(if on { 0.13 } else { 0.0 }));
                    p.icon(vec2(r.left() + 24.0, r.center().y), 19.0, icon, if on { INK } else { MUTED });
                    let room = r.width() - 48.0 - if on { 76.0 } else { 14.0 };
                    text(ui, r.min + vec2(48.0, 6.0), &item.title, 14.0, Weight::Medium, INK, room);
                    text(ui, r.min + vec2(48.0, 25.0), &item.description, 12.5, Weight::Regular, MUTED, room);
                    if on {
                        text(ui, vec2(r.right() - 56.0, r.center().y - 8.0), "Entrée", 12.5, Weight::Medium, MUTED, 50.0);
                    }
                    if resp.clicked() {
                        pick = Some(i);
                    }
                }
            });
            chosen = pick.and_then(|i| results.get(i)).map(|r| r.action.clone());
        }
        let r = ui.allocate(vec2(w, 18.0));
        text(ui, r.min, "↑ ↓ pour choisir, Entrée pour ouvrir, Échap pour fermer", 12.5, Weight::Regular, FAINT, w);
    });
    if let Some(a) = chosen {
        match a {
            Action::Page(p, _) => app.navigate(p),
            Action::Settings(t) => app.core.send(Command::OpenSettings(t)),
        }
        open = false;
        ctx.request_relayout();
    }
    app.search = open;
}

/// Tout ce qu'on peut trouver : pages, appareils visibles, écrans, cartes graphiques, réglages Windows.
fn items(app: &AppState) -> Vec<SearchItem<Action>> {
    let inv = app.inventory.as_deref();
    let item = |title: &str, description, keywords, action| SearchItem { title: title.into(), description, keywords, action };
    let hardware = inv.map_or(String::new(), |i| {
        let gpus: Vec<&str> = i.gpus.iter().map(|g| g.name.as_str()).collect();
        let kinds: Vec<&str> = i.memory.iter().map(|m| m.kind.as_str()).collect();
        format!("{} {} {} {}", i.cpu.model, gpus.join(" "), kinds.join(" "), i.board.bios)
    });
    let mut all = Vec::new();
    for p in pages::ALL {
        let keywords = match p {
            Page::Hardware => format!("CPU GPU RAM BIOS processeur mémoire carte mère {hardware}"),
            Page::Settings => "thème apparence démarrage windows économie intervalle".into(),
            Page::Devices => "clavier souris batterie casque manette".into(),
            Page::Install => "logiciels programmes télécharger winget ninite formatage liste".into(),
            Page::Optimize => "réglages windows tweaks winutil jeux publicité confidentialité restauration".into(),
            Page::Maintain => "réparer nettoyer désinstaller applis dns bitlocker onedrive edge wsl corbeille temporaires panneau de configuration".into(),
            Page::Performance => "cpu gpu ram vram graphiques températures".into(),
            _ => String::new(),
        };
        all.push(item(pages::title(p), pages::description(p).into(), keywords, Action::Page(p, pages::icon(p))));
    }
    if let Some(i) = inv {
        for d in i.devices.iter().filter(|d| !app.device_hidden(d)) {
            let category = app.device_category(d);
            let battery = d.battery.value.map_or(String::new(), |b| format::number(b, 0));
            let (vendor, product) = (d.vendor_id.as_deref().unwrap_or(""), d.product_id.as_deref().unwrap_or(""));
            all.push(item(
                app.device_name(d),
                format!("{} · {}", format::category(category), format::connection(app.device_connection(d))),
                format!("{} {vendor} {product} batterie {battery}", d.name),
                Action::Page(Page::Devices, category_icon(category)),
            ));
        }
        for d in &i.displays {
            all.push(item(
                app.display_name(d),
                format!("Écran · {} × {} · {}", d.width, d.height, format::metric(&d.refresh)),
                format!("moniteur {} {}", d.name, d.manufacturer),
                Action::Page(Page::Displays, Icon::Desktop),
            ));
        }
        for g in &i.gpus {
            let description = format!("Carte graphique · {}", g.vendor);
            all.push(item(&g.name, description, format!("GPU {}", g.driver), Action::Page(Page::Hardware, Icon::Gpu)));
        }
    }
    all.extend(SETTINGS.into_iter().map(|(t, title, words)| item(title, "Paramètres Windows".into(), words.into(), Action::Settings(t))));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use crate::ui::pages::overview::tests::Robot;
    use rust_glass::input::Event;

    #[test]
    fn tout_est_trouvable_sauf_les_appareils_masques() {
        let mut r = Robot::new(Page::Overview);
        let app = &mut r.shell.app;
        assert_eq!(items(app).len(), 18 + 5 + 2 + 1 + 14);
        let hidden = DevicePreference { hidden: Some(true), ..Default::default() };
        app.prefs.devices.insert(demo::device(1, "", Category::Keyboard, Connection::Usb, None).id, hidden);
        let named = DevicePreference { name: Some("Souris du salon".into()), ..Default::default() };
        app.prefs.devices.insert(demo::device(2, "", Category::Mouse, Connection::Usb, None).id, named);
        let all = items(app);
        assert_eq!(all.len(), 39);
        assert!(all.iter().any(|i| i.title == "Souris du salon" && i.action == Action::Page(Page::Devices, Icon::Mouse)));
        app.inventory = None;
        assert_eq!(items(app).len(), 32);
    }

    #[test]
    fn au_clavier_du_raccourci_au_resultat() {
        let mut r = Robot::new(Page::Overview);
        let key = Event::Key;
        r.shell.app.search = true;
        r.step(&[]);
        r.step(&[Event::Text("clavier".into())]);
        r.step(&[key(Key::Enter)]);
        assert!(!r.shell.app.search);
        assert_eq!(r.shell.app.prefs.page, Page::Devices);
        r.shell.app.search = true;
        r.step(&[]);
        r.step(&[key(Key::Down), key(Key::Down), key(Key::Up), key(Key::Enter)]);
        assert_eq!(r.shell.app.prefs.page, Page::Performance);
        r.shell.app.search = true;
        r.step(&[]);
        r.step(&[key(Key::Escape)]);
        assert!(!r.shell.app.search);
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_recherche() {
        for (name, query, downs) in [("Recherche", "", 9), ("Recherche écran", "écran", 1), ("Recherche vide", "zzz", 0)] {
            for (w, h) in [(1280, 820), (900, 480)] {
                demo::capture(&mut demo::shell(Page::Overview).0, w, h, &format!("{name} {w}"), |h, s| {
                    s.app.search = true;
                    h.settle(s, 1.0);
                    h.step(s, 0.02, &[Event::Text(query.into())]);
                    for _ in 0..downs {
                        h.step(s, 0.02, &[Event::Key(Key::Down)]);
                    }
                });
            }
        }
    }
}
