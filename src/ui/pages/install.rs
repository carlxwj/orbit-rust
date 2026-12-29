//! Les applis à installer : catalogue à cocher, liste à garder dans un fichier, suivi de l'installation.
use super::focus::primary;
use crate::apps::{Step, catalog, name};
use crate::core::Command;
use crate::logic::normalize;
use crate::ui::kit::{self, text};
use crate::ui::state::{AppState, Apps};
use crate::ui::theme::*;
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;

const ROW: f32 = 50.0;
const BAR: f32 = 64.0;

#[derive(Default)]
pub struct State {
    query: String,
    /// 0 = toutes, sinon rang de la catégorie plus un.
    filter: usize,
}

pub(super) fn matches(terms: &[&str], parts: [&str; 3]) -> bool {
    // Sans recherche, rien à calculer : la page est redessinée souvent.
    terms.is_empty() || {
        let all = normalize(&parts.join(" "));
        terms.iter().all(|t| all.contains(t))
    }
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    kit::panel(ui, Icon::Folder, "Ma liste", |ui| {
        kit::body(
            ui,
            "Avant de formater : cochez les applis de ce PC, puis enregistrez la liste sur une clé USB. Après : ouvrez-la ici et installez tout.",
        );
        let reading = app.apps.reading;
        let narrow = ui.available_width() < 560.0;
        let buttons = |ui: &mut Ui, app: &mut AppState, first: bool| {
            if first {
                ui.add_enabled(!reading, |ui| {
                    let label = if reading { "Lecture en cours…" } else { "Cocher les applis de ce PC" };
                    if ui.add(Button::new(label).icon(Icon::Desktop)).clicked() {
                        app.apps.reading = true;
                        app.core.send(Command::ReadApps);
                    }
                });
            }
            if !first || !narrow {
                ui.add_enabled(!app.apps.selected.is_empty(), |ui| {
                    if ui.add(Button::new("Enregistrer").icon(Icon::Download)).clicked() {
                        app.core.send(Command::SaveAppList(app.apps.selected.clone()));
                    }
                });
                if ui.add(Button::new("Ouvrir").icon(Icon::Folder)).clicked() {
                    app.core.send(Command::OpenAppList);
                }
            }
        };
        ui.horizontal(|ui| buttons(ui, app, true));
        if narrow {
            ui.horizontal(|ui| buttons(ui, app, false));
        }
        if reading {
            kit::note(ui, "La lecture peut prendre une quinzaine de secondes. Vous pouvez continuer à cocher.");
        }
    });

    ui.horizontal(|ui| {
        let w = (ui.available_width() - 220.0).clamp(160.0, 360.0);
        let field = ui.add(TextEdit::new(&mut st.query).hint("Chercher une appli").search().width(w));
        ui.ctx.access_label(field.id, "Chercher une appli");
        let mut names = vec!["Toutes les catégories"];
        names.extend(catalog().iter().map(|c| c.0));
        ComboBox::new(&mut st.filter, &names).width(200.0).show(ui);
    });

    let query = normalize(&st.query);
    let terms: Vec<&str> = query.split_whitespace().collect();
    let mut found = false;
    let extra: Vec<String> = app.apps.extra.iter().filter(|i| st.filter == 0 && matches(&terms, [i, "", ""])).cloned().collect();
    let extra: Vec<Row> = extra.iter().map(|i| Row { id: i, name: i, about: "Hors catalogue" }).collect();
    if !extra.is_empty() {
        found = true;
        group(ui, &mut app.apps, "Autres applis de votre liste", &extra);
    }
    for (i, (category, list)) in catalog().iter().enumerate() {
        if st.filter != 0 && st.filter != i + 1 {
            continue;
        }
        let rows: Vec<Row> = list
            .iter()
            .filter(|a| matches(&terms, [a.name, a.about, a.id]))
            .map(|a| Row { id: a.id, name: a.name, about: a.about })
            .collect();
        if !rows.is_empty() {
            found = true;
            group(ui, &mut app.apps, category, &rows);
        }
    }
    if !found {
        ui.card(|ui| kit::empty(ui, "Aucune appli trouvée", "Essayez un autre mot, ou toutes les catégories.", false));
    }
    kit::note(
        ui,
        "Les applis viennent de leur éditeur ou du Microsoft Store, par winget, l’outil de Windows. Windows peut demander votre accord pour chacune.",
    );
    // La barre flottante ne doit pas cacher la fin.
    ui.space(BAR + 8.0);
}

struct Row<'a> {
    id: &'a str,
    name: &'a str,
    about: &'a str,
}

