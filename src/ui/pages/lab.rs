//! Performance Lab : enregistrer, relire et comparer des sessions de mesure.
use crate::core::{Command, ExportFormat};
use crate::diagnostics::lab::{LabMetric, LabSession, LabSummary, summary};
use crate::diagnostics::statistics::Summary;
use crate::format;
use crate::model::now;
use crate::ui::chart::{self, Line, Unit};
use crate::ui::kit::{self, badge, body, clickable, note, panel, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::time::Duration;

const MINUTES: [&str; 7] = ["1 min", "2 min", "5 min", "10 min", "15 min", "30 min", "60 min"];
const MINUTE: i64 = 60_000;

/// Résumé et courbes d'une session, refaits seulement quand elle reçoit un point ou se termine.
struct Cached {
    points: usize,
    ended: Option<i64>,
    summary: LabSummary,
    load: Vec<Line>,
    network: Vec<Line>,
}

impl Cached {
    fn new(s: &LabSession, summary: LabSummary) -> Self {
        let line = |&(m, color): &(LabMetric, Color)| {
            s.metrics.contains(&m).then(|| Line {
                label: name(m).into(),
                color,
                points: s.points.iter().map(|p| (p.timestamp, p.get(m))).collect(),
            })
        };
        let load = [(LabMetric::Cpu, CPU), (LabMetric::Gpu, GPU), (LabMetric::Ram, RAM), (LabMetric::Vram, VRAM), (LabMetric::Disk, DISK)];
        Self {
            points: s.points.len(),
            ended: s.ended_at,
            summary,
            load: load.iter().filter_map(line).collect(),
            network: [(LabMetric::Network, GREEN)].iter().filter_map(line).collect(),
        }
    }
    fn fresh(&self, s: &LabSession) -> bool {
        self.points == s.points.len() && self.ended == s.ended_at
    }
}

pub struct State {
    name: String,
    minutes: usize,
    metrics: [bool; 9],
    /// Session affichée en détail ; la plus récente par défaut.
    open: Option<String>,
    compared: [Option<String>; 2],
    /// Session à supprimer, et si la question est posée.
    delete: String,
    asking: bool,
    cache: HashMap<String, Cached>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            name: "Mesure de référence".into(),
            minutes: 0,
            metrics: [true; 9],
            open: None,
            compared: [None, None],
            delete: String::new(),
            asking: false,
            cache: HashMap::new(),
        }
    }
}

fn name(m: LabMetric) -> &'static str {
    match m {
        LabMetric::Cpu => "Processeur",
        LabMetric::Gpu => "Carte graphique",
        LabMetric::Ram => "Mémoire",
        LabMetric::Vram => "VRAM",
        LabMetric::Disk => "Disques",
        LabMetric::Network => "Réseau",
        LabMetric::OrbitCpu => "Processeur d’Orbit",
        LabMetric::OrbitMemory => "Mémoire d’Orbit",
        LabMetric::CollectorDuration => "Durée d’un relevé",
    }
}

/// Diviseur et unité qui rendent `max` lisible : toute une ligne partage la même unité.
fn scale(m: LabMetric, max: f64) -> (f64, &'static str) {
    let step = |units: [&'static str; 3]| match max.abs() {
        v if v >= 1024f64.powi(3) => (1024f64.powi(3), units[2]),
        v if v >= 1024f64.powi(2) => (1024f64.powi(2), units[1]),
        _ => (1024.0, units[0]),
    };
    match m {
        LabMetric::Network => step(["Ko/s", "Mo/s", "Go/s"]),
        LabMetric::OrbitMemory => step(["Ko", "Mo", "Go"]),
        LabMetric::CollectorDuration => (1.0, "ms"),
        _ => (1.0, "%"),
    }
}

fn cell(v: Option<f64>, div: f64) -> String {
    v.map_or("—".into(), |v| format::number(v / div, 2))
}

/// Écart signé ; absent si une des deux moyennes l'est.
fn gap(a: Option<f64>, b: Option<f64>, div: f64) -> String {
    let (Some(a), Some(b)) = (a, b) else { return "—".into() };
    let t = format::number((b - a) / div, 2);
    if b > a && t != "0" { format!("+{t}") } else { t }
}

fn stats(s: &LabSummary, m: LabMetric) -> Summary {
    s.statistics.iter().find(|x| x.0 == m).map(|x| x.1).unwrap_or_default()
}

