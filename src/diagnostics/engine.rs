//! Règles de diagnostic, chacune avec sa preuve et ses limites.
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Measured,
    Partial,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub metric: &'static str,
    pub observed: Option<f64>,
    pub threshold: Option<f64>,
    pub unit: &'static str,
    pub window_ms: i64,
    pub samples: usize,
    pub quality: Quality,
    pub explanation: &'static str,
    pub limitations: &'static str,
    pub action: &'static str,
    pub timestamp: i64,
}

/// Charge soutenue : tout l'échantillon de la dernière minute au-dessus du seuil.
struct Pressure {
    id: &'static str,
    title: &'static str,
    metric: &'static str,
    threshold: f64,
    read: fn(&LiveSample) -> Option<f64>,
    action: &'static str,
}

const PRESSURES: [Pressure; 3] = [
    Pressure {
        id: "ram-pressure",
        title: "Mémoire très sollicitée",
        metric: "RAM",
        threshold: 90.0,
        read: |s| Some(s.memory.percent),
        action: "Regarder quelles applications utilisent le plus de mémoire.",
    },
    Pressure {
        id: "cpu-pressure",
        title: "Processeur saturé",
        metric: "CPU",
        threshold: 95.0,
        read: |s| s.cpu.value,
        action: "Repérer les processus les plus gourmands dans le Gestionnaire des tâches.",
    },
    Pressure {
        id: "gpu-pressure",
        title: "Charge GPU soutenue",
        metric: "GPU",
        threshold: 98.0,
        read: |s| s.gpus.first()?.load.value,
        action: "Vérifier si cette charge est normale pour les applications ouvertes. En jeu, elle l’est.",
    },
];

