//! Les périphériques : cartes, filtre, favoris, appareils masqués et personnalisation.
use super::hardware::reason;
use crate::core::Command;
use crate::format;
use crate::model::*;
use crate::ui::kit::{self, clickable, text};
use crate::ui::state::{AppState, category_icon};
use crate::ui::theme::*;
use rust_glass::input::Key;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {
    /// 0 = tous, sinon rang dans `CATEGORIES` plus un.
    filter: usize,
    show_hidden: bool,
    open: bool,
    editor: Option<Editor>,
}

struct Editor {
    /// Dernière lecture connue : l'appareil peut disparaître pendant que le dialogue est ouvert.
    device: Peripheral,
    name: String,
    category: usize,
    connection: usize,
    typing: bool,
}

const CATEGORIES: [Category; 7] =
    [Category::Keyboard, Category::Mouse, Category::Headset, Category::Controller, Category::Audio, Category::Receiver, Category::Other];
const CONNECTIONS: [Connection; 8] =
    [Connection::Usb, Connection::Bluetooth, Connection::Wireless24, Connection::WirelessReceiver, Connection::Internal, Connection::Display, Connection::Virtual, Connection::Unknown];
const NAME_LIMIT: usize = 100;

fn battery_text(d: &Peripheral) -> String {
    match (d.battery.value, d.presence, d.battery.state) {
        (Some(v), ..) => format!("{} %", format::number(v, 0)),
        (_, Presence::Disconnected, _) => "Appareil déconnecté".into(),
        (_, _, MetricState::PermissionRequired | MetricState::TemporarilyUnavailable | MetricState::Error) => reason(d.battery.state),
        _ if matches!(d.connection, Connection::Internal | Connection::Display | Connection::Virtual) => "Sans batterie".into(),
        _ => "Batterie non communiquée".into(),
    }
}

/// Les appareils à montrer : favoris d'abord, puis par nom.
fn visible(app: &AppState, filter: Option<Category>, hidden: bool) -> Vec<&Peripheral> {
    let mut list: Vec<&Peripheral> = app.inventory.as_ref().map_or(vec![], |i| i.devices.iter().collect());
    list.retain(|d| (hidden || !app.device_hidden(d)) && filter.is_none_or(|c| app.device_category(d) == c));
    list.sort_by_cached_key(|d| (!favorite(app, d), app.device_name(d).to_lowercase()));
    list
}

fn favorite(app: &AppState, d: &Peripheral) -> bool {
    app.prefs.devices.get(&d.id).and_then(|p| p.favorite).unwrap_or(false)
}

/// Modifie la personnalisation d'un appareil ; une entrée redevenue vide est retirée.
fn update(app: &mut AppState, id: &str, f: impl FnOnce(&mut DevicePreference)) {
    app.edit(|p| {
        let mut d = p.devices.remove(id).unwrap_or_default();
        f(&mut d);
        if d != DevicePreference::default() {
            p.devices.insert(id.into(), d);
        }
    });
}

enum Action {
    Open,
    Favorite,
    Hide,
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let Some(inv) = app.inventory.as_deref() else {
        kit::empty(ui, "Lecture de vos appareils…", "", true);
        editor(ui, app, st);
        return;
    };
    let hidden = inv.devices.iter().filter(|d| app.device_hidden(d)).count();
    let spacing = std::mem::replace(&mut ui.spacing, 10.0);
    ui.horizontal(|ui| {
        let mut names = vec!["Tous les appareils"];
        names.extend(CATEGORIES.map(format::category));
        ComboBox::new(&mut st.filter, &names).width(190.0).show(ui);
        if hidden > 0 || st.show_hidden {
            let label = if st.show_hidden { "Cacher les masqués".into() } else { format!("Voir les masqués ({hidden})") };
            if ui.add(Button::new(&label).icon(Icon::Eye)).clicked() {
                st.show_hidden = !st.show_hidden;
            }
        }
        kit::settings_link(ui, app, "Ajouter un appareil", SettingsTarget::Bluetooth);
    });
    ui.spacing = spacing;

