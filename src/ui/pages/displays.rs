//! Les écrans : disposition à l'échelle, détails, nom et type de dalle renseignés à la main.
use super::hardware::{links, reading, reason};
use crate::format;
use crate::model::*;
use crate::ui::kit::{self, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {
    /// Nom en cours de saisie : `(id de l'écran, texte)`, enregistré quand le champ perd le focus.
    draft: Option<(String, String)>,
}

const PANELS: [&str; 6] = ["Non renseignée", "OLED", "IPS", "VA", "TN", "Mini LED"];
const NAME_LIMIT: usize = 100;

/// Place les écrans dans `room` en gardant proportions et positions, centrés, quelles que soient les coordonnées.
fn arrange(displays: &[Display], room: Rect) -> Vec<Rect> {
    let edges = |d: &Display| (d.x as f32, d.y as f32, d.x as f32 + d.width as f32, d.y as f32 + d.height as f32);
    let start = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let (l, t, r, b) = displays.iter().map(edges).fold(start, |a, d| (a.0.min(d.0), a.1.min(d.1), a.2.max(d.2), a.3.max(d.3)));
    let (w, h) = ((r - l).max(1.0), (b - t).max(1.0));
    let k = (room.width() / w).min(room.height() / h);
    let origin = room.center() - vec2(w, h) * (k * 0.5);
    displays
        .iter()
        .map(|d| Rect::from_min_size(origin + vec2(d.x as f32 - l, d.y as f32 - t) * k, vec2(d.width as f32, d.height as f32) * k))
        .collect()
}

fn pixels_per_inch(d: &Display) -> Option<f64> {
    let positive = |m: &Metric<f64>| m.value.filter(|v| *v > 0.0);
    let pixels = positive(&d.native_width)?.hypot(positive(&d.native_height)?);
    Some(pixels / (positive(&d.width_cm)?.hypot(positive(&d.height_cm)?) / 2.54))
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let Some(displays) = app.inventory.as_ref().map(|i| i.displays.clone()) else {
        kit::empty(ui, "Lecture de vos écrans…", "", true);
        return;
    };
    let title = match displays.len() {
        0 | 1 => "Disposition".to_string(),
        n => format!("Disposition de vos {n} écrans"),
    };
    kit::panel(ui, Icon::Desktop, &title, |ui| {
        if displays.is_empty() {
            kit::empty(ui, "Écrans non accessibles", "Windows n’a pas fourni la configuration d’affichage.", false);
        } else {
            map(ui, app, &displays);
            kit::note(ui, "Positions et proportions lues dans Windows. Pour les changer, ouvrez les paramètres d’affichage.");
        }
    });
    kit::tiles(ui, 400.0, 2, displays.len(), |ui, i| details(ui, app, st, &displays[i], i + 1));
    links(
        ui,
        app,
        &[
            ("Affichage", SettingsTarget::Display),
            ("Affichage avancé", SettingsTarget::AdvancedDisplay),
            ("Paramètres graphiques", SettingsTarget::Graphics),
            ("HDR", SettingsTarget::Hdr),
        ],
    );
    kit::note(
        ui,
        "La fréquence affichée est celle qui est active, sans arrondi. \
         Orbit ne devine jamais le type de dalle : c’est à vous de le renseigner.",
    );
}

fn map(ui: &mut Ui, app: &AppState, displays: &[Display]) {
    let r = ui.allocate(vec2(ui.available_width(), 230.0));
    for (i, (d, zone)) in displays.iter().zip(arrange(displays, r)).enumerate() {
        let z = zone.shrink(2.0);
        if !z.is_positive() {
            continue;
        }
        let corner = (z.width().min(z.height()) * 0.08).min(12.0);
        let mut p = ui.painter();
        p.fill(z, corner, Color::white(if d.primary { 0.16 } else { 0.07 }));
        p.stroke(z.shrink(0.5), corner, 1.0, Color::white(if d.primary { 0.34 } else { 0.16 }));
        // Seules les lignes qui tiennent sont écrites : le numéro d'abord.
        let resolution = format!("{} × {}", d.width, d.height);
        let role = if d.primary { "Principal" } else { "" };
        let number = (i + 1).to_string();
        let mut lines = vec![(number.as_str(), 24.0, Weight::Bold, INK, 30.0)];
        if z.width() > 100.0 {
            for (t, size, weight, color, h) in [
                (app.display_name(d), 13.0, Weight::Semibold, INK, 19.0),
                (resolution.as_str(), 12.5, Weight::Regular, MUTED, 18.0),
                (role, 12.5, Weight::Regular, MUTED, 18.0),
            ] {
                if !t.is_empty() && lines.iter().map(|l| l.4).sum::<f32>() + h < z.height() - 10.0 {
                    lines.push((t, size, weight, color, h));
                }
            }
        }
        let mut y = z.center().y - lines.iter().map(|l| l.4).sum::<f32>() * 0.5;
        for (t, size, weight, color, h) in lines {
            let limit = z.width() - 16.0;
            let w = ui.layout_text(t, &TextStyle::new(size).weight(weight)).size.x.min(limit);
            text(ui, vec2(z.center().x - w * 0.5, y), t, size, weight, color, limit.max(w));
            y += h;
        }
    }
}

fn details(ui: &mut Ui, app: &mut AppState, st: &mut State, d: &Display, number: usize) {
    let title = format!("Écran {number} · {}", format::or_unavailable(app.display_name(d)));
    let flag = |m: &Metric<bool>| if m.value.is_some() { format::yes_no(m) } else { reason(m.state) };
    let both = |a: &Metric<f64>, b: &Metric<f64>, unit: &str| {
        let pair = a.value.zip(b.value).filter(|(a, b)| *a > 0.0 && *b > 0.0);
        pair.map_or(String::new(), |(a, b)| {
            format!("{} × {}{unit}", format::number(a, 1).replace('\u{a0}', ""), format::number(b, 1).replace('\u{a0}', ""))
        })
    };
    kit::panel(ui, Icon::Desktop, &title, |ui| {
        ui.space(6.0);
        let spacing = std::mem::replace(&mut ui.spacing, 5.0);
        let panel = app.prefs.monitor_panels.get(&d.id).filter(|p| !p.is_empty());
        for (label, value) in [
            ("Rôle", if d.primary { "Écran principal".into() } else { "Écran secondaire".into() }),
            ("Résolution", format!("{} × {}", d.width, d.height)),
            ("Fréquence active", reading(Some(&d.refresh))),
            ("Échelle de Windows", reading(Some(&d.scale))),
            ("HDR pris en charge", flag(&d.hdr_supported)),
            ("HDR activé", flag(&d.hdr)),
            ("Profondeur de couleur", reading(Some(&d.bits))),
            ("Orientation", d.orientation.clone()),
            ("Connexion", d.connection.clone()),
            ("Nom détecté", d.name.clone()),
            ("Fabricant", d.manufacturer.clone()),
            ("Résolution d’origine", both(&d.native_width, &d.native_height, "")),
            ("Dimensions", both(&d.width_cm, &d.height_cm, " cm")),
            ("Densité estimée", pixels_per_inch(d).map_or(String::new(), |v| format!("{} pixels par pouce", format::number(v, 0)))),
            ("Type de dalle", panel.map_or("Non renseigné".into(), |p| format!("{p}, renseigné par vous"))),
        ] {
            kit::detail(ui, label, &value);
        }
        ui.spacing = spacing;
        ui.collapsing(&format!("Modes disponibles ({})", d.modes.len()), |ui| {
            kit::body(ui, &if d.modes.is_empty() { format::UNAVAILABLE.into() } else { d.modes.join("\n") });
            if !d.edid.trim().is_empty() {
                kit::body(ui, &format!("Identification de l’écran (EDID) : {}", d.edid));
            }
        });
        ui.collapsing("Personnaliser dans Orbit", |ui| customize(ui, app, st, d));
    });
}

fn customize(ui: &mut Ui, app: &mut AppState, st: &mut State, d: &Display) {
    ui.spacing = 6.0;
    kit::line(ui, "Nom", 13.0, Weight::Medium, MUTED);
    let editing = st.draft.as_ref().is_some_and(|(id, _)| *id == d.id);
    let mut name = match &st.draft {
        Some((_, t)) if editing => t.clone(),
        _ => app.display_name(d).to_string(),
    };
    let w = ui.available_width();
    let r = ui.add(TextEdit::new(&mut name).hint(&d.name).width(w));
    ui.ctx.access_label(r.id, format!("Nom de l’écran {}", d.name));
    if let Some((end, _)) = name.char_indices().nth(NAME_LIMIT) {
        name.truncate(end);
    }
    if r.focused {
        st.draft = Some((d.id.clone(), name));
    } else if editing {
        st.draft = None;
        rename(app, d, &name);
    }
    ui.space(4.0);
    kit::line(ui, "Type de dalle", 13.0, Weight::Medium, MUTED);
    let known = app.prefs.monitor_panels.get(&d.id).and_then(|p| PANELS.iter().position(|x| x == p));
    let mut choice = known.unwrap_or(0);
    if ComboBox::new(&mut choice, &PANELS).width(w).show(ui) {
        app.edit(|p| match choice {
            0 => drop(p.monitor_panels.remove(&d.id)),
            i => drop(p.monitor_panels.insert(d.id.clone(), PANELS[i].into())),
        });
    }
}

/// Un nom vide, ou égal au nom détecté, retire la personnalisation.
fn rename(app: &mut AppState, d: &Display, name: &str) {
    let name = name.trim();
    if name == app.display_name(d) {
        return;
    }
    app.edit(|p| {
        if name.is_empty() || name == d.name {
            p.monitor_names.remove(&d.id);
        } else {
            p.monitor_names.insert(d.id.clone(), name.into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Command;
    use crate::demo;

    fn screens(places: &[(i32, i32, u32, u32)]) -> Vec<Display> {
        let model = demo::inventory().displays.remove(0);
        places.iter().map(|&(x, y, width, height)| Display { x, y, width, height, ..model.clone() }).collect()
    }

    #[test]
    fn la_disposition_garde_positions_et_proportions() {
        let room = rect(10.0, 20.0, 600.0, 230.0);
        let cases: [&[(i32, i32, u32, u32)]; 5] = [
            &[(0, 0, 2560, 1440)],
            &[(0, 0, 2560, 1440), (-1920, 200, 1920, 1080)],
            &[(0, 0, 1920, 1080), (0, -1440, 2560, 1440)],
            &[(5000, 3000, 1080, 1920)],
            &[(0, 0, 0, 0)],
        ];
        for places in cases {
            let list = screens(places);
            let zones = arrange(&list, room);
            for (d, z) in list.iter().zip(&zones) {
                assert!(room.expand(0.1).contains(z.min) && room.expand(0.1).contains(z.max), "{z:?}");
                assert!((z.width() * d.height as f32 - z.height() * d.width as f32).abs() < 5.0);
            }
        }
        assert!(arrange(&[], room).is_empty());
        let above = arrange(&screens(cases[2]), room);
        assert!((above[1].max.y - above[0].min.y).abs() < 0.1, "l'écran du dessus touche celui du dessous");
        let left = arrange(&screens(cases[1]), room);
        assert!(left[1].max.x <= left[0].min.x + 0.1 && left[1].min.y > left[0].min.y);
    }

    #[test]
    fn densite_absente_sans_dimensions() {
        let mut d = demo::inventory().displays.remove(0);
        assert!((pixels_per_inch(&d).unwrap() - 110.4).abs() < 1.0);
        d.width_cm.value = Some(0.0);
        assert_eq!(pixels_per_inch(&d), None);
    }

    #[test]
    fn nom_garde_seulement_s_il_differe() {
        let mut p = Probe::new(Page::Displays, |_| {});
        let d = demo::inventory().displays.remove(0);
        rename(&mut p.shell.app, &d, "OLED 27 pouces");
        assert!(p.commands().is_empty());
        rename(&mut p.shell.app, &d, " Bureau ");
        assert_eq!(p.shell.app.prefs.monitor_names[&d.id], "Bureau");
        rename(&mut p.shell.app, &d, "");
        assert!(p.shell.app.prefs.monitor_names.is_empty());
        assert_eq!(p.commands().len(), 2);
    }

    #[test]
    fn nom_et_dalle_se_saisissent() {
        let mut p = Probe::new(Page::Displays, |_| {});
        p.click("Personnaliser dans Orbit");
        p.click("Nom de l’écran Écran secondaire");
        p.step(&[rust_glass::input::Event::Text("!".into())]);
        assert!(p.commands().is_empty(), "rien avant la fin de la saisie");
        p.step(&[rust_glass::input::Event::Key(rust_glass::input::Key::Enter)]);
        p.wait(3);
        assert!(matches!(p.commands()[..], [Command::Preferences(ref x)] if x.monitor_names["DISPLAY2"].contains('!')));
        p.click("Non renseignée");
        p.click("OLED");
        assert!(matches!(p.commands()[..], [Command::Preferences(ref x)] if x.monitor_panels["DISPLAY2"] == "OLED"));
    }

    /// Dispositions inhabituelles et sections ouvertes.
    #[test]
    #[ignore = "demande une carte graphique"]
    fn regarde_dispositions() {
        for (name, places) in
            [("seul", vec![(0, 0, 3440, 1440)]), ("dessus", vec![(0, 0, 2560, 1440), (320, -1080, 1920, 1080), (-1080, -300, 1080, 1920)])]
        {
            demo::capture(&mut demo::shell(Page::Displays).0, 900, 700, &format!("disposition {name}"), |_, s| {
                let mut list = screens(&places);
                list.iter_mut().enumerate().for_each(|(i, d)| (d.id, d.primary) = (i.to_string(), i == 0));
                s.app.inventory.as_mut().unwrap().displays = list;
            });
        }
    }
}