fn seconds(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s / 60, s % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s:02} s"),
    }
}

/// Coupe `t` pour qu'il tienne dans `width` (les menus ne coupent pas eux-mêmes).
fn fit(ui: &mut Ui, t: &str, width: f32) -> String {
    let style = TextStyle::new(ui.ctx.theme.body_size).weight(Weight::Semibold);
    let mut out: String = t.chars().take(80).collect();
    let mut cut = out.len() < t.len();
    while ui.layout_text(&out, &style).size.x > width - if cut { 12.0 } else { 0.0 } && out.pop().is_some() {
        cut = true;
    }
    if cut { format!("{}…", out.trim_end()) } else { out }
}

fn check(ui: &mut Ui, on: &mut bool, label: &str) {
    let r = ui.allocate(vec2(ui.available_width(), 30.0));
    let id = ui.make_id(("check", label));
    let resp = ui.interact(id, r, Sense::Click);
    ui.ctx.focusable(id);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if resp.clicked() {
        *on = !*on;
    }
    if let Some(n) = ui.access(id, Role::CheckBox, r) {
        n.label(label).toggled(*on);
    }
    let square = rect(r.left(), r.top() + 5.0, 20.0, 20.0);
    let accent = ui.ctx.theme.accent;
    let mut p = ui.painter();
    if *on {
        p.fill(square, 6.0, accent);
        p.icon(square.center(), 14.0, Icon::Check, NIGHT);
    } else {
        p.fill(square, 6.0, Color::white(0.08));
        p.stroke(square.shrink(0.5), 6.0, 1.0, FAINT);
    }
    text(ui, vec2(r.left() + 29.0, r.top() + 5.5), label, 13.5, Weight::Medium, if *on { INK } else { MUTED }, r.width() - 30.0);
    ui.focus_ring(id, r, 8.0);
}

/// Tableau : la première colonne à gauche, avec son unité, les nombres à droite.
fn table(ui: &mut Ui, first: f32, heads: &[&str], rows: &[(&str, &str, Vec<String>)]) {
    let w = ui.available_width();
    let col = (w - first) / heads.len() as f32;
    let spacing = std::mem::replace(&mut ui.spacing, 0.0);
    let right = |ui: &mut Ui, r: Rect, i: usize, t: &str, size: f32, weight: Weight, color: Color| {
        let l = ui.layout_text(t, &TextStyle::new(size).weight(weight));
        let x = r.left() + first + col * (i + 1) as f32 - l.size.x.min(col - 2.0);
        text(ui, vec2(x, r.top() + 8.0), t, size, weight, color, col - 2.0);
    };
    let head = ui.allocate(vec2(w, 32.0));
    for (i, h) in heads.iter().enumerate() {
        right(ui, head, i, h, 12.0, Weight::Regular, FAINT);
    }
    for (label, unit, cells) in rows {
        let r = ui.allocate(vec2(w, 34.0));
        ui.painter().fill(rect(r.left(), r.top(), w, 1.0), 0.0, Color::white(0.08));
        let u = ui.layout_text(unit, &TextStyle::new(12.5));
        let used = text(ui, r.min + vec2(0.0, 8.0), label, 13.5, Weight::Medium, INK, first - u.size.x - 8.0);
        ui.painter().text(r.min + vec2(used + 6.0, 9.0), &u, FAINT);
        for (i, c) in cells.iter().enumerate() {
            right(ui, r, i, c, 13.0, if i == 0 { Weight::Semibold } else { Weight::Regular }, if i == 0 { INK } else { MUTED });
        }
    }
    ui.spacing = spacing;
}

