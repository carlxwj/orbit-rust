//! Nombres, tailles, dates et libellés en français.
use crate::model::*;
use chrono::{DateTime, Datelike, Local, TimeZone};
use std::fmt::Display;

/// 1234.5 → « 1 234,5 » ; les zéros finaux tombent.
pub fn number(value: f64, digits: usize) -> String {
    let text = format!("{:.digits$}", value.abs());
    let (whole, dec) = text.split_once('.').unwrap_or((&text, ""));
    let dec = dec.trim_end_matches('0');
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if !dec.is_empty() {
        out.push(',');
        out.push_str(dec);
    }
    if value < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') { format!("-{out}") } else { out }
}

pub fn size(bytes: Option<f64>) -> String {
    const K: f64 = 1024.0;
    match bytes {
        None => "—".into(),
        Some(v) if v >= K.powi(4) => format!("{} To", number(v / K.powi(4), 1)),
        Some(v) if v >= K.powi(3) => format!("{} Go", number(v / K.powi(3), 1)),
        Some(v) if v >= K.powi(2) => format!("{} Mo", number(v / K.powi(2), 1)),
        Some(v) => format!("{} Ko", number(v / K, 1)),
    }
}

pub fn rate(bytes: Option<f64>) -> String {
    bytes.map_or("—".into(), |v| format!("{}/s", size(Some(v))))
}

pub const UNAVAILABLE: &str = "Non disponible";

/// Valeur d'un `Metric`, avec son unité, ou « Non disponible ».
pub fn metric(m: &Metric<f64>) -> String {
    let Some(v) = m.value else { return UNAVAILABLE.into() };
    let digits = if m.unit.as_deref() == Some("Hz") { 3 } else { 2 };
    match &m.unit {
        Some(u) => format!("{} {u}", number(v, digits)),
        None => number(v, digits),
    }
}

pub fn yes_no(m: &Metric<bool>) -> String {
    match m.value {
        Some(true) => "Oui".into(),
        Some(false) => "Non".into(),
        None => UNAVAILABLE.into(),
    }
}

pub fn text_metric<T: Display>(m: &Metric<T>) -> String {
    m.value.as_ref().map_or(UNAVAILABLE.into(), |v| v.to_string())
}

/// Le texte, ou « Non disponible » s'il est vide.
pub fn or_unavailable(text: &str) -> &str {
    if text.trim().is_empty() { UNAVAILABLE } else { text }
}

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_default()
}

/// 14:05:09
pub fn time(ms: i64) -> String {
    local(ms).format("%H:%M:%S").to_string()
}

/// 14:05
pub fn hour(ms: i64) -> String {
    local(ms).format("%H:%M").to_string()
}

/// 29/12/2026 14:05
pub fn date_time(ms: i64) -> String {
    local(ms).format("%d/%m/%Y %H:%M").to_string()
}

/// mardi 29 décembre
pub fn long_date(ms: i64) -> String {
    const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    const MONTHS: [&str; 12] =
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    let d = local(ms);
    format!("{} {} {}", DAYS[d.weekday().num_days_from_monday() as usize], d.day(), MONTHS[d.month0() as usize])
}

/// « 3 h 12 min »
pub fn uptime(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{} h {} min", s / 3600, s % 3600 / 60)
}

pub fn state(s: MetricState) -> &'static str {
    match s {
        MetricState::Available => "Disponible",
        MetricState::Unsupported => UNAVAILABLE,
        MetricState::PermissionRequired => "Accès refusé par Windows",
        MetricState::TemporarilyUnavailable => "Temporairement indisponible",
        MetricState::Error => "Erreur de lecture",
    }
}

pub fn category(c: Category) -> &'static str {
    match c {
        Category::Keyboard => "Clavier",
        Category::Mouse => "Souris",
        Category::Headset => "Casque",
        Category::Controller => "Manette",
        Category::Audio => "Audio",
        Category::Receiver => "Récepteur",
        Category::Other => "Autre appareil",
    }
}

pub fn connection(c: Connection) -> &'static str {
    match c {
        Connection::Usb => "USB",
        Connection::Bluetooth => "Bluetooth",
        Connection::Wireless24 => "Récepteur USB 2,4 GHz",
        Connection::WirelessReceiver => "Récepteur sans fil",
        Connection::Internal => "Intégré à la carte mère",
        Connection::Display => "HDMI ou DisplayPort",
        Connection::Virtual => "Virtuel (logiciel)",
        Connection::Unknown => "Connexion non déterminée",
    }
}

pub fn presence(p: Presence) -> &'static str {
    match p {
        Presence::Connected => "Présent dans Windows",
        Presence::ReceiverPresent => "Récepteur présent",
        Presence::Disconnected => "Déconnecté",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_et_tailles_en_francais() {
        assert_eq!(number(1234.5, 1), "1\u{a0}234,5");
        assert_eq!(number(50.0, 2), "50");
        assert_eq!(number(-0.001, 1), "0");
        assert_eq!(number(-12.25, 2), "-12,25");
        assert_eq!(number(1_000_000.0, 0), "1\u{a0}000\u{a0}000");
        assert_eq!(size(Some(1024f64.powi(3) * 1.5)), "1,5 Go");
        assert_eq!(size(None), "—");
        assert_eq!(rate(Some(2048.0)), "2 Ko/s");
        assert_eq!(metric(&Metric::new(Some(239.96), "x").unit("Hz")), "239,96 Hz");
        assert_eq!(metric(&Metric::new(None, "x")), UNAVAILABLE);
    }
}