    let filter = st.filter.checked_sub(1).and_then(|i| CATEGORIES.get(i).copied());
    let list = visible(app, filter, st.show_hidden);
    let s = if list.len() > 1 { "s" } else { "" };
    kit::line(ui, &format!("{} appareil{s} affiché{s}", list.len()), 13.5, Weight::Regular, MUTED);
    let mut action = None;
    if list.is_empty() {
        let why = if hidden > 0 {
            "Des appareils sont peut-être masqués."
        } else {
            "Relisez l’inventaire après avoir branché un appareil."
        };
        ui.card(|ui| kit::empty(ui, "Aucun appareil dans cette sélection", why, false));
    }
    kit::tiles(ui, 286.0, 4, list.len(), |ui, i| {
        if let Some(a) = card(ui, app, list[i]) {
            action = Some((list[i].clone(), a));
        }
    });
    kit::note(
        ui,
        "Quand Windows ne donne pas le niveau de batterie d’un appareil, Orbit l’indique : cela ne veut pas dire que la batterie est vide. \
         Un récepteur sans fil présent ne prouve pas non plus que l’appareil est allumé.",
    );
    match action {
        Some((d, Action::Open)) => {
            let place = |i: Option<usize>| i.unwrap_or(0);
            st.editor = Some(Editor {
                name: app.device_name(&d).into(),
                category: place(CATEGORIES.iter().position(|c| *c == app.device_category(&d))),
                connection: place(CONNECTIONS.iter().position(|c| *c == app.device_connection(&d))),
                typing: false,
                device: d,
            });
            st.open = true;
        }
        Some((d, Action::Favorite)) => {
            let on = !favorite(app, &d);
            update(app, &d.id, |p| p.favorite = on.then_some(true));
        }
        Some((d, Action::Hide)) => {
            let on = !app.device_hidden(&d);
            update(app, &d.id, |p| p.hidden = on.then_some(true));
        }
        None => {}
    }
    editor(ui, app, st);
}

fn art(ui: &mut Ui, app: &AppState, id: &str, category: Category, zone: Rect) {
    let corner = zone.width() * 0.28;
    let mut p = ui.painter();
    match app.images.get(id) {
        Some(image) => p.image(zone, corner, *image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE),
        None => {
            p.fill(zone, corner, Color::white(0.08));
            p.icon(zone.center(), zone.width() * 0.52, category_icon(category), INK);
        }
    }
}

