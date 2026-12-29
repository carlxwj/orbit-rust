//! Statistiques ; une valeur manquante n'est jamais remplacée par zéro.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Summary {
    pub count: usize,
    pub missing: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub stddev: Option<f64>,
    /// À partir de 20 valeurs.
    pub p95: Option<f64>,
    /// À partir de 100 valeurs.
    pub p99: Option<f64>,
}

/// Quantile interpolé d'une liste triée ; `q` entre 0 et 1.
fn quantile(sorted: &[f64], q: f64) -> Option<f64> {
    let p = sorted.len().checked_sub(1)? as f64 * q;
    let (a, b) = (sorted.get(p.floor() as usize)?, sorted.get(p.ceil() as usize)?);
    Some(a + (b - a) * p.fract())
}

pub fn summarize(values: impl IntoIterator<Item = Option<f64>>) -> Summary {
    let mut missing = 0;
    let mut xs = Vec::new();
    for v in values {
        match v.filter(|v| v.is_finite()) {
            Some(v) => xs.push(v),
            None => missing += 1,
        }
    }
    let count = xs.len();
    if count == 0 {
        return Summary { missing, ..Default::default() };
    }
    xs.sort_by(f64::total_cmp);
    let mean = xs.iter().sum::<f64>() / count as f64;
    Summary {
        count,
        missing,
        min: xs.first().copied(),
        max: xs.last().copied(),
        mean: Some(mean),
        median: quantile(&xs, 0.5),
        stddev: Some((xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / count as f64).sqrt()),
        p95: if count >= 20 { quantile(&xs, 0.95) } else { None },
        p99: if count >= 100 { quantile(&xs, 0.99) } else { None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_manquantes_sans_zero_invente() {
        let s = summarize([Some(3.0), Some(1.0), Some(2.0), None, None, Some(f64::NAN)]);
        assert_eq!((s.count, s.missing, s.mean, s.median), (3, 3, Some(2.0), Some(2.0)));
        assert_eq!((s.min, s.max, s.stddev), (Some(1.0), Some(3.0), Some((2.0f64 / 3.0).sqrt())));
        assert_eq!((s.p95, s.p99), (None, None));
        assert_eq!(summarize([None]), Summary { missing: 1, ..Default::default() });
        assert_eq!(quantile(&[0.0, 10.0], 0.25), Some(2.5));
        assert_eq!(quantile(&[], 0.5), None);
    }

    #[test]
    fn percentiles_seulement_avec_assez_de_valeurs() {
        let first = |n: i32| summarize((1..=n).map(|v| Some(v.into())));
        let close = |v: Option<f64>, expected: f64| v.is_some_and(|v| (v - expected).abs() < 1e-9);
        assert!(close(first(100).p95, 95.05) && close(first(100).p99, 99.01));
        assert_eq!((first(19).p95, first(99).p99), (None, None));
        assert!(first(20).p95.is_some());
    }
}
