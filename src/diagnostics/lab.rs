//! Performance Lab : sessions de mesure, résumé et export.
use super::statistics::{Summary, summarize};
use crate::core::ExportFormat;
use crate::format;
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabMetric {
    Cpu,
    Gpu,
    Ram,
    Vram,
    Disk,
    Network,
    /// Processeur utilisé par Orbit (100 = un cœur).
    OrbitCpu,
    /// Mémoire utilisée par Orbit, en octets.
    OrbitMemory,
    /// Durée d'une mesure, en ms.
    CollectorDuration,
}

impl LabMetric {
    pub const ALL: [LabMetric; 9] = [
        LabMetric::Cpu,
        LabMetric::Gpu,
        LabMetric::Ram,
        LabMetric::Vram,
        LabMetric::Disk,
        LabMetric::Network,
        LabMetric::OrbitCpu,
        LabMetric::OrbitMemory,
        LabMetric::CollectorDuration,
    ];
    /// Nom dans les fichiers exportés.
    pub fn key(self) -> &'static str {
        match self {
            LabMetric::Cpu => "cpu",
            LabMetric::Gpu => "gpu",
            LabMetric::Ram => "ram",
            LabMetric::Vram => "vram",
            LabMetric::Disk => "disk",
            LabMetric::Network => "network",
            LabMetric::OrbitCpu => "orbitCpu",
            LabMetric::OrbitMemory => "orbitMemory",
            LabMetric::CollectorDuration => "collectorDuration",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabPoint {
    pub timestamp: i64,
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub ram: Option<f64>,
    pub vram: Option<f64>,
    pub disk: Option<f64>,
    pub network: Option<f64>,
    pub orbit_cpu: Option<f64>,
    pub orbit_memory: Option<f64>,
    pub collector_duration: Option<f64>,
    pub collector_ok: bool,
}

impl LabPoint {
    pub fn get(&self, m: LabMetric) -> Option<f64> {
        match m {
            LabMetric::Cpu => self.cpu,
            LabMetric::Gpu => self.gpu,
            LabMetric::Ram => self.ram,
            LabMetric::Vram => self.vram,
            LabMetric::Disk => self.disk,
            LabMetric::Network => self.network,
            LabMetric::OrbitCpu => self.orbit_cpu,
            LabMetric::OrbitMemory => self.orbit_memory,
            LabMetric::CollectorDuration => self.collector_duration,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabSession {
    pub id: String,
    pub name: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub duration_ms: i64,
    pub interval_ms: u32,
    pub metrics: Vec<LabMetric>,
    pub points: Vec<LabPoint>,
    pub version: u32,
}

/// Ce qu'Orbit mesure sur lui-même au moment d'un point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SelfUsage {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub collector_duration: Option<f64>,
}

pub struct LabSummary {
    pub duration_ms: i64,
    pub total: usize,
    pub failures: usize,
    /// Dans l'ordre de `LabMetric::ALL`.
    pub statistics: Vec<(LabMetric, Summary)>,
}

pub fn record(sample: &LiveSample, own: SelfUsage) -> LabPoint {
    let gpu = sample.gpus.first();
    let vram = gpu.and_then(|g| Some(100.0 * g.used.value? / g.total.value.filter(|t| *t > 0.0)?));
    let rates: Vec<f64> = sample.network.iter().flat_map(|n| [n.download.value, n.upload.value]).flatten().collect();
    LabPoint {
        timestamp: sample.timestamp,
        cpu: sample.cpu.value,
        gpu: gpu.and_then(|g| g.load.value),
        ram: ram(sample),
        vram,
        disk: sample.disk_activity.value,
        network: (!rates.is_empty()).then(|| rates.iter().sum()),
        orbit_cpu: own.cpu,
        orbit_memory: own.memory,
        collector_duration: own.collector_duration,
        collector_ok: sample.collector.state == MetricState::Available,
    }
}

/// `MemorySample` n'a pas d'état : un total nul veut dire que la lecture a échoué.
fn ram(s: &LiveSample) -> Option<f64> {
    Some(s.memory.percent).filter(|p| s.memory.total > 0 && p.is_finite())
}

pub fn summary(s: &LabSession) -> LabSummary {
    let end = s.ended_at.or(s.points.last().map(|p| p.timestamp)).unwrap_or(s.started_at);
    LabSummary {
        duration_ms: (end - s.started_at).max(0),
        total: s.points.len(),
        failures: s.points.iter().filter(|p| !p.collector_ok).count(),
        statistics: LabMetric::ALL.map(|m| (m, summarize(s.points.iter().map(|p| p.get(m))))).to_vec(),
    }
}

/// Vérifie nom (1 à 60 caractères), durée (10 s à 1 h) et mesures (au moins une, sans doublon). Rend le nom nettoyé.
pub fn validate_start(name: &str, duration_ms: i64, metrics: &[LabMetric]) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("Donnez un nom de 1 à 60 caractères.");
    }
    if !(10_000..=3_600_000).contains(&duration_ms) {
        return Err("La durée doit être comprise entre 10 secondes et 1 heure.");
    }
    if metrics.is_empty() || metrics.iter().enumerate().any(|(i, m)| metrics[..i].contains(m)) {
        return Err("Choisissez au moins une mesure, sans doublon.");
    }
    Ok(name.into())
}

/// Une cellule CSV ne contient qu'un nombre ou rien : aucun texte libre, donc aucune formule possible.
fn cell(v: Option<f64>) -> String {
    v.filter(|v| v.is_finite()).map_or(String::new(), |v| v.to_string())
}

fn csv(header: String, rows: impl Iterator<Item = String>) -> String {
    std::iter::once(header).chain(rows).collect::<Vec<_>>().join("\r\n")
}

fn pretty(v: &Value) -> String {
    format!("{v:#}")
}

/// Seules des mesures anonymes sortent : ni utilisateur, ni machine, ni adresse, ni chemin.
pub fn export(s: &LabSession, format: ExportFormat) -> String {
    match format {
        ExportFormat::Json => export_json(s),
        ExportFormat::Csv => {
            let columns: Vec<&str> = s.metrics.iter().map(|m| m.key()).collect();
            csv(
                format!("timestamp,{},collectorOk", columns.join(",")),
                s.points.iter().map(|p| {
                    let cells: Vec<String> = s.metrics.iter().map(|m| cell(p.get(*m))).collect();
                    format!("{},{},{}", p.timestamp, cells.join(","), p.collector_ok)
                }),
            )
        }
        ExportFormat::Html => export_html(s),
    }
}

fn export_json(s: &LabSession) -> String {
    let report = summary(s);
    let statistics: Map<String, Value> = report.statistics.iter().map(|(m, t)| (m.key().into(), json!(t))).collect();
    let points: Vec<Value> = s
        .points
        .iter()
        .map(|p| {
            let mut row: Map<String, Value> = s.metrics.iter().map(|m| (m.key().into(), json!(p.get(*m)))).collect();
            row.insert("timestamp".into(), p.timestamp.into());
            row.insert("collectorOk".into(), p.collector_ok.into());
            row.into()
        })
        .collect();
    pretty(&json!({
        "schema": "orbit.lab.v2",
        "name": s.name,
        "startedAt": s.started_at,
        "endedAt": s.ended_at,
        "intervalMs": s.interval_ms,
        "metrics": s.metrics,
        "summary": {
            "durationMs": report.duration_ms,
            "total": report.total,
            "failures": report.failures,
            "statistics": statistics,
        },
        "points": points,
    }))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn label(m: LabMetric) -> &'static str {
    match m {
        LabMetric::Cpu => "Processeur",
        LabMetric::Gpu => "Carte graphique",
        LabMetric::Ram => "Mémoire",
        LabMetric::Vram => "Mémoire vidéo",
        LabMetric::Disk => "Activité du disque",
        LabMetric::Network => "Réseau",
        LabMetric::OrbitCpu => "Processeur utilisé par Orbit (100 % = un cœur)",
        LabMetric::OrbitMemory => "Mémoire utilisée par Orbit",
        LabMetric::CollectorDuration => "Durée d’une mesure",
    }
}

fn shown(m: LabMetric, v: Option<f64>) -> String {
    match (m, v) {
        (_, None) => "—".into(),
        (LabMetric::Network, v) => format::rate(v),
        (LabMetric::OrbitMemory, v) => format::size(v),
        (LabMetric::CollectorDuration, Some(v)) => format!("{} ms", format::number(v, 2)),
        (_, Some(v)) => format!("{} %", format::number(v, 2)),
    }
}

const STYLE: &str = "\
:root{color-scheme:dark}\
body{font:16px/1.5 'Segoe UI Variable','Segoe UI',system-ui,sans-serif;color:#fafafc;background:#151515;\
max-width:920px;margin:auto;padding:48px 24px}\
h1{font-size:28px;font-weight:600;margin:0 0 4px;overflow-wrap:anywhere}\
p{color:#c4c4ce;margin:4px 0}\
table{width:100%;border-collapse:collapse;margin:32px 0;font-variant-numeric:tabular-nums}\
th,td{padding:12px 8px;text-align:right;border-bottom:1px solid #38383c;white-space:nowrap}\
th:first-child,td:first-child{text-align:left;white-space:normal}\
th{color:#c4c4ce;font-weight:500}";

fn export_html(s: &LabSession) -> String {
    let report = summary(s);
    let rows: String = report
        .statistics
        .iter()
        .filter(|(m, _)| s.metrics.contains(m))
        .map(|(m, t)| {
            let [mean, min, max] = [t.mean, t.min, t.max].map(|v| shown(*m, v));
            format!("<tr><td>{}</td><td>{mean}</td><td>{min}</td><td>{max}</td><td>{}</td></tr>", label(*m), t.missing)
        })
        .collect();
    format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\
<meta name=\"viewport\" content=\"width=device-width\"><title>Orbit · {name}</title><style>{STYLE}</style></head><body>\
<h1>{name}</h1><p>Session du labo Orbit, {date}</p>\
<p>Durée : {seconds} s. Mesures : {total}. Mesures incomplètes : {failures}.</p>\
<table><thead><tr><th>Mesure</th><th>Moyenne</th><th>Min</th><th>Max</th><th>Absentes</th></tr></thead><tbody>{rows}</tbody></table>\
<p>Données anonymes, enregistrées sur ce PC. Un écart entre deux sessions ne prouve pas sa cause.</p></body></html>",
        name = escape(&s.name),
        date = format::date_time(s.started_at),
        total = report.total,
        seconds = (report.duration_ms as f64 / 1000.0).round(),
        failures = report.failures,
    )
}

/// Historique général anonymisé (JSON ou CSV). `Html` n'est pas proposé pour l'historique et rend du JSON.
pub fn export_history(samples: &[LiveSample], interval: u32, format: ExportFormat) -> String {
    let rows = samples.iter().map(|s| {
        let gpu = s.gpus.first().and_then(|g| g.load.value);
        (s.timestamp, [s.cpu.value, ram(s), gpu, s.disk_activity.value], s.collector.state == MetricState::Available)
    });
    if format == ExportFormat::Csv {
        return csv(
            "timestamp,cpu,ram,gpu,disk,collectorOk".into(),
            rows.map(|(time, values, ok)| format!("{time},{},{ok}", values.map(cell).join(","))),
        );
    }
    let samples: Vec<Value> = rows
        .map(|(time, [cpu, ram, gpu, disk], ok)| {
            json!({ "timestamp": time, "cpu": cpu, "ram": ram, "gpu": gpu, "disk": disk, "collectorOk": ok })
        })
        .collect();
    pretty(&json!({ "schema": "orbit.history.v1", "intervalMs": interval, "samples": samples }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn parametres_de_session_bornes() {
        use LabMetric::*;
        assert_eq!(validate_start("  Avant / Après  ", 60_000, &[Cpu, OrbitCpu]).unwrap(), "Avant / Après");
        assert!(validate_start(&"é".repeat(60), 3_600_000, &LabMetric::ALL).is_ok());
        assert!(validate_start("   ", 60_000, &[Cpu]).is_err());
        assert!(validate_start(&"x".repeat(61), 60_000, &[Cpu]).is_err());
        assert!(validate_start("x", 9_999, &[Cpu]).is_err());
        assert!(validate_start("x", 3_600_001, &[Cpu]).is_err());
        assert!(validate_start("x", 60_000, &[]).is_err());
        assert!(validate_start("x", 60_000, &[Cpu, Cpu]).is_err());
    }

    fn sparse() -> LiveSample {
        let mut s = demo::live(0, 1000);
        s.gpus[0].load.value = None;
        s.gpus[0].total.value = Some(0.0);
        s.network[0].download.value = None;
        s.network[0].upload.value = None;
        s.memory = MemorySample::default();
        s
    }

    #[test]
    fn mesures_absentes_conservees() {
        let p = record(&sparse(), SelfUsage { cpu: Some(1.0), memory: Some(1024.0), collector_duration: None });
        assert_eq!((p.gpu, p.vram, p.network, p.ram, p.collector_duration), (None, None, None, None, None));
        assert_eq!((p.orbit_cpu, p.orbit_memory, p.collector_ok), (Some(1.0), Some(1024.0), true));
        let mut s = demo::live(0, 1000);
        s.gpus[0].used.value = Some(1.0);
        s.gpus[0].total.value = Some(4.0);
        s.network[0].upload.value = None;
        let p = record(&s, SelfUsage::default());
        assert_eq!((p.vram, p.network), (Some(25.0), s.network[0].download.value));
        s.gpus.clear();
        assert_eq!(record(&s, SelfUsage::default()).vram, None);
    }

    fn session() -> LabSession {
        LabSession {
            id: "abc".into(),
            name: "=1+1<script>alert('1')</script>".into(),
            started_at: 1000,
            ended_at: Some(4000),
            duration_ms: 60_000,
            interval_ms: 3000,
            metrics: LabMetric::ALL.to_vec(),
            points: vec![record(&sparse(), SelfUsage { cpu: Some(1.5), ..Default::default() })],
            version: 1,
        }
    }

    #[test]
    fn resume() {
        let mut s = session();
        let r = summary(&s);
        assert_eq!((r.total, r.failures, r.duration_ms), (1, 0, 3000));
        let gpu = r.statistics.iter().find(|(m, _)| *m == LabMetric::Gpu).unwrap().1;
        assert_eq!((gpu.count, gpu.missing), (0, 1));
        s.ended_at = None;
        s.points[0].timestamp = 2500;
        assert_eq!(summary(&s).duration_ms, 1500);
        s.points.clear();
        assert_eq!(summary(&s).duration_ms, 0);
    }

    #[test]
    fn exports_sur_liste_blanche() {
        let s = session();
        let json = export(&s, ExportFormat::Json);
        let html = export(&s, ExportFormat::Html);
        let csv = export(&s, ExportFormat::Csv);
        for text in [&json, &html, &csv] {
            for private in ["Casque de démo", "Ethernet", "Radeon", "luid_", "abc"] {
                assert!(!text.contains(private), "{private}");
            }
        }
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["schema"], "orbit.lab.v2");
        assert_eq!(value["points"][0]["gpu"], Value::Null);
        assert_eq!(value["points"][0]["orbitCpu"], 1.5);
        assert_eq!(value["summary"]["statistics"]["gpu"]["missing"], 1);
        assert!(!html.contains("<script") && html.contains("&lt;script&gt;") && !html.contains("http://") && !html.contains("https://"));
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines[0], "timestamp,cpu,gpu,ram,vram,disk,network,orbitCpu,orbitMemory,collectorDuration,collectorOk");
        assert_eq!(lines.len(), 2);
        assert!(!csv.contains('='));
        assert!(lines[1].starts_with("1000,") && lines[1].contains(",,,") && lines[1].ends_with(",1.5,,,true"));
    }

    #[test]
    fn seules_les_mesures_choisies_sortent() {
        let s = LabSession { metrics: vec![LabMetric::Cpu], ..session() };
        assert!(export(&s, ExportFormat::Csv).starts_with("timestamp,cpu,collectorOk\r\n"));
        assert!(!export(&s, ExportFormat::Html).contains("Carte graphique"));
        let value: Value = serde_json::from_str(&export(&s, ExportFormat::Json)).unwrap();
        assert_eq!(value["points"][0].as_object().unwrap().len(), 3);
    }

    #[test]
    fn historique_anonyme() {
        let mut full = demo::live(1, 2000);
        full.cpu.value = Some(f64::NAN);
        let csv = export_history(&[sparse(), full.clone()], 3000, ExportFormat::Csv);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!((lines[0], lines.len()), ("timestamp,cpu,ram,gpu,disk,collectorOk", 3));
        assert!(lines[2].starts_with("2000,,"));
        let json: Value = serde_json::from_str(&export_history(&[full], 3000, ExportFormat::Json)).unwrap();
        assert_eq!((&json["schema"], &json["intervalMs"]), (&json!("orbit.history.v1"), &json!(3000)));
        assert_eq!(json["samples"][0].as_object().unwrap().len(), 6);
    }
}