fn form(ui: &mut Ui, app: &AppState, st: &mut State) {
    ui.grid(2, kit::GAP, |ui, i| {
        ui.spacing = 6.0;
        let w = ui.available_width();
        if i == 0 {
            kit::line(ui, "Nom de la session", 13.0, Weight::Medium, MUTED);
            let r = ui.add(TextEdit::new(&mut st.name).hint("Par exemple : jeu, réglages d’usine").width(w));
            ui.ctx.access_label(r.id, "Nom de la session");
            if let Some((end, _)) = st.name.char_indices().nth(60) {
                st.name.truncate(end);
            }
        } else {
            kit::line(ui, "Durée", 13.0, Weight::Medium, MUTED);
            ComboBox::new(&mut st.minutes, &MINUTES).width(w.min(220.0)).show(ui);
        }
    });
    ui.space(4.0);
    kit::line(ui, "Mesures à enregistrer", 13.0, Weight::Medium, MUTED);
    let n = kit::columns(ui, 170.0, 5);
    let spacing = std::mem::replace(&mut ui.spacing, 2.0);
    for start in (0..LabMetric::ALL.len()).step_by(n) {
        ui.grid(n, 12.0, |ui, c| {
            if let Some(m) = LabMetric::ALL.get(start + c) {
                check(ui, &mut st.metrics[start + c], name(*m));
            }
        });
    }
    ui.spacing = spacing;
    let metrics: Vec<_> = LabMetric::ALL.into_iter().zip(st.metrics).filter(|x| x.1).map(|x| x.0).collect();
    let ready = !st.name.trim().is_empty() && !metrics.is_empty();
    ui.horizontal(|ui| {
        if super::focus::primary(ui, Icon::Play, "Démarrer", ready) {
            let minutes: i64 = [1, 2, 5, 10, 15, 30, 60][st.minutes.min(6)];
            app.core.send(Command::LabStart { name: st.name.trim().into(), duration_ms: minutes * MINUTE, metrics });
            // La nouvelle session s'ouvre d'elle-même.
            st.open = None;
        }
        let hint = if st.name.trim().is_empty() {
            "Donnez un nom à la session.".into()
        } else if ready {
            let every = app.prefs.interval / 1000;
            format!("Une mesure {}.", if every <= 1 { "par seconde".into() } else { format!("toutes les {every} secondes") })
        } else {
            "Cochez au moins une mesure.".into()
        };
        let r = ui.allocate(vec2(320.0, 20.0));
        text(ui, r.min + vec2(4.0, 1.0), &hint, 13.0, Weight::Regular, FAINT, 316.0);
    });
}

fn recording(ui: &mut Ui, app: &AppState, s: &LabSession) {
    let elapsed = (now() - s.started_at).clamp(0, s.duration_ms);
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 50.0));
    ui.painter().fill(rect(r.left() + 2.0, r.top() + 10.0, 10.0, 10.0), Corner::Capsule, RED);
    text(ui, r.min + vec2(24.0, 0.0), &s.name, 20.0, Weight::Bold, INK, w - 24.0);
    let points = format!("{} mesure{}", format::number(s.points.len() as f64, 0), if s.points.len() > 1 { "s" } else { "" });
    let t = format!("{} sur {} · {points}", seconds(elapsed), seconds(s.duration_ms));
    text(ui, r.min + vec2(24.0, 28.0), &t, 13.5, Weight::Regular, MUTED, w - 24.0);
    // `ProgressBar` s'arrête à 460 points : on dessine la barre sur toute la largeur.
    let done = elapsed as f32 / s.duration_ms.max(1) as f32;
    let bar = ui.allocate(vec2(w, 6.0));
    let id = ui.make_id("progress");
    if let Some(n) = ui.access(id, Role::ProgressIndicator, bar) {
        n.label("Progression de la session").numeric(done as f64 * 100.0, 0.0, 100.0, None);
    }
    let accent = ui.ctx.theme.accent;
    ui.painter().fill(bar, Corner::Capsule, Color::white(0.12));
    ui.painter().fill(rect(bar.left(), bar.top(), (w * done).max(6.0), 6.0), Corner::Capsule, accent);
    ui.space(4.0);
    if super::focus::primary(ui, Icon::Close, "Arrêter", true) {
        app.core.send(Command::LabStop);
    }
    ui.ctx.request_repaint_after(Duration::from_millis(1000 - (now() - s.started_at).rem_euclid(1000) as u64));
}