fn card(ui: &mut Ui, app: &AppState, d: &Peripheral) -> Option<Action> {
    let mut action = None;
    let r = ui.allocate(vec2(ui.available_width(), 156.0));
    let name = app.device_name(d);
    let (hidden, liked) = (app.device_hidden(d), favorite(app, d));
    let (resp, h) = clickable(ui, ("card", &d.id), r, &format!("{name}, détails et personnalisation"), 20.0);
    if resp.clicked() {
        action = Some(Action::Open);
    }
    ui.painter().fill(r, 20.0, Color::white(0.055 + 0.04 * h));
    ui.painter().stroke(r.shrink(0.5), 20.0, 1.0, Color::white(0.08));

    // Dessinés après la carte : leurs clics passent avant le sien.
    let star = rect(r.right() - 44.0, r.top() + 82.0, 30.0, 30.0);
    let eye = rect(star.left() - 32.0, star.top(), 30.0, 30.0);
    for (key, zone, icon, help, on, a) in [
        ("star", star, Icon::Star, if liked { "Retirer des favoris" } else { "Ajouter aux favoris" }, liked, Action::Favorite),
        ("eye", eye, Icon::Eye, if hidden { "Réafficher cet appareil" } else { "Masquer cet appareil" }, hidden, Action::Hide),
    ] {
        let (b, h) = clickable(ui, (key, &d.id), zone, help, 15.0);
        ui.painter().fill(zone, Corner::Capsule, Color::white(0.12 * h + if on { 0.10 } else { 0.0 }));
        ui.painter().icon(zone.center(), 16.0, icon, if on { INK } else { FAINT.lerp(INK, h) });
        if b.on_hover_text(ui, help).clicked() {
            action = Some(a);
        }
    }

    let opacity = ui.opacity;
    if hidden || d.presence == Presence::Disconnected {
        ui.opacity *= 0.7;
    }
    let category = app.device_category(d);
    let picture = rect(r.left() + 16.0, r.top() + 16.0, 56.0, 56.0);
    art(ui, app, &d.id, category, picture);
    let x = picture.right() + 14.0;
    text(ui, vec2(x, r.top() + 20.0), name, 15.0, Weight::Semibold, INK, r.right() - x - 16.0);
    let connection = app.device_connection(d);
    let manual = if connection != d.connection { " (choisie)" } else { "" };
    let about = format!("{} · {}{manual}", format::category(category), format::connection(connection));
    text(ui, vec2(x, r.top() + 44.0), &about, 13.0, Weight::Regular, MUTED, r.right() - x - 16.0);

    let dot = match d.presence {
        Presence::Connected => GREEN,
        Presence::ReceiverPresent => MUTED,
        Presence::Disconnected => FAINT,
    };
    ui.painter().fill(rect(r.left() + 18.0, r.top() + 95.0, 7.0, 7.0), Corner::Capsule, dot);
    text(
        ui,
        vec2(r.left() + 34.0, r.top() + 89.0),
        format::presence(d.presence),
        13.0,
        Weight::Regular,
        MUTED,
        eye.left() - r.left() - 40.0,
    );

    let battery = battery_text(d);
    let y = r.top() + 118.0;
    if let Some(v) = d.battery.value {
        let color = if v <= 20.0 { ORANGE } else { INK };
        text(ui, vec2(r.left() + 18.0, y), &battery, 13.0, Weight::Semibold, color, 48.0);
        let bar = rect(r.left() + 66.0, y + 6.0, r.width() - 84.0, 6.0);
        let mut p = ui.painter();
        p.fill(bar, Corner::Capsule, Color::white(0.12));
        let filled = (bar.width() * (v as f32 / 100.0).clamp(0.0, 1.0)).max(6.0);
        p.fill(Rect::from_min_size(bar.min, vec2(filled, 6.0)), Corner::Capsule, if v <= 20.0 { ORANGE } else { GREEN });
    } else {
        text(ui, vec2(r.left() + 18.0, y), &battery, 13.0, Weight::Regular, FAINT, r.width() - 36.0);
    }
    ui.opacity = opacity;
    action
}

fn field(ui: &mut Ui, label: &str) {
    kit::line(ui, label, 13.0, Weight::Medium, MUTED);
}

