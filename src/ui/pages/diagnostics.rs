//! Verdict, constats et leurs preuves.
use crate::diagnostics::engine::{Finding, Quality, Severity, evaluate};
use crate::format;
use crate::model::*;
use crate::ui::kit::{self, badge, body, note, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

/// Ce qui a servi au dernier calcul.
type Key = (i64, i64, usize);

/// Un constat déjà vu, pour l'historique de la page.
struct Seen {
    id: String,
    title: String,
    severity: Severity,
    at: i64,
}

#[derive(Default)]
pub struct State {
    key: Option<Key>,
    findings: Vec<Finding>,
    ignored: Vec<String>,
    show_ignored: bool,
    timeline: Vec<Seen>,
}

fn key(app: &AppState) -> Key {
    (
        app.live.as_ref().map_or(0, |l| l.timestamp),
        app.inventory.as_ref().map_or(0, |i| i.timestamp),
        app.history.len(),
    )
}

impl State {
    /// Garde les constats, les plus graves d'abord, et note les nouveaux.
    fn set(&mut self, mut findings: Vec<Finding>) {
        findings.sort_by_key(|f| rank(f.severity));
        for f in &findings {
            // Le même constat n'est noté qu'une fois par quart d'heure.
            if !self.timeline.iter().any(|e| e.id == f.id && f.timestamp - e.at < 15 * 60_000) {
                self.timeline.push(Seen { id: f.id.clone(), title: f.title.clone(), severity: f.severity, at: f.timestamp });
            }
        }
        let extra = self.timeline.len().saturating_sub(100);
        self.timeline.drain(..extra);
        self.findings = findings;
    }

    fn ignore(&mut self, id: &str) {
        match self.ignored.iter().position(|x| x == id) {
            Some(i) => drop(self.ignored.remove(i)),
            None => self.ignored.push(id.into()),
        }
    }
}

fn rank(s: Severity) -> u8 {
    match s {
        Severity::Critical => 0,
        Severity::Warning => 1,
        Severity::Info => 2,
    }
}

fn severity(s: Severity) -> (Icon, Color, &'static str) {
    match s {
        Severity::Critical => (Icon::Warning, RED, "Critique"),
        Severity::Warning => (Icon::Warning, ORANGE, "Attention"),
        Severity::Info => (Icon::Info, MUTED, "Information"),
    }
}

fn quality(q: Quality) -> &'static str {
    match q {
        Quality::Measured => "Mesurée",
        Quality::Partial => "Partielle",
        Quality::Unavailable => "Indisponible",
    }
}

fn value(v: Option<f64>, unit: &str, missing: &str) -> String {
    v.map_or(missing.into(), |v| format!("{} {unit}", format::number(v, 1)).trim_end().into())
}

/// Titre, icône et couleur du verdict.
fn verdict(measured: bool, findings: &[Finding], ignored: &[String]) -> (String, Icon, Color) {
    let n = findings.iter().filter(|f| f.severity != Severity::Info && !ignored.contains(&f.id)).count();
    match n {
        _ if n > 0 => (format!("{n} point{} à voir", if n > 1 { "s" } else { "" }), Icon::Warning, ORANGE),
        _ if !measured => ("En attente de mesures".into(), Icon::Clock, MUTED),
        _ => ("Rien à signaler sur ce qui a été mesuré".into(), Icon::Shield, GREEN),
    }
}