/// Une ligne de la liste ; rend `true` au clic.
fn session_row(ui: &mut Ui, s: &LabSession, open: bool, active: bool, c: &Cached) -> bool {
    let r = ui.allocate(vec2(ui.available_width(), 54.0));
    let label = format!("{}{}", s.name, if open { ", affichée" } else { "" });
    let (resp, h) = clickable(ui, ("session", &s.id), r, &label, 14.0);
    let mut p = ui.painter();
    p.fill(r, 14.0, Color::white(if open { 0.12 } else { 0.04 + 0.05 * h }));
    if open {
        p.fill(rect(r.left() + 6.0, r.top() + 14.0, 3.0, 26.0), Corner::Capsule, INK);
    }
    text(ui, r.min + vec2(20.0, 8.0), &s.name, 14.5, Weight::Semibold, INK, r.width() - 150.0);
    let failures = match c.summary.failures {
        0 => String::new(),
        n => format!(" · {n} relevé{} incomplet{}", if n > 1 { "s" } else { "" }, if n > 1 { "s" } else { "" }),
    };
    let t = format!("{} · {} · {} mesures{failures}", format::date_time(s.started_at), seconds(c.summary.duration_ms), s.points.len());
    text(ui, r.min + vec2(20.0, 29.0), &t, 12.5, Weight::Regular, FAINT, r.width() - 150.0);
    ui.row_in_rect(("tag", &s.id), Rect { min: r.min, max: r.max - vec2(14.0, 0.0) }, |ui| {
        ui.horizontal_right(|ui| if active { badge(ui, "En cours", RED) } else { badge(ui, "Terminée", MUTED) });
    });
    resp.clicked()
}

fn detail(ui: &mut Ui, app: &AppState, s: &LabSession, c: &Cached, delete: &mut bool) {
    if s.points.is_empty() {
        body(ui, "Aucune mesure pour l’instant.");
    } else {
        if !c.load.is_empty() {
            chart::plot(ui, "lab load", &c.load, Unit::Percent, 200.0);
        }
        if !c.network.is_empty() {
            chart::plot(ui, "lab network", &c.network, Unit::BytesPerSecond, 130.0);
        }
        let rows: Vec<_> = s
            .metrics
            .iter()
            .map(|&m| {
                let x = stats(&c.summary, m);
                let (div, unit) = scale(m, x.max.unwrap_or(0.0));
                let mut cells: Vec<_> = [x.mean, x.median, x.min, x.max, x.p95, x.p99, x.stddev].iter().map(|v| cell(*v, div)).collect();
                cells.push(x.missing.to_string());
                (name(m), unit, cells)
            })
            .collect();
        table(ui, 150.0, &["Moyenne", "Médiane", "Min", "Max", "p95", "p99", "Écart t.", "Vides"], &rows);
        note(ui, "p95 : 95 % des valeurs sont en dessous (dès 20 valeurs ; p99 dès 100). Écart t. : écart type. Vides : valeurs absentes.");
    }
    ui.horizontal(|ui| {
        ui.add_enabled(!s.points.is_empty(), |ui| {
            for (label, format) in [("JSON", ExportFormat::Json), ("CSV", ExportFormat::Csv), ("HTML", ExportFormat::Html)] {
                let r = ui.add(Button::new(label).icon(Icon::Download));
                ui.ctx.access_label(r.id, format!("Exporter en {label}"));
                if r.clicked() {
                    app.core.send(Command::LabExport(s.id.clone(), format));
                }
            }
        });
        *delete = ui.add(Button::new("Supprimer…").icon(Icon::Trash)).clicked();
    });
}

