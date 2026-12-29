//! Réparer, nettoyer, applis intégrées, DNS et outils de Windows.
use super::settings::confirm;
use crate::core::Command;
use crate::maintain::{ACTIONS, APPS, Action, DNS, FEATURES, Job, TOOLS};
use crate::ui::kit;
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct State {
    dns: usize,
    apps: BTreeSet<&'static str>,
    /// Ce qui attend un « oui » : travail, titre, message, bouton.
    ask: Option<(Job, String, String, String)>,
    open: bool,
}

fn run(app: &mut AppState, job: Job) {
    app.maintain.message = None;
    app.maintain.busy = Some(job.clone());
    app.core.send(Command::Maintain(job));
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    if !app.maintain.asked && app.maintain.busy.is_none() {
        app.maintain.asked = true;
        app.maintain.busy = Some(Job::Read);
        app.core.send(Command::Maintain(Job::Read));
    }
    let ready = matches!(app.maintain.busy, None | Some(Job::Read));
    if let Some(m) = &app.maintain.message {
        ui.card(|ui| kit::note(ui, m));
    }
    for list in ACTIONS.chunk_by(|a, b| a.group == b.group) {
        if list[0].group == FEATURES {
            apps(ui, app, st, ready);
            dns(ui, app, st, ready);
        }
        ui.card(|ui| {
            kit::line(ui, list[0].group, 15.0, Weight::Semibold, INK);
            for a in list {
                action(ui, app, st, a, ready);
            }
        });
    }
    kit::panel(ui, Icon::Grid, "Outils de Windows", |ui| {
        let n = kit::columns(ui, 230.0, 4);
        for start in (0..TOOLS.len()).step_by(n) {
            ui.grid(n, 8.0, |ui, c| {
                if let Some((name, _)) = TOOLS.get(start + c) {
                    let w = ui.available_width();
                    if ui.add(Button::new(name).width(w)).clicked() {
                        app.core.send(Command::OpenTool(start + c));
                    }
                }
            });
        }
    });
    let (title, message, yes) = st.ask.as_ref().map_or(("", "", ""), |(_, t, m, y)| (t, m, y));
    if confirm(ui.ctx, "maintain", &mut st.open, title, message, yes)
        && let Some((job, ..)) = st.ask.take()
    {
        if matches!(job, Job::Remove(_)) {
            st.apps.clear();
        }
        run(app, job);
    }
}

fn action(ui: &mut Ui, app: &mut AppState, st: &mut State, a: &'static Action, ready: bool) {
    let running = matches!(app.maintain.busy, Some(Job::Run { id, .. }) if id == a.id);
    let text = if running { format!("{}\nEn cours… Vous pouvez continuer à utiliser le PC.", a.effect) } else { a.effect.to_string() };
    kit::setting(ui, a.title, &text, if a.undo.is_some() { 224.0 } else { 130.0 }, |ui| {
        ui.add_enabled(ready, |ui| {
            for (label, undo) in [(a.button, false)].into_iter().chain(a.undo.map(|l| (l, true))) {
                // Plusieurs lignes ont le même bouton : l'identifiant et le nom lu portent aussi le titre.
                let r = ui.add(Button::new(label).id(Id::new(("maintain", a.id, undo))));
                ui.ctx.access_label(r.id, format!("{label} : {}", a.title));
                if r.clicked() {
                    let job = Job::Run { id: a.id, undo };
                    if undo || a.risk.is_empty() {
                        run(app, job);
                    } else {
                        st.ask = Some((job, format!("{label} : {} ?", a.title), a.risk.into(), label.into()));
                        st.open = true;
                    }
                }
            }
        });
    });
}

fn dns(ui: &mut Ui, app: &mut AppState, st: &mut State, ready: bool) {
    kit::panel(ui, Icon::Network, "DNS", |ui| {
        kit::body(ui, "L’annuaire qui traduit le nom d’un site en adresse. Les demandes sont chiffrées si le réseau le permet.");
        ui.horizontal(|ui| {
            let names = DNS.map(|d| d.name);
            ComboBox::new(&mut st.dns, &names).width(210.0).show(ui);
            ui.add_enabled(ready, |ui| {
                if ui.add(Button::new("Appliquer").icon(Icon::Check)).clicked() {
                    run(app, Job::Dns(st.dns));
                }
            });
        });
        kit::note(ui, &format!("{} « Automatique » remet le réglage habituel.", DNS[st.dns].about));
    });
}