/// Dessine un constat. Rend `true` si on veut l'ignorer, ou le réactiver.
fn finding(ui: &mut Ui, f: &Finding, ignored: bool) -> bool {
    let (icon, color, label) = severity(f.severity);
    ui.card(|ui| {
        let w = ui.available_width();
        let l = ui.layout_text(&f.title, &TextStyle::new(17.0).weight(Weight::Semibold).wrap(w - 150.0));
        let head = ui.allocate(vec2(w, l.size.y.max(26.0)));
        ui.painter().icon(vec2(head.left() + 11.0, head.top() + 12.0), 21.0, icon, color);
        ui.painter().text(vec2(head.left() + 34.0, head.top() + 1.0), &l, INK);
        ui.row_in_rect("badge", Rect { min: head.min, max: vec2(head.right(), head.top() + 26.0) }, |ui| {
            ui.horizontal_right(|ui| badge(ui, label, color));
        });
        body(ui, f.explanation);
        ui.space(4.0);
        let window = if f.window_ms > 0 { format!("{} s", format::number(f.window_ms as f64 / 1000.0, 0)) } else { "Instantané".into() };
        let evidence = [
            ("Mesure", f.metric.to_string()),
            ("Observé", value(f.observed, f.unit, format::UNAVAILABLE)),
            ("Seuil", value(f.threshold, f.unit, "Aucun")),
            ("Fenêtre", window),
            ("Relevés", format::number(f.samples as f64, 0)),
            ("Qualité", quality(f.quality).into()),
        ];
        let columns = if w >= 860.0 { 6 } else { 3 };
        for row in evidence.chunks(columns) {
            ui.grid(columns, 12.0, |ui, i| {
                let Some((name, v)) = row.get(i) else { return };
                let r = ui.allocate(vec2(ui.available_width(), 40.0));
                text(ui, r.min, name, 12.5, Weight::Regular, FAINT, r.width());
                text(ui, r.min + vec2(0.0, 17.0), v, 14.0, Weight::Semibold, INK, r.width());
            });
        }
        note(ui, f.limitations);
        ui.separator();
        // L'action à gauche, le bouton « Ignorer » à droite.
        let t = ui.layout_text(f.action, &TextStyle::new(13.5).weight(Weight::Medium).wrap(w - 150.0));
        let r = ui.allocate(vec2(w, t.size.y.max(30.0)));
        ui.painter().icon(vec2(r.left() + 8.0, r.center().y), 15.0, Icon::ChevronRight, MUTED);
        ui.painter().text(vec2(r.left() + 26.0, r.center().y - t.size.y * 0.5), &t, INK);
        let label = if ignored { "Réactiver" } else { "Ignorer" };
        ui.row_in_rect("ignore", r, |ui| ui.horizontal_right(|ui| ui.add(Button::new(label).small()).clicked()))
    })
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let k = key(app);
    if st.key != Some(k) {
        st.key = Some(k);
        st.set(evaluate(&app.history, app.inventory.as_deref(), now()));
    }

    let (title, icon, color) = verdict(app.live.is_some(), &st.findings, &st.ignored);
    ui.card(|ui| {
        let w = ui.available_width();
        let r = ui.allocate(vec2(w, 60.0));
        let disc = rect(r.left(), r.top() + 2.0, 56.0, 56.0);
        ui.painter().fill(disc, Corner::Capsule, color.fade(0.15));
        ui.painter().icon(disc.center(), 28.0, icon, color);
        text(ui, vec2(r.left() + 72.0, r.top() + 5.0), &title, 23.0, Weight::Bold, INK, w - 72.0);
        let n = app.history.len();
        let s = if n > 1 { "s" } else { "" };
        let mut detail = format!("{} mesure{s} analysée{s}", format::number(n as f64, 0));
        if let Some(l) = &app.live {
            detail += &format!(" · dernier relevé à {}", format::time(l.timestamp));
        }
        text(ui, vec2(r.left() + 72.0, r.top() + 35.0), &detail, 13.5, Weight::Regular, MUTED, w - 72.0);
        note(ui, "L’absence d’alerte ne prouve pas l’absence de panne : Orbit ne juge que ce qu’il a pu mesurer.");
    });

    let mut clicked = None;
    let mut hidden = 0;
    for f in &st.findings {
        let ignored = st.ignored.contains(&f.id);
        hidden += ignored as usize;
        // Identité liée au constat : les suivants ne prennent pas son état quand il disparaît.
        if (!ignored || st.show_ignored)
            && ui.scope_id(Id::new(("finding", &f.id)), |ui| finding(ui, f, ignored)).0
        {
            clicked = Some(f.id.clone());
        }
    }
    if let Some(id) = clicked {
        st.ignore(&id);
        ui.ctx.request_relayout();
    }

    ui.horizontal(|ui| {
        if ui.add(Button::new("Voir les courbes").icon(Icon::Wave)).clicked() {
            app.navigate(Page::Performance);
            ui.ctx.request_relayout();
        }
        if hidden > 0 {
            let label = if st.show_ignored { "Masquer les ignorés".into() } else { format!("Montrer les ignorés ({hidden})") };
            if ui.add(Button::new(&label).icon(Icon::Eye)).clicked() {
                st.show_ignored = !st.show_ignored;
            }
        }
    });

    let action = (!st.timeline.is_empty()).then_some("Effacer");
    let clear = kit::panel_action(ui, Icon::Clock, "Observations depuis l’ouverture", action, |ui| {
        if st.timeline.is_empty() {
            body(ui, "Les constats apparaîtront ici avec leur heure.");
        }
        ui.spacing = 4.0;
        for e in st.timeline.iter().rev().take(20) {
            let (icon, color, label) = severity(e.severity);
            let r = ui.allocate(vec2(ui.available_width(), 26.0));
            ui.painter().icon(vec2(r.left() + 8.0, r.center().y), 15.0, icon, color);
            text(ui, r.min + vec2(26.0, 4.0), &format::date_time(e.at), 13.0, Weight::Regular, MUTED, 120.0);
            text(ui, r.min + vec2(152.0, 4.0), &e.title, 13.5, Weight::Medium, INK, r.width() - 250.0);
            text(ui, vec2(r.right() - 82.0, r.top() + 4.0), label, 13.0, Weight::Regular, FAINT, 82.0);
        }
    });
    if clear {
        st.timeline.clear();
    }
    note(
        ui,
        "Une charge prolongée demande au moins 30 secondes d’observation, quatre mesures et 80 % de valeurs présentes. \
         Les seuils sont indicatifs.",
    );
}