fn compare(ui: &mut Ui, sessions: &[LabSession], st: &mut State) {
    let done: Vec<&LabSession> = sessions.iter().rev().filter(|s| s.ended_at.is_some()).collect();
    if done.len() < 2 {
        body(ui, "Il faut deux sessions terminées pour comparer.");
        return;
    }
    let width = (ui.available_width() - kit::GAP) * 0.5;
    let mut labels = vec!["Choisir une session".to_string()];
    // Seul le nom est coupé : la date distingue deux sessions du même nom.
    labels.extend(done.iter().map(|s| format!("{} · {}", fit(ui, &s.name, width - 190.0), format::date_time(s.started_at))));
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    ui.grid(2, kit::GAP, |ui, i| {
        ui.spacing = 6.0;
        kit::line(ui, ["Session A", "Session B"][i], 13.0, Weight::Medium, MUTED);
        let mut at = done.iter().position(|s| st.compared[i].as_ref() == Some(&s.id)).map_or(0, |p| p + 1);
        if ComboBox::new(&mut at, &labels).width(width).max_height(260.0).show(ui) {
            st.compared[i] = at.checked_sub(1).and_then(|n| done.get(n)).map(|s| s.id.clone());
        }
    });
    let find = |i: usize| {
        let s = done.iter().find(|s| st.compared[i].as_ref() == Some(&s.id))?;
        Some((*s, st.cache.get(&s.id)?))
    };
    let (Some((a, ca)), Some((b, cb))) = (find(0), find(1)) else {
        body(ui, "Choisissez deux sessions.");
        return;
    };
    if a.id == b.id {
        body(ui, "Choisissez deux sessions différentes.");
        return;
    }
    let rows: Vec<_> = a
        .metrics
        .iter()
        .filter(|m| b.metrics.contains(m))
        .map(|&m| {
            let (x, y) = (stats(&ca.summary, m), stats(&cb.summary, m));
            let (div, unit) = scale(m, x.mean.unwrap_or(0.0).max(y.mean.unwrap_or(0.0)));
            let missing = format!("{} / {}", x.missing, y.missing);
            (name(m), unit, vec![gap(x.mean, y.mean, div), cell(x.mean, div), cell(y.mean, div), missing])
        })
        .collect();
    if rows.is_empty() {
        body(ui, "Ces deux sessions n’ont aucune mesure en commun.");
        return;
    }
    ui.space(6.0);
    table(ui, 190.0, &["Écart B − A", "Moyenne A", "Moyenne B", "Vides A / B"], &rows);
    note(ui, "Un écart ne dit pas d’où il vient : comparez des sessions faites dans les mêmes conditions.");
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    for s in &app.lab {
        if !st.cache.get(&s.id).is_some_and(|c| c.fresh(s)) {
            st.cache.insert(s.id.clone(), Cached::new(s, summary(s)));
        }
    }
    if st.cache.len() > app.lab.len() {
        st.cache.retain(|id, _| app.lab.iter().any(|s| &s.id == id));
    }

    let active = app.lab.iter().find(|s| app.lab_active.as_ref() == Some(&s.id));
    match active {
        Some(s) => panel(ui, Icon::Flask, "Session en cours", |ui| recording(ui, app, s)),
        None => panel(ui, Icon::Flask, "Nouvelle session", |ui| form(ui, app, st)),
    }

    let shown = app.lab.iter().find(|s| st.open.as_ref() == Some(&s.id)).or(app.lab.last());
    panel(ui, Icon::Clock, "Sessions", |ui| {
        if app.lab.is_empty() {
            let t = "Lancez une session pour obtenir des statistiques et comparer deux réglages.";
            kit::empty(ui, "Aucune session enregistrée", t, false);
        }
        ui.spacing = 6.0;
        for s in app.lab.iter().rev() {
            let open = shown.is_some_and(|x| x.id == s.id);
            if let Some(c) = st.cache.get(&s.id)
                && session_row(ui, s, open, active.is_some_and(|a| a.id == s.id), c)
            {
                st.open = Some(s.id.clone());
                ui.ctx.request_relayout();
            }
        }
    });
    if let Some(s) = shown
        && let Some(c) = st.cache.get(&s.id)
    {
        let mut delete = false;
        panel(ui, Icon::Wave, &s.name, |ui| detail(ui, app, s, c, &mut delete));
        if delete {
            (st.delete, st.asking) = (s.id.clone(), true);
        }
    }
    panel(ui, Icon::Sort, "Comparer deux sessions", |ui| compare(ui, &app.lab, st));
    note(
        ui,
        "Le processeur d’Orbit se compte par cœur : 100 % occupe un cœur entier. Une valeur manquante reste vide, elle n’est jamais \
         remplacée par zéro. Les exports ne contiennent ni nom d’utilisateur, ni adresse, ni numéro de série.",
    );

    let doomed = app.lab.iter().find(|s| s.id == st.delete).map_or("", |s| &s.name);
    let message = format!("« {doomed} » et ses mesures seront effacées de ce PC.");
    if super::settings::confirm(ui.ctx, "delete session", &mut st.asking, "Supprimer la session ?", &message, "Supprimer") {
        app.core.send(Command::LabDelete(st.delete.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use crate::model::Page;
    use crate::ui::pages::diagnostics::Screen;

    /// Des statistiques fabriquées : les vraies ne servent pas à juger le dessin.
    fn fake(s: &LabSession, k: f64) -> Cached {
        let max = |m| match m {
            LabMetric::Network => 2.4e7,
            LabMetric::OrbitMemory => 6.6e7,
            _ => 96.12,
        };
        let one = |m| {
            let v = |f: f64| Some(max(m) * f * k);
            let (min, max, mean, median) = (v(0.1), v(1.0), v(0.543), v(0.5));
            let stats = Summary { count: 58, missing: 2, min, max, mean, median, stddev: v(0.127), p95: v(0.9), p99: None };
            (m, stats)
        };
        let statistics = LabMetric::ALL.into_iter().map(one).collect();
        Cached::new(s, LabSummary { duration_ms: 60_000, total: s.points.len(), failures: 1, statistics })
    }

    fn shell() -> crate::ui::Shell {
        let mut s = super::super::diagnostics::still(Page::Lab);
        refill(&mut s);
        s
    }
    fn refill(s: &mut crate::ui::Shell) {
        for (i, x) in s.app.lab.iter().enumerate() {
            s.pages.lab.cache.insert(x.id.clone(), fake(x, 1.0 - 0.07 * i as f64));
        }
    }

    #[test]
    fn unites_et_ecarts() {
        assert_eq!(scale(LabMetric::Network, 2.4e7).1, "Mo/s");
        assert_eq!(scale(LabMetric::OrbitMemory, 0.0), (1024.0, "Ko"));
        assert_eq!(gap(Some(50.0), Some(44.5), 1.0), "-5,5");
        assert_eq!(gap(Some(44.5), Some(50.0), 1.0), "+5,5");
        assert_eq!(gap(Some(1.0), Some(1.0001), 1.0), "0");
        assert_eq!(gap(None, Some(1.0), 1.0), "—");
        assert_eq!((seconds(59_999).as_str(), seconds(65_000).as_str()), ("59 s", "1 min 05 s"));
    }

    #[test]
    fn les_boutons_envoient_les_bonnes_commandes() {
        let mut s = shell();
        let (tx, rx) = std::sync::mpsc::channel();
        s.app.core = crate::core::Core(tx);
        let mut screen = Screen::new(1100, 1900);
        screen.click(&mut s, "VRAM");
        screen.click(&mut s, "Démarrer");
        let metrics: Vec<_> = LabMetric::ALL.into_iter().filter(|m| *m != LabMetric::Vram).collect();
        assert_eq!(rx.try_recv(), Ok(Command::LabStart { name: "Mesure de référence".into(), duration_ms: MINUTE, metrics }));
        screen.click(&mut s, "Jeu, réglages d’usine");
        screen.click(&mut s, "Exporter en CSV");
        assert_eq!(rx.try_recv(), Ok(Command::LabExport("1".into(), ExportFormat::Csv)));
        screen.click(&mut s, "Supprimer…");
        assert!(rx.try_recv().is_err(), "rien n'est supprimé avant la confirmation");
        screen.click(&mut s, "Annuler");
        screen.click(&mut s, "Supprimer…");
        screen.click(&mut s, "Supprimer");
        assert_eq!(rx.try_recv(), Ok(Command::LabDelete("1".into())));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn le_cache_suit_la_session() {
        let mut s = demo::lab("1", "A", true);
        let c = fake(&s, 1.0);
        assert!(c.fresh(&s));
        s.points.pop();
        assert!(!c.fresh(&s));
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_du_labo() {
        let mut s = shell();
        s.pages.lab.compared = [Some("1".into()), Some("2".into())];
        demo::capture(&mut s, 900, 1900, "g lab 900", |_, _| {});
        demo::capture(&mut s, 1280, 1700, "g lab 1280", |_, s| s.app.lab[0].name = "W".repeat(60));
        demo::capture(&mut s, 900, 620, "g lab alerte", |_, s| (s.pages.lab.delete, s.pages.lab.asking) = ("1".into(), true));

        let mut s = shell();
        s.app.lab.push(demo::lab("3", &"W".repeat(60), false));
        s.app.lab[2].duration_ms = 600_000;
        s.app.lab_active = Some("3".into());
        s.pages.lab.compared = [Some("1".into()), Some("1".into())];
        refill(&mut s);
        demo::capture(&mut s, 900, 1500, "g lab en cours", |_, _| {});

        let mut s = shell();
        s.app.lab.clear();
        s.pages.lab.name.clear();
        demo::capture(&mut s, 900, 900, "g lab vide", |_, _| {});
    }
}