fn group(ui: &mut Ui, apps: &mut Apps, title: &str, rows: &[Row]) {
    ui.card(|ui| {
        ui.spacing = 4.0;
        kit::line(ui, title, 15.0, Weight::Semibold, INK);
        let n = kit::columns(ui, 240.0, 4);
        for line in rows.chunks(n) {
            let r = ui.allocate(vec2(ui.available_width(), ROW));
            let w = (r.width() - 8.0 * (n - 1) as f32) / n as f32;
            for (c, a) in line.iter().enumerate() {
                item(ui, apps, a, rect(r.left() + c as f32 * (w + 8.0), r.top(), w, ROW));
            }
        }
    });
}

/// Ce qui remplace la description : l'état de l'installation, ou la présence sur le PC.
fn status<'a>(apps: &'a Apps, a: &Row<'a>) -> (&'a str, Color) {
    match apps.step(a.id) {
        Some(Step::Waiting) => ("En attente", MUTED),
        Some(Step::Installing) => ("Installation en cours…", INK),
        Some(Step::Failed(why)) => (why, ORANGE),
        Some(Step::Restart) => ("Installée, redémarrez le PC", ORANGE),
        _ if apps.installed.contains(a.id) => ("Installée", GREEN),
        _ => (a.about, FAINT),
    }
}

fn item(ui: &mut Ui, apps: &mut Apps, a: &Row, zone: Rect) {
    let id = ui.make_id(("app", a.id));
    let on = apps.selected.contains(a.id);
    let r = ui.interact(id, zone, Sense::Click);
    ui.ctx.focusable(id);
    let (about, color) = status(apps, a);
    if let Some(n) = ui.access(id, Role::CheckBox, zone) {
        n.label(a.name).toggled(on);
    }
    // 250 applis : seules celles qu'on voit sont dessinées.
    if zone.intersect(ui.clip).is_positive() {
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let h = ui.ctx.animate_bool(id.with("hover"), r.hovered, Tuning::SNAP);
        let accent = ui.ctx.theme.accent;
        let b = Rect::from_center_size(vec2(zone.left() + 21.0, zone.center().y), vec2(20.0, 20.0));
        let mut p = ui.painter();
        p.fill(zone, 12.0, Color::white(if on { 0.10 } else { 0.0 } + 0.06 * h));
        if on {
            p.fill(b, 6.0, accent);
            p.icon(b.center(), 14.0, Icon::Check, NIGHT);
        } else {
            p.stroke(b, 6.0, 1.5, Color::white(0.38));
        }
        let (x, w) = (zone.left() + 42.0, zone.width() - 52.0);
        text(ui, vec2(x, zone.top() + 6.0), a.name, 14.0, Weight::Medium, INK, w);
        text(ui, vec2(x, zone.top() + 26.0), about, 12.5, Weight::Regular, color, w);
        ui.focus_ring(id, zone, 12.0);
    }
    let r = r.on_hover_text(ui, about);
    if r.clicked() {
        if on {
            apps.selected.remove(a.id);
        } else {
            apps.selected.insert(a.id.into());
        }
    }
}