/// Un `Shell` déjà rempli et sans événement en attente : un test peut y placer des résultats en cache avant la première image.
#[cfg(test)]
pub(super) fn still(page: Page) -> crate::ui::Shell {
    use crate::{core, demo};
    let (commands, _) = std::sync::mpsc::channel();
    let b = core::Bootstrap {
        preferences: Preferences { page, ..Default::default() },
        history: demo::history(180),
        lab: vec![demo::lab("1", "Jeu, réglages d’usine", true), demo::lab("2", "Jeu, undervolt", true)],
        ..Default::default()
    };
    let mut s = crate::ui::Shell::new(core::Core(commands), std::sync::mpsc::channel().1, b);
    s.app.inventory = Some(Box::new(demo::inventory()));
    s.app.live = Some(Box::new(demo::live(180, now())));
    s
}

/// Un écran sans carte graphique, pour cliquer par nom de contrôle.
#[cfg(test)]
pub(super) struct Screen(rust_glass::headless::HeadlessSoftware);

#[cfg(test)]
impl Screen {
    pub fn new(width: u32, height: u32) -> Self {
        let mut s = rust_glass::headless::HeadlessSoftware::new(width, height);
        s.ctx.set_accessibility(true);
        Self(s)
    }
    fn run(&mut self, app: &mut crate::ui::Shell, frames: usize) {
        (0..frames).for_each(|_| self.0.step(app, 1.0 / 30.0, &[]));
    }
    /// Le dernier contrôle de ce nom : un dialogue est dessiné après la page.
    pub fn click(&mut self, app: &mut crate::ui::Shell, name: &str) {
        use rust_glass::input::Event::*;
        self.run(app, 4);
        let at = self.0.ctx.access_nodes().iter().rev().find(|n| n.label == name).unwrap_or_else(|| panic!("« {name} » introuvable"));
        let at = at.rect.center();
        for e in [PointerMoved(at), PointerDown, PointerUp] {
            self.0.step(app, 1.0 / 30.0, &[e]);
        }
        self.0.step(app, 1.0 / 30.0, &[PointerLeft]);
        self.run(app, 30);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn sample(id: &str, severity: Severity, title: &str) -> Finding {
        Finding {
            id: id.into(),
            severity,
            title: title.into(),
            metric: "Fournisseurs en défaut",
            observed: Some(97.4),
            threshold: Some(90.0),
            unit: "%",
            window_ms: 57_000,
            samples: 20,
            quality: Quality::Measured,
            explanation: "La charge est restée au-dessus du seuil pendant la fenêtre observée.",
            limitations: "Observation statistique, pas un diagnostic de panne. Les pics entre deux mesures ne sont pas détectés.",
            action: "Identifier les processus les plus consommateurs dans le Gestionnaire des tâches.",
            timestamp: now(),
        }
    }

    #[test]
    fn verdict_et_gravite() {
        let f = vec![sample("a", Severity::Info, "A"), sample("b", Severity::Warning, "B"), sample("c", Severity::Critical, "C")];
        assert_eq!(verdict(true, &f, &[]).0, "2 points à voir");
        assert_eq!(verdict(true, &f, &["b".into()]).0, "1 point à voir");
        assert_eq!(verdict(true, &f[..1], &[]).0, "Rien à signaler sur ce qui a été mesuré");
        assert_eq!(verdict(false, &[], &[]).0, "En attente de mesures");
        let mut st = State::default();
        st.set(f.clone());
        st.set(f);
        assert_eq!(st.findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
        assert_eq!(st.timeline.len(), 3, "le même constat n'est pas noté deux fois de suite");
        st.ignore("a");
        st.ignore("a");
        assert!(st.ignored.is_empty());
        assert_eq!(value(None, "%", "Aucun"), "Aucun");
        assert_eq!(value(Some(3.0), "", "Aucun"), "3");
    }

    /// Un `Shell` dont le résultat est déjà en cache : `evaluate` n'est pas appelé.
    fn shell(findings: Vec<Finding>) -> crate::ui::Shell {
        let mut s = still(Page::Diagnostics);
        s.pages.diagnostics.key = Some(key(&s.app));
        s.pages.diagnostics.set(findings);
        s
    }

    #[test]
    fn ignorer_puis_montrer() {
        let mut s = shell(vec![sample("a", Severity::Warning, "A")]);
        let mut screen = Screen::new(1000, 900);
        screen.click(&mut s, "Ignorer");
        assert_eq!(s.pages.diagnostics.ignored, ["a"]);
        screen.click(&mut s, "Montrer les ignorés (1)");
        screen.click(&mut s, "Réactiver");
        assert!(s.pages.diagnostics.ignored.is_empty());
        screen.click(&mut s, "Effacer");
        assert!(s.pages.diagnostics.timeline.is_empty());
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_des_constats() {
        demo::capture(&mut shell(vec![]), 900, 620, "g diagnostics vide", |_, _| {});
        let mut last = sample("c", Severity::Info, "Sources matérielles partiellement disponibles");
        (last.observed, last.threshold, last.window_ms) = (None, None, 0);
        let f = vec![sample("a", Severity::Warning, "Processeur saturé"), sample("b", Severity::Critical, &"Stockage".repeat(12)), last];
        demo::capture(&mut shell(f.clone()), 900, 1350, "g diagnostics 900", |_, _| {});
        demo::capture(&mut shell(f), 1280, 1150, "g diagnostics 1280", |_, s| s.pages.diagnostics.ignore("b"));
    }
}
