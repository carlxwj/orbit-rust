//! Sondes de LibreHardwareMonitor, seulement s'il tourne déjà et publie son espace WMI. Orbit n'installe aucun pilote.
use super::wmi::{Row, query};
use super::*;
use crate::model::Sensor;

pub fn read() -> Read<Vec<Sensor>> {
    Ok(query(r"root\LibreHardwareMonitor", "Sensor", &["Name", "SensorType", "Value"])?.iter().filter_map(sensor).collect())
}

fn sensor(row: &Row) -> Option<Sensor> {
    let kind = row.get("SensorType")?;
    let unit = match kind.as_str() {
        "Temperature" => "°C",
        "Fan" => "tr/min",
        _ => return None,
    };
    Some(Sensor {
        name: row.get("Name").cloned().unwrap_or_default(),
        kind: kind.clone(),
        value: row.get("Value")?.parse().ok().filter(|v: &f64| v.is_finite())?,
        unit: unit.into(),
        source: "LibreHardwareMonitor WMI (déjà installé)".into(),
    })
}

/// La température du processeur entier. Intel : « CPU Package » ; AMD : « Core (Tctl/Tdie) ».
pub fn cpu_temperature(sensors: &[Sensor]) -> Option<f64> {
    let cpu = |s: &&Sensor| {
        let name = s.name.to_lowercase();
        s.kind == "Temperature" && (name.contains("cpu package") || name.contains("(tctl/tdie)"))
    };
    sensors.iter().find(cpu).map(|s| s.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures_et_ventilateurs_seulement() {
        let row = |name: &str, kind: &str, value: &str| Row::from([("Name", name.into()), ("SensorType", kind.into()), ("Value", value.into())]);
        let rows = [
            row("CPU Total", "Load", "12"),
            row("GPU Core", "Temperature", "50"),
            row("Core (Tctl/Tdie)", "Temperature", "61.25"),
            row("Fan #1", "Fan", "NaN"),
            Row::from([("SensorType", "Fan".into())]),
        ];
        let sensors: Vec<Sensor> = rows.iter().filter_map(sensor).collect();
        assert_eq!(sensors.len(), 2);
        assert_eq!(cpu_temperature(&sensors), Some(61.25));
        assert_eq!(cpu_temperature(&sensors[..1]), None);
    }
}