pub fn evaluate(samples: &[LiveSample], inventory: Option<&Inventory>, now: i64) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut recent: Vec<&LiveSample> = samples.iter().filter(|s| (now - 180_000..=now + 1000).contains(&s.timestamp)).collect();
    recent.sort_by_key(|s| s.timestamp);
    if let (Some(first), Some(last)) = (recent.first(), recent.last()) {
        let window = &recent[recent.partition_point(|s| s.timestamp < now - 60_000)..];
        let span = window.first().map_or(0, |s| last.timestamp - s.timestamp);
        for r in &PRESSURES {
            let xs: Vec<f64> = window.iter().filter_map(|s| (r.read)(s)).filter(|v| v.is_finite()).collect();
            let enough = window.len() >= 4 && span >= 30_000 && xs.len() as f64 / window.len() as f64 >= 0.8;
            if enough && xs.iter().all(|v| *v >= r.threshold) {
                out.push(Finding {
                    id: r.id.into(),
                    severity: Severity::Warning,
                    title: r.title.into(),
                    metric: r.metric,
                    observed: Some(xs.iter().sum::<f64>() / xs.len() as f64),
                    threshold: Some(r.threshold),
                    unit: "%",
                    window_ms: span,
                    samples: xs.len(),
                    quality: Quality::Measured,
                    explanation: "La charge est restée au-dessus du seuil pendant toute la période observée.",
                    limitations: "C’est une observation, pas une panne. Les pics entre deux mesures ne sont pas vus.",
                    action: r.action,
                    timestamp: last.timestamp,
                });
            }
        }
        if last.collector.state != MetricState::Available {
            out.push(Finding {
                id: "collector-down".into(),
                severity: Severity::Warning,
                title: "Mesures temporairement incomplètes".into(),
                metric: "État de collecte",
                observed: None,
                threshold: None,
                unit: "",
                window_ms: 0,
                samples: 1,
                quality: Quality::Unavailable,
                explanation: "La dernière lecture des compteurs de Windows a échoué.",
                limitations: "Les autres mesures peuvent rester justes.",
                action: "Attendre la mesure suivante. Si cela dure, redémarrer Orbit.",
                timestamp: last.timestamp,
            });
        }
        let errors = recent.iter().filter(|s| s.collector.state != MetricState::Available).count();
        if errors >= 3 {
            out.push(Finding {
                id: "collector-failures".into(),
                severity: Severity::Warning,
                title: "Échecs de collecte répétés".into(),
                metric: "Échecs de collecte",
                observed: Some(errors as f64),
                threshold: Some(3.0),
                unit: "",
                window_ms: last.timestamp - first.timestamp,
                samples: recent.len(),
                quality: Quality::Measured,
                explanation: "Plusieurs mesures récentes sont incomplètes.",
                limitations: "Une lecture impossible ne veut pas dire que le matériel est en panne.",
                action: "Regarder l’état des sources Windows dans cette page.",
                timestamp: last.timestamp,
            });
        }
    }
    let Some(inv) = inventory else { return out };
    for v in inv.volumes.iter().filter(|v| v.total > 0) {
        let free = 100.0 * v.free as f64 / v.total as f64;
        if free < 10.0 {
            out.push(Finding {
                id: format!("disk:{}", v.id),
                severity: Severity::Warning,
                title: format!("Stockage presque plein : {}", if v.label.is_empty() { &v.id } else { &v.label }),
                metric: "Espace libre",
                observed: Some(free),
                threshold: Some(10.0),
                unit: "%",
                window_ms: 0,
                samples: 1,
                quality: Quality::Measured,
                explanation: "Le volume a moins de 10 % d’espace libre.",
                limitations: "Seuil indicatif : il ne dit rien de la santé du disque.",
                action: "Faire le tri dans les fichiers ou ouvrir les paramètres de stockage de Windows.",
                timestamp: inv.timestamp,
            });
        }
    }
    let failed = |i: &&Issue| {
        matches!(i.state, MetricState::Error | MetricState::PermissionRequired | MetricState::TemporarilyUnavailable)
    };
    let missing = inv.issues.iter().filter(failed).count();
    if missing > 0 {
        out.push(Finding {
            id: "sources:partial".into(),
            severity: Severity::Info,
            title: "Certaines informations matérielles manquent".into(),
            metric: "Sources en défaut",
            observed: Some(missing as f64),
            threshold: None,
            unit: "",
            window_ms: 0,
            samples: 1,
            quality: Quality::Partial,
            explanation: "Certaines fonctions de Windows n’ont pas répondu.",
            limitations: "Une donnée inconnue n’est ni un zéro ni la preuve d’une panne.",
            action: "Vérifier les pilotes et les informations de la page Matériel.",
            timestamp: inv.timestamp,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    const T: i64 = 1_000_000;

    fn sample(timestamp: i64, cpu: Option<f64>, ram: f64, gpu: Option<f64>, collector: bool) -> LiveSample {
        let mut s = demo::live(0, timestamp);
        s.cpu = Metric::new(cpu, "test");
        s.memory.percent = ram;
        s.gpus[0].load = Metric::new(gpu, "test");
        s.collector = Metric::new(collector.then(|| "Natif".into()), "test");
        s
    }
    fn series(n: i64, cpu: Option<f64>, ram: f64, gpu: Option<f64>) -> Vec<LiveSample> {
        (0..n).map(|i| sample(T - (n - 1 - i) * 3000, cpu, ram, gpu, true)).collect()
    }
    fn ids(samples: &[LiveSample], inv: Option<&Inventory>) -> Vec<String> {
        evaluate(samples, inv, T).into_iter().map(|f| f.id).collect()
    }

    #[test]
    fn charge_soutenue_mais_ni_pic_bref_ni_mesure_absente() {
        assert_eq!(ids(&series(13, Some(97.0), 94.0, None), None), ["ram-pressure", "cpu-pressure"]);
        assert_eq!(ids(&series(13, Some(20.0), 40.0, Some(99.0)), None), ["gpu-pressure"]);
        assert!(ids(&series(1, Some(99.0), 95.0, None), None).is_empty());
        assert!(ids(&series(14, None, 40.0, None), None).is_empty());
        let mut dip = series(13, Some(97.0), 40.0, None);
        dip[6].cpu.value = Some(50.0);
        assert!(ids(&dip, None).is_empty());
        // De vieilles mesures ne disent rien de maintenant.
        assert!(evaluate(&series(13, Some(97.0), 94.0, None), None, T + 600_000).is_empty());
        assert!(evaluate(&[], None, T).is_empty());
    }

    #[test]
    fn place_libre_faible_collecte_interrompue_et_limites_ecrites() {
        let mut inv = demo::inventory();
        inv.volumes[0].total = 1000;
        inv.volumes[0].free = 50;
        inv.volumes[1].total = 0;
        inv.issues = vec![
            Issue { collector: "a".into(), state: MetricState::Error },
            Issue { collector: "b".into(), state: MetricState::Unsupported },
        ];
        let found = evaluate(&[sample(T, Some(20.0), 20.0, None, false)], Some(&inv), T);
        let get = |id: &str| found.iter().find(|f| f.id == id).unwrap();
        assert_eq!(get("disk:C:\\").observed, Some(5.0));
        assert_eq!(get("collector-down").quality, Quality::Unavailable);
        assert_eq!(get("sources:partial").observed, Some(1.0));
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|f| !f.limitations.is_empty() && !f.action.is_empty()));
    }

    #[test]
    fn echecs_repetes() {
        let failing: Vec<_> = (0..3).map(|i| sample(T - i * 3000, Some(1.0), 1.0, None, false)).collect();
        assert_eq!(ids(&failing, None), ["collector-down", "collector-failures"]);
    }
}
