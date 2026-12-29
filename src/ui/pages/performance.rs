//! Performances : toutes les courbes de la session et le détail des mesures.
use super::hardware::cpu_heat;
use crate::format;
use crate::ui::chart::{self, Line, Series};
use crate::ui::kit::{self, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;

const INTERVALS: [u32; 4] = [1000, 3000, 5000, 10000];
/// Mesures affichées.
const SAMPLES: usize = 180;
const HEIGHT: f32 = 212.0;

#[derive(Default)]
pub struct State {
    gpu: usize,
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    toolbar(ui, app, st);
    let samples = &app.history[app.history.len().saturating_sub(SAMPLES)..];
    let mut charts = vec![
        (Series::Cpu, "Processeur"),
        (Series::Gpu, "Graphiques"),
        (Series::Ram, "Mémoire vive"),
        (Series::Vram, "Mémoire graphique"),
        (Series::Disk, "Activité des disques"),
    ];
    if app.prefs.temperatures {
        charts.push((Series::Temperature, "Température graphique"));
    }
    let network = |ui: &mut Ui| {
        ui.card(|ui| chart::chart(ui, "network", samples, 0, &[Series::Download, Series::Upload], chart::Unit::BytesPerSecond, HEIGHT));
    };
    // Le réseau complète la grille, ou prend toute la dernière ligne.
    let count = charts.len() + charts.len() % 2;
    kit::tiles(ui, 400.0, 2, count, |ui, i| match charts.get(i) {
        Some((series, label)) => ui.card(|ui| {
            let line = Line { label: label.to_string(), ..series.line(samples, st.gpu) };
            chart::plot(ui, label, &[line], series.unit(), HEIGHT);
        }),
        None => network(ui),
    });
    if charts.len() % 2 == 0 {
        network(ui);
    }

    let live = app.live.as_deref();
    kit::panel(ui, Icon::Cpu, "Processeurs logiques", |ui| match live.map(|l| &l.per_core[..]) {
        None | Some([]) => kit::empty(ui, "La charge par cœur n’est pas encore disponible.", "", live.is_none()),
        Some(cores) => {
            ui.space(4.0);
            ui.spacing = 12.0;
            kit::tiles(ui, 106.0, 8, cores.len(), |ui, i| {
                let r = ui.allocate(vec2(ui.available_width(), 32.0));
                let load = cores[i].clamp(0.0, 100.0);
                let value = chart::Unit::Percent.show(Some(load));
                let w = ui.layout_text(&value, &TextStyle::new(13.0).weight(Weight::Semibold)).size.x;
                text(ui, r.min, &format!("CPU {}", i + 1), 12.5, Weight::Regular, FAINT, r.width() - w - 6.0);
                text(ui, vec2(r.right() - w, r.top()), &value, 13.0, Weight::Semibold, INK, w + 1.0);
                let bar = rect(r.left(), r.bottom() - 6.0, r.width(), 4.0);
                let mut p = ui.painter();
                p.fill(bar, Corner::Capsule, Color::white(0.12));
                p.fill(rect(bar.left(), bar.top(), bar.width() * load as f32 / 100.0, 4.0), Corner::Capsule, MUTED);
            });
        }
    });
    kit::tiles(ui, 280.0, 2, 2, |ui, i| {
        let details = |ui: &mut Ui, rows: &[(&str, String)]| {
            ui.spacing = 2.0;
            ui.space(4.0);
            rows.iter().for_each(|(label, value)| kit::detail(ui, label, value));
        };
        let missing = || if live.is_some() { format::UNAVAILABLE } else { "—" }.to_string();
        if i == 0 {
            kit::panel(ui, Icon::Disk, "Débits des disques", |ui| {
                let rate = |v: Option<f64>| v.map_or_else(missing, |v| format::rate(Some(v)));
                let (read, write) = (live.and_then(|l| l.disk_read.value), live.and_then(|l| l.disk_write.value));
                details(ui, &[("Lecture", rate(read)), ("Écriture", rate(write))]);
            });
        } else {
            kit::panel(ui, Icon::Gear, "Capteurs du processeur", |ui| {
                let clock = live.map_or_else(missing, |l| format::metric(&l.cpu_mhz));
                let power = live.map_or_else(missing, |l| format::metric(&l.cpu_power));
                let heat = live.map_or_else(missing, |l| cpu_heat(Some(l)));
                details(ui, &[("Fréquence déclarée", clock), ("Consommation", power), ("Température", heat)]);
            });
        }
    });
    kit::note(
        ui,
        "Les courbes montrent les 180 dernières mesures. Une interruption ou une donnée absente laisse un vide. La charge \
         graphique vient du pilote NVIDIA ou AMD, sinon des compteurs de Windows ; certains capteurs peuvent rester indisponibles selon le matériel.",
    );
}

fn toolbar(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let gpus: Vec<&str> = app.live.as_ref().map_or(vec![], |l| l.gpus.iter().map(|g| g.name.as_str()).collect());
    st.gpu = st.gpu.min(gpus.len().saturating_sub(1));
    let mut interval = None;
    ui.horizontal(|ui| {
        named(ui, "Intervalle", |ui| {
            let mut i = INTERVALS.iter().position(|n| *n == app.prefs.interval).unwrap_or(1);
            if ComboBox::new(&mut i, &["1 seconde", "3 secondes", "5 secondes", "10 secondes"]).width(140.0).show(ui) {
                interval = Some(INTERVALS[i]);
            }
        });
        if gpus.len() > 1 {
            ui.space(12.0);
            named(ui, "Carte graphique", |ui| {
                if ComboBox::new(&mut st.gpu, &gpus).width(240.0).show(ui) {
                    ui.ctx.request_relayout();
                }
            });
        }
    });
    if let Some(n) = interval {
        app.edit(|p| p.interval = n);
    }
}

/// Un contrôle précédé de son nom, lu aussi par les lecteurs d'écran.
fn named(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) {
    ui.styled_text(name, TextStyle::new(13.5), MUTED);
    let from = ui.ctx.access_nodes().len();
    f(ui);
    if let Some((id, value)) = ui.ctx.access_nodes().get(from).map(|n| (n.id, n.label.clone())) {
        ui.ctx.access_label(id, format!("{name} : {value}"));
    }
}