fn editor(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let State { open, editor: Some(e), .. } = st else { return };
    let current = app.inventory.as_ref().and_then(|i| i.devices.iter().find(|d| d.id == e.device.id));
    let gone = current.is_none();
    if let Some(d) = current {
        e.device = d.clone();
    }
    let (mut save, mut cancel) = (false, false);
    kit::dialog(ui.ctx, "device-editor", open, "Votre périphérique", 560.0, 560.0, |ui| {
        let category = CATEGORIES[e.category.min(CATEGORIES.len() - 1)];
        let head = ui.allocate(vec2(ui.available_width(), 76.0));
        let picture = rect(head.left(), head.top() + 4.0, 68.0, 68.0);
        art(ui, app, &e.device.id, category, picture);
        let (x, w) = (picture.right() + 16.0, head.right() - picture.right() - 16.0);
        text(ui, vec2(x, head.top() + 14.0), app.device_name(&e.device), 17.0, Weight::Semibold, INK, w);
        let status = if gone { "Cet appareil n’est plus dans l’inventaire" } else { format::presence(e.device.presence) };
        text(ui, vec2(x, head.top() + 40.0), status, 13.0, Weight::Regular, if gone { ORANGE } else { MUTED }, w);

        ui.vertical(ui.available_width(), |ui| {
            ui.spacing = 6.0;
            field(ui, "Nom dans Orbit");
            let w = ui.available_width();
            let enter = ui.ctx.input.key(Key::Enter);
            let r = ui.add(TextEdit::new(&mut e.name).hint(&e.device.name).width(w));
            ui.ctx.access_label(r.id, "Nom dans Orbit");
            if let Some((end, _)) = e.name.char_indices().nth(NAME_LIMIT) {
                e.name.truncate(end);
            }
            save |= e.typing && enter;
            e.typing = r.focused;
        });
        ui.grid(2, 14.0, |ui, c| {
            ui.spacing = 6.0;
            let w = ui.available_width();
            if c == 0 {
                field(ui, "Catégorie et icône");
                ComboBox::new(&mut e.category, &CATEGORIES.map(format::category)).width(w).show(ui);
            } else {
                field(ui, "Connexion");
                ComboBox::new(&mut e.connection, &CONNECTIONS.map(format::connection)).width(w).show(ui);
            }
        });
        ui.space(4.0);
        if ui.add(Button::new("Choisir une image").icon(Icon::Photo)).clicked() {
            app.core.send(Command::ChooseImage(ImageTarget::Device(e.device.id.clone())));
        }
        ui.horizontal_right(|ui| {
            cancel = ui.add(Button::new("Annuler")).clicked();
            save |= super::focus::primary(ui, Icon::Check, "Enregistrer", true);
        });
        ui.separator();

        let d = &e.device;
        let usb = match (&d.vendor_id, &d.product_id) {
            (Some(v), Some(p)) => format!("VID {v} · PID {p}"),
            (Some(v), None) => format!("VID {v}"),
            _ => String::new(),
        };
        ui.vertical(ui.available_width(), |ui| {
            ui.spacing = 4.0;
            for (label, value) in [
                ("Nom détecté", d.name.clone()),
                ("Fabricant déclaré", d.manufacturer.clone()),
                ("Connexion détectée", format::connection(d.connection).into()),
                ("Batterie", battery_text(d)),
                ("Identifiants USB", usb),
                ("Interfaces regroupées", d.interfaces.to_string()),
                ("Dernière détection", format::date_time(d.last_seen)),
            ] {
                kit::detail(ui, label, &value);
            }
        });
        ui.collapsing("Identifiants Windows", |ui| {
            if d.instance_ids.is_empty() {
                kit::body(ui, format::UNAVAILABLE);
            }
            for id in &d.instance_ids {
                kit::body(ui, id);
            }
        });
        let help = format!("{} Vos choix restent dans Orbit : ils ne changent ni les pilotes ni Windows.", d.identification);
        kit::note(ui, help.trim_start());
        kit::settings_link(ui, app, "Appareils Bluetooth", SettingsTarget::Bluetooth);
    });
    if save {
        // Seul ce qui diffère de la détection est gardé : le reste suit les prochains inventaires.
        let name = e.name.trim();
        let name = (!name.is_empty() && name != e.device.name).then(|| name.to_string());
        let category = CATEGORIES.get(e.category).copied().filter(|c| *c != e.device.category);
        let connection = CONNECTIONS.get(e.connection).copied().filter(|c| *c != e.device.connection);
        update(app, &e.device.id, |p| (p.name, p.category, p.connection) = (name, category, connection));
        ui.ctx.toast(Some(Icon::Check), "Personnalisation enregistrée");
    }
    if save || cancel {
        *open = false;
        ui.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Event;
    use crate::demo;

    fn last_preferences(p: &Probe) -> Preferences {
        match p.commands().pop() {
            Some(Command::Preferences(prefs)) => *prefs,
            c => panic!("préférences attendues, reçu {c:?}"),
        }
    }
    const MOUSE: &str = "Souris sans fil légère";
    fn open(name: &str) -> String {
        format!("{name}, détails et personnalisation")
    }

    #[test]
    fn favoris_devant_et_masques_retires() {
        let mut p = Probe::new(Page::Devices, |_| {});
        let names = |p: &Probe, hidden| visible(&p.shell.app, None, hidden).iter().map(|d| d.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&p, false)[0], "Casque Bluetooth");
        let id = format!("{:024x}", 2);
        update(&mut p.shell.app, &id, |d| d.favorite = Some(true));
        assert_eq!(names(&p, false)[0], MOUSE);
        update(&mut p.shell.app, &id, |d| d.hidden = Some(true));
        assert_eq!((names(&p, false).len(), names(&p, true).len()), (4, 5));
        let filtered = visible(&p.shell.app, Some(Category::Mouse), true);
        assert_eq!(filtered.len(), 1);
        update(&mut p.shell.app, &id, |d| *d = Default::default());
        assert!(p.shell.app.prefs.devices.is_empty());
    }

    #[test]
    fn les_boutons_d_une_carte_n_ouvrent_pas_le_dialogue() {
        let mut p = Probe::new(Page::Devices, |_| {});
        p.click("Ajouter aux favoris");
        assert_eq!(last_preferences(&p).devices.values().next().and_then(|d| d.favorite), Some(true));
        p.click("Masquer cet appareil");
        assert_eq!(last_preferences(&p).devices.values().filter(|d| d.hidden == Some(true)).count(), 1);
        assert!(!p.shell.pages.devices.open);
        p.click("Voir les masqués (1)");
        assert!(p.shell.pages.devices.show_hidden);
    }

    #[test]
    fn enregistre_seulement_ce_qui_change_meme_si_l_appareil_disparait() {
        let mut p = Probe::new(Page::Devices, |_| {});
        p.click(&open(MOUSE));
        assert!(p.shell.pages.devices.open);
        p.click("Choisir une image");
        let id = format!("{:024x}", 2);
        assert_eq!(p.commands(), [Command::ChooseImage(ImageTarget::Device(id.clone()))]);
        let Some(e) = &mut p.shell.pages.devices.editor else { panic!() };
        e.name = format!("  {}", "é".repeat(150));
        let mut i = demo::inventory();
        i.devices.clear();
        p.receive(Event::Inventory(Box::new(i)));
        p.wait(3);
        p.click("Enregistrer");
        let saved = last_preferences(&p).devices.remove(&id).unwrap();
        assert_eq!(saved, DevicePreference { name: Some("é".repeat(98)), ..Default::default() });
        assert!(!p.shell.pages.devices.open);
    }

    #[test]
    fn annuler_n_envoie_rien() {
        let mut p = Probe::new(Page::Devices, |_| {});
        p.click(&open(MOUSE));
        p.click("Annuler");
        assert!(!p.shell.pages.devices.open && p.commands().is_empty());
    }

    #[test]
    fn la_batterie_absente_dit_pourquoi() {
        let mut d = demo::device(1, "x", Category::Mouse, Connection::Usb, Some(20.4));
        assert_eq!(battery_text(&d), "20 %");
        d.battery = Metric::new(None, "x");
        assert_eq!(battery_text(&d), "Batterie non communiquée");
        d.battery.state = MetricState::PermissionRequired;
        assert_eq!(battery_text(&d), "Accès refusé par Windows");
        d.presence = Presence::Disconnected;
        assert_eq!(battery_text(&d), "Appareil déconnecté");
    }

    /// Dialogue ouvert : normal, appareil disparu, noms extrêmes.
    #[test]
    #[ignore = "demande une carte graphique"]
    fn regarde_dialogue() {
        for (w, h) in [(1280, 820), (900, 620)] {
            for case in ["normal", "disparu", "long"] {
                demo::capture(&mut demo::shell(Page::Devices).0, w, h, &format!("dialogue {case} {w}"), |h, s| {
                    let Some(i) = &mut s.app.inventory else { return };
                    if case == "long" {
                        i.devices[1].name = "W".repeat(100);
                        i.devices[1].instance_ids = vec!["X".repeat(200); 30];
                    }
                    let device = i.devices[1].clone();
                    s.pages.devices.editor = Some(Editor { name: device.name.clone(), category: 1, connection: 3, typing: false, device });
                    s.pages.devices.open = true;
                    h.settle(s, 1.0);
                    if case == "disparu" {
                        s.app.inventory = None;
                    }
                });
            }
        }
    }
}