/// Le résumé et le bouton, toujours visibles en bas de la page dès qu'une appli est cochée.
pub fn bar(ctx: &mut Context, app: &mut AppState, page: Rect, glass: Material) {
    let busy = app.apps.busy();
    if app.apps.selected.is_empty() && !busy {
        return;
    }
    let wanted = app.apps.to_install();
    let w = (page.width() - 44.0).min(640.0);
    let zone = rect(page.center().x - w * 0.5, page.bottom() - BAR - 16.0, w, BAR);
    let plural = |n: usize, one: &str, many: &str| if n > 1 { format!("{n} {many}") } else { format!("{n} {one}") };
    let (title, detail) = if busy {
        let steps = &app.apps.steps;
        let current = steps.iter().position(|(_, s)| *s == Step::Installing).unwrap_or(0);
        let left = steps.iter().filter(|(_, s)| *s == Step::Waiting).count();
        let end = if left == 0 { "Dernière appli.".into() } else { format!("Encore {left} après. Gardez Orbit ouvert.") };
        (format!("{} sur {} : {}", current + 1, current + 1 + left, name(&steps[current].0)), end)
    } else if wanted.is_empty() {
        (plural(app.apps.selected.len(), "appli cochée", "applis cochées"), "Tout est déjà installé.".into())
    } else {
        (plural(wanted.len(), "appli à installer", "applis à installer"), "Installer accepte leurs licences.".to_string())
    };
    Panel::new("install-bar", zone).padding(0.0).corner(Corner::Capsule).material(glass).show(ctx, |ui| {
        let buttons = rect(zone.right() - 290.0, zone.top(), 278.0, BAR);
        let room = buttons.left() - zone.left() - 32.0;
        text(ui, vec2(zone.left() + 24.0, zone.top() + 12.0), &title, 14.5, Weight::Semibold, INK, room);
        text(ui, vec2(zone.left() + 24.0, zone.top() + 34.0), &detail, 12.5, Weight::Regular, MUTED, room);
        ui.row_in_rect("actions", buttons, |ui| {
            ui.horizontal_right(|ui| {
                if busy {
                    let more = app.apps.steps.iter().any(|(_, s)| *s == Step::Waiting);
                    ui.add_enabled(more, |ui| {
                        if ui.add(Button::new("Annuler la suite").icon(Icon::Close)).clicked() {
                            app.core.send(Command::InstallCancel);
                        }
                    });
                    return;
                }
                if primary(ui, Icon::Download, "Installer", !wanted.is_empty()) {
                    // Visible tout de suite ; le cœur renvoie ensuite la vraie file.
                    app.apps.steps = wanted.iter().map(|i| (i.clone(), Step::Waiting)).collect();
                    app.core.send(Command::Install(wanted));
                }
                if ui.add(Button::new("Tout décocher")).clicked() {
                    app.apps.selected.clear();
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Event;
    use crate::demo;
    use crate::model::Page;
    use std::collections::BTreeSet;

    fn ids(l: &[&str]) -> BTreeSet<String> {
        l.iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn rien_de_coche_puis_installation() {
        let mut p = Probe::new(Page::Install, |_| {});
        assert!(p.find("Installer").is_none(), "rien n'est coché d'avance");
        p.click("Firefox");
        p.click("Brave");
        p.click("Brave");
        p.click("Installer");
        assert_eq!(p.commands(), [Command::Install(vec!["Mozilla.Firefox".into()])]);
        assert!(p.find("Installer").is_none(), "pas de second clic");
        p.receive(Event::Installs(vec![("Mozilla.Firefox".into(), Step::Installed)]));
        assert!(p.shell.app.apps.to_install().is_empty());
    }

    #[test]
    fn liste_ouverte_et_applis_du_pc() {
        let mut p = Probe::new(Page::Install, |_| {});
        p.click("Cocher les applis de ce PC");
        p.receive(Event::Apps(Some(ids(&["Valve.Steam", "Inconnue.Appli"]))));
        p.receive(Event::AppList(ids(&["VideoLAN.VLC"])));
        p.wait(5);
        assert!(!p.shell.app.apps.reading && p.find("Inconnue.Appli").is_some());
        assert_eq!(p.shell.app.apps.to_install(), ["VideoLAN.VLC"], "ce qui est là n'est pas réinstallé");
        p.click("Enregistrer");
        let all = ids(&["Valve.Steam", "Inconnue.Appli", "VideoLAN.VLC"]);
        assert_eq!(p.commands(), [Command::ReadApps, Command::SaveAppList(all)]);
    }

    #[test]
    fn recherche_sans_accents() {
        assert!(matches(&["ecran"], ["OBS", "Enregistrer l’écran", ""]) && !matches(&["ecran", "vlc"], ["OBS", "écran", ""]));
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_installation() {
        let steps = || {
            let s = [Step::Installed, Step::Failed("Fichier différent de celui annoncé, refusé par sécurité.".into()), Step::Installing];
            let apps = ["Brave.Brave", "Google.Chrome", "Mozilla.Firefox", "Vivaldi.Vivaldi"];
            apps.iter().map(|a| a.to_string()).zip(s.into_iter().chain([Step::Waiting])).collect::<Vec<_>>()
        };
        for (w, h) in [(1280, 820), (900, 620), (640, 480)] {
            demo::capture(&mut demo::shell(Page::Install).0, w, h, &format!("Installation coché {w}"), |h, s| {
                let long = format!("Editeur.{}", "W".repeat(100));
                s.app.apply(&mut h.ctx, Event::Apps(Some(ids(&["Google.Chrome", &long]))));
                s.app.apply(&mut h.ctx, Event::AppList(ids(&["Brave.Brave", "Mozilla.Firefox"])));
            });
            demo::capture(&mut demo::shell(Page::Install).0, w, h, &format!("Installation en cours {w}"), |h, s| {
                s.app.apply(&mut h.ctx, Event::AppList(steps().into_iter().map(|s| s.0).collect()));
                s.app.apply(&mut h.ctx, Event::Installs(steps()));
            });
        }
    }
}