fn apps(ui: &mut Ui, app: &mut AppState, st: &mut State, ready: bool) {
    kit::panel(ui, Icon::Trash, "Applis fournies avec Windows", |ui| {
        kit::body(ui, "Cochez celles dont vous ne voulez plus. Elles sont retirées de votre compte, et leurs réglages avec elles.");
        let Some(present) = app.maintain.present.clone() else {
            return kit::empty(ui, "Lecture des applis", "", true);
        };
        let n = kit::columns(ui, 260.0, 3);
        for (title, here) in [("Sur ce PC", true), ("Absentes", false)] {
            let list: Vec<_> = APPS.iter().filter(|a| present.contains(a.id) == here && (here || !a.store.is_empty())).collect();
            if list.is_empty() {
                continue;
            }
            kit::line(ui, title, 13.5, Weight::Medium, MUTED);
            for row in list.chunks(n) {
                ui.grid(n, 8.0, |ui, c| {
                    if let Some(a) = row.get(c) {
                        let mut on = st.apps.contains(a.id);
                        if ui.add(Checkbox::new(&mut on, a.name)).changed() {
                            if on {
                                st.apps.insert(a.id)
                            } else {
                                st.apps.remove(a.id)
                            };
                        }
                    }
                });
            }
        }
        let picked = |here: bool| APPS.iter().filter(|a| st.apps.contains(a.id) && present.contains(a.id) == here).collect::<Vec<_>>();
        let (remove, install) = (picked(true), picked(false));
        ui.horizontal(|ui| {
            ui.add_enabled(ready && !remove.is_empty(), |ui| {
                if ui.add(Button::new("Retirer du PC").icon(Icon::Trash)).clicked() {
                    let lost: Vec<_> = remove.iter().filter(|a| a.store.is_empty()).map(|a| a.name).collect();
                    let mut message = remove.iter().map(|a| a.name).collect::<Vec<_>>().join(", ") + ".";
                    if lost.is_empty() {
                        message += " Vous pourrez les réinstaller d’ici.";
                    } else {
                        message += &format!(" Le Microsoft Store ne propose plus : {}.", lost.join(", "));
                    }
                    let job = Job::Remove(remove.iter().map(|a| a.id).collect());
                    st.ask = Some((job, "Retirer ces applis ?".into(), message, "Retirer".into()));
                    st.open = true;
                }
            });
            ui.add_enabled(!install.is_empty() && !app.apps.busy(), |ui| {
                if ui.add(Button::new("Réinstaller").icon(Icon::Download)).clicked() {
                    app.core.send(Command::Install(install.iter().map(|a| format!("msstore:{}", a.store)).collect()));
                    st.apps.clear();
                    app.maintain.message = Some("Réinstallation lancée. Un message dira quand c’est fini.".into());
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

    fn present() -> BTreeSet<&'static str> {
        APPS.iter().step_by(2).map(|a| a.id).collect()
    }
    fn ready() -> Probe {
        let mut p = Probe::new(Page::Maintain, |_| {});
        p.wait(2);
        assert_eq!(p.commands(), [Command::Maintain(Job::Read)]);
        p.receive(Event::Maintain(present(), None));
        p.wait(5);
        p
    }

    #[test]
    fn demande_avant_de_supprimer_et_une_chose_a_la_fois() {
        let mut p = ready();
        p.click("Vider : Corbeille");
        p.wait(20);
        assert_eq!(p.commands(), [], "rien avant le oui");
        p.click("Vider");
        assert_eq!(p.commands(), [Command::Maintain(Job::Run { id: "recycle-bin", undo: false })]);
        p.wait(40);
        p.click("Vider : Vider le cache DNS");
        assert_eq!(p.commands(), [], "un travail à la fois");
        p.receive(Event::Maintain(present(), Some("Corbeille : terminé.".into())));
        p.wait(5);
        p.click("Vider : Vider le cache DNS");
        assert_eq!(p.commands(), [Command::Maintain(Job::Run { id: "dns-cache", undo: false })]);
    }

    #[test]
    fn retire_seulement_les_applis_cochees() {
        let mut p = ready();
        let here = APPS.iter().find(|a| present().contains(a.id) && !a.store.is_empty()).unwrap();
        p.click(here.name);
        p.click("Retirer du PC");
        p.wait(20);
        p.click("Retirer");
        assert_eq!(p.commands(), [Command::Maintain(Job::Remove(vec![here.id]))]);
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_entretien() {
        for (w, h) in [(1280, 3000), (1280, 820), (640, 1800)] {
            demo::capture(&mut demo::shell(Page::Maintain).0, w, h, &format!("Entretien {w}x{h}"), |h, s| {
                s.app.apply(&mut h.ctx, Event::Maintain(present(), Some("Fichiers temporaires : 1,2 Go libérés.".into())));
            });
        }
    }
}
