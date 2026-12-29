//! Sondes de LibreHardwareMonitor, seulement s'il tourne déjà : par son serveur local, ou par WMI pour ses versions
//! jusqu'à la 0.9.4. Orbit n'installe aucun pilote.
use super::wmi::{Row, query};
use super::*;
use crate::model::Sensor;
use serde_json::Value;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::time::Duration;

pub fn read() -> Read<Vec<Sensor>> {
    if let Some(sensors) = local_server().and_then(|page| serde_json::from_slice(&page).ok()).map(|root| tree(&root)) {
        return Ok(sensors);
    }
    Ok(query(r"root\LibreHardwareMonitor", "Sensor", &["Name", "SensorType", "Value"])?.iter().filter_map(sensor).collect())
}

/// `data.json` du serveur de LibreHardwareMonitor, à son port par défaut. Rien ne sort du PC.
fn local_server() -> Option<Vec<u8>> {
    // Un port fermé répond en 2 s sous Windows : on n'attend pas si longtemps.
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], 8085).into(), Duration::from_millis(250)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(b"GET /data.json HTTP/1.1\r\nHost: localhost:8085\r\nConnection: close\r\n\r\n").ok()?;
    let mut answer = Vec::new();
    stream.take(8 << 20).read_to_end(&mut answer).ok()?;
    body(&answer).map(<[u8]>::to_vec)
}

fn body(answer: &[u8]) -> Option<&[u8]> {
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    answer.starts_with(b"HTTP/1.1 200").then(|| &answer[end + 4..])
}

/// L'arbre des sondes, mis à plat.
fn tree(node: &Value) -> Vec<Sensor> {
    let text = |key: &str| node[key].as_str().unwrap_or_default().to_string();
    // « 45,0 °C » ou « 45.0 °C » selon la langue de Windows.
    let value = text("RawValue").split_whitespace().next().unwrap_or_default().replace(',', ".");
    let own = sensor(&Row::from([("Name", text("Text")), ("SensorType", text("Type")), ("Value", value)]));
    own.into_iter().chain(node["Children"].as_array().into_iter().flatten().flat_map(tree)).collect()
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
        source: "LibreHardwareMonitor (déjà installé)".into(),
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

    /// Même forme que `HttpServer.GenerateJsonForNode` de LibreHardwareMonitor 0.9.6.
    #[test]
    fn serveur_local() {
        let page = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n\
            {\"Text\":\"Sensor\",\"Value\":\"Value\",\"Children\":[{\"Text\":\"PC\",\"Value\":\"\",\"Children\":[\
            {\"Text\":\"Core (Tctl/Tdie)\",\"Type\":\"Temperature\",\"RawValue\":\"61,3 °C\",\"Children\":[]},\
            {\"Text\":\"Fan #1\",\"Type\":\"Fan\",\"RawValue\":\"780 RPM\",\"Children\":[]},\
            {\"Text\":\"Vcore\",\"Type\":\"Voltage\",\"RawValue\":\"1.2 V\",\"Children\":[]}]}]}";
        let sensors = tree(&serde_json::from_slice(body(page.as_bytes()).unwrap()).unwrap());
        assert_eq!((sensors.len(), cpu_temperature(&sensors), sensors[1].value), (2, Some(61.3), 780.0));
        assert_eq!(body(b"HTTP/1.1 401 Unauthorized\r\n\r\n{}"), None);
        assert_eq!(body(b"HTTP/1.1 200 OK\r\n"), None);
    }
}
