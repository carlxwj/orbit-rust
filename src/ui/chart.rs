//! Courbes de l'historique.
use super::kit::text;
use super::theme::{self, FAINT, INK, MUTED};
use crate::format;
use crate::model::LiveSample;
use rust_glass::Painter;
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    Cpu,
    Gpu,
    Ram,
    Vram,
    Disk,
    Temperature,
    Download,
    Upload,
}

impl Series {
    pub fn label(self) -> &'static str {
        match self {
            Series::Cpu => "Processeur",
            Series::Gpu => "Graphiques",
            Series::Ram => "Mémoire",
            Series::Vram => "VRAM",
            Series::Disk => "Disques",
            Series::Temperature => "Température",
            Series::Download => "Réception",
            Series::Upload => "Envoi",
        }
    }
    pub fn color(self) -> Color {
        match self {
            Series::Cpu => theme::CPU,
            Series::Gpu => theme::GPU,
            Series::Ram => theme::RAM,
            Series::Vram => theme::VRAM,
            Series::Disk => theme::DISK,
            Series::Temperature => theme::HEAT,
            Series::Download => theme::GREEN,
            Series::Upload => theme::ORANGE,
        }
    }
    /// `gpu` : numéro de la carte graphique suivie.
    pub fn value(self, s: &LiveSample, gpu: usize) -> Option<f64> {
        let g = s.gpus.get(gpu);
        let total = |f: fn(&crate::model::NetworkSample) -> Option<f64>| s.network.iter().filter_map(f).reduce(|a, b| a + b);
        match self {
            Series::Cpu => s.cpu.value,
            Series::Gpu => g?.load.value,
            Series::Ram => (s.memory.total > 0).then_some(s.memory.percent),
            Series::Vram => g.and_then(|g| Some(g.used.value? / g.total.value.filter(|t| *t > 0.0)? * 100.0)),
            Series::Disk => s.disk_activity.value,
            Series::Temperature => g?.temperature.value,
            Series::Download => total(|n| n.download.value),
            Series::Upload => total(|n| n.upload.value),
        }
    }
    pub fn unit(self) -> Unit {
        match self {
            Series::Temperature => Unit::Celsius,
            Series::Download | Series::Upload => Unit::BytesPerSecond,
            _ => Unit::Percent,
        }
    }
    pub fn line(self, history: &[LiveSample], gpu: usize) -> Line {
        let points = history.iter().map(|s| (s.timestamp, self.value(s, gpu))).collect();
        Line { label: self.label().into(), color: self.color(), points }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Celsius,
    BytesPerSecond,
}

impl Unit {
    /// Toujours autant de décimales, pour que la largeur ne bouge pas à chaque mesure.
    pub fn show(self, v: Option<f64>) -> String {
        match (self, v.filter(|v| v.is_finite())) {
            (_, None) => "—".into(),
            (Unit::Percent, Some(v)) => format!("{v:.1}\u{a0}%").replace('.', ","),
            (Unit::Celsius, Some(v)) => format!("{v:.0}\u{a0}°C"),
            (Unit::BytesPerSecond, v) => format::rate(v),
        }
    }
    fn tick(self, v: f64) -> String {
        match self {
            Unit::BytesPerSecond if v == 0.0 => "0".into(),
            Unit::BytesPerSecond => format::rate(Some(v)),
            Unit::Percent => format!("{}\u{a0}%", format::number(v, 0)),
            Unit::Celsius => format!("{}\u{a0}°C", format::number(v, 0)),
        }
    }
}

/// Une courbe libre : `(horodatage ms, valeur)`, valeur absente = trou.
pub struct Line {
    pub label: String,
    pub color: Color,
    pub points: Vec<(i64, Option<f64>)>,
}

impl Line {
    fn values(&self) -> impl Iterator<Item = f64> {
        self.points.iter().filter_map(|p| p.1).filter(|v| v.is_finite())
    }
    /// Minimum, moyenne et maximum des valeurs connues.
    pub fn stats(&self) -> Option<(f64, f64, f64)> {
        let (n, sum, min, max) =
            self.values().fold((0u32, 0.0, f64::MAX, f64::MIN), |(n, s, a, b), v| (n + 1, s + v, a.min(v), b.max(v)));
        (n > 0).then(|| (min, sum / n as f64, max))
    }
    fn last(&self) -> Option<f64> {
        self.points.last().and_then(|p| p.1)
    }
}

/// Les mesures des `ms` dernières millisecondes avant `end`.
pub fn since(history: &[LiveSample], end: i64, ms: i64) -> &[LiveSample] {
    let start = history.iter().rposition(|s| s.timestamp < end - ms).map_or(0, |i| i + 1);
    &history[start..]
}

/// Grande courbe avec échelle, légende et valeur sous la souris. Un trou reste un trou.
pub fn chart(ui: &mut Ui, id: &str, history: &[LiveSample], gpu: usize, series: &[Series], unit: Unit, height: f32) {
    let lines: Vec<Line> = series.iter().map(|s| s.line(history, gpu)).collect();
    plot(ui, id, &lines, unit, height);
}

/// Même rendu que `chart`, pour des points quelconques (le labo). Chaque courbe est à la même échelle.
/// Des horodatages de moins de 24 h depuis 1970 sont lus comme des durées écoulées.
pub fn plot(ui: &mut Ui, id: &str, lines: &[Line], unit: Unit, height: f32) {
    let r = ui.allocate(vec2(ui.available_width(), height));
    let used = legend(ui, r, lines, unit);
    curves(ui, id, Rect { min: vec2(r.left(), r.top() + used), max: r.max }, lines, unit);
}

/// Comme `plot`, sans la légende : la page la dessine à sa façon.
pub fn plain(ui: &mut Ui, id: &str, lines: &[Line], unit: Unit, height: f32) {
    let r = ui.allocate(vec2(ui.available_width(), height));
    curves(ui, id, r, lines, unit);
}

/// Petite courbe sans échelle, dans une zone donnée.
pub fn sparkline(ui: &mut Ui, zone: Rect, history: &[LiveSample], gpu: usize, series: Series) {
    let line = series.line(history, gpu);
    let Some((from, to)) = span(std::slice::from_ref(&line)) else { return };
    let (low, high, _) = scale(series.unit(), line.values());
    let inner = zone.shrink2(vec2(1.0, 2.0));
    let mut p = ui.painter();
    draw(&mut p, inner, &line, (from, to), (low, high), 1.6, 0.16);
}

/// Nom, valeur actuelle et résumé de chaque courbe : la couleur n'est jamais le seul repère. Rend la hauteur prise.
fn legend(ui: &mut Ui, r: Rect, lines: &[Line], unit: Unit) -> f32 {
    if lines.is_empty() {
        return 0.0;
    }
    let columns = ((r.width() / 215.0) as usize).clamp(1, lines.len());
    let w = r.width() / columns as f32;
    // Le résumé tient à droite, ou passe dessous.
    let wide = w >= 400.0;
    let h = if wide { 26.0 } else { 42.0 };
    for (i, l) in lines.iter().enumerate() {
        let at = r.min + vec2((i % columns) as f32 * w, (i / columns) as f32 * h);
        let room = w - 14.0;
        ui.painter().fill(rect(at.x, at.y + 8.0, 12.0, 3.0), Corner::Capsule, l.color);
        let value = unit.show(l.last());
        let vw = ui.layout_text(&value, &TextStyle::new(14.0).weight(Weight::Semibold)).size.x;
        let used = text(ui, at + vec2(19.0, 0.0), &l.label, 14.0, Weight::Medium, MUTED, room - 27.0 - vw);
        text(ui, at + vec2(27.0 + used, 0.0), &value, 14.0, Weight::Semibold, INK, vw + 1.0);
        if let Some((min, mean, max)) = l.stats() {
            let [a, b, c] = [min, mean, max].map(|v| unit.show(Some(v)));
            let t = format!("min {a} · moy {b} · max {c}");
            if wide {
                let tw = ui.layout_text(&t, &TextStyle::new(12.5)).size.x.min(room - 40.0 - used - vw);
                text(ui, at + vec2(w - tw - if columns > 1 { 20.0 } else { 0.0 }, 1.0), &t, 12.5, Weight::Regular, FAINT, tw + 0.5);
            } else {
                text(ui, at + vec2(19.0, 19.0), &t, 12.0, Weight::Regular, FAINT, room - 19.0);
            }
        }
    }
    lines.len().div_ceil(columns) as f32 * h
}

/// Repères, heures, courbes et valeurs sous la souris.
fn curves(ui: &mut Ui, id: &str, r: Rect, lines: &[Line], unit: Unit) {
    let id = ui.make_id(id);
    let response = ui.interact(id, r, Sense::Hover);
    if let Some(n) = ui.access(id, Role::Image, r) {
        let said: Vec<String> = lines
            .iter()
            .map(|l| {
                let now = l.last().map_or(format::UNAVAILABLE.into(), |v| unit.show(Some(v)));
                let range = l.stats().map_or(String::new(), |(a, _, b)| format!(", de {} à {}", unit.show(Some(a)), unit.show(Some(b))));
                format!("{} : {now}{range}", l.label)
            })
            .collect();
        n.label(format!("Courbe. {}", said.join(" ; ")));
    }

    let known = lines.iter().any(|l| l.values().next().is_some());
    let (Some((from, to)), true) = (span(lines), known) else {
        let waiting = lines.iter().all(|l| l.points.is_empty());
        let t = if waiting { "Les premières mesures arrivent…" } else { "Aucune mesure disponible sur cette période." };
        let l = ui.layout_text(t, &TextStyle::new(13.5).wrap(r.width() - 24.0).align(TextAlign::Center));
        ui.painter().fill(r, 12.0, Color::white(0.03));
        ui.painter().text_centered(r, &l, MUTED, 1.0);
        return;
    };

    let (low, high, step) = scale(unit, lines.iter().flat_map(|l| l.values()));
    let small = TextStyle::new(11.5);
    let ticks: Vec<_> = (0..=((high - low) / step).round() as usize)
        .map(|i| {
            let v = low + i as f64 * step;
            (v, ui.layout_text(&unit.tick(v), &small))
        })
        .collect();
    let gutter = ticks.iter().map(|t| t.1.size.x).fold(0.0, f32::max) + 10.0;
    let zone = Rect { min: r.min + vec2(gutter, 8.0), max: r.max - vec2(1.0, 22.0) };
    let y = |v: f64| zone.bottom() - ((v - low) / (high - low)).clamp(0.0, 1.0) as f32 * zone.height();
    let x = |t: i64| zone.left() + ((t - from) as f64 / (to - from) as f64) as f32 * zone.width();
    for (i, (v, l)) in ticks.iter().enumerate() {
        let at = y(*v).round();
        let mut p = ui.painter();
        p.fill(rect(zone.left(), at, zone.width(), 1.0), 0.0, Color::white(if i == 0 { 0.16 } else { 0.07 }));
        p.text(vec2(zone.left() - 10.0 - l.size.x, at - l.size.y * 0.5), l, FAINT);
    }
    // Une durée écoulée, ou une heure.
    let relative = to < 86_400_000;
    let (every, first) = hours(from, to, zone.width());
    let mut free = r.left();
    for t in (0..).map(|i| first + i * every).take_while(|t| *t <= to) {
        let s = if relative {
            format!("{}:{:02}", t / 60_000, t / 1000 % 60)
        } else if every < 60_000 {
            format::time(t)
        } else {
            format::hour(t)
        };
        let l = ui.layout_text(&s, &small);
        let left = x(t) - l.size.x * 0.5;
        if left < free || left + l.size.x > r.right() {
            continue;
        }
        free = left + l.size.x + 12.0;
        let mut p = ui.painter();
        p.fill(rect(x(t).round(), zone.bottom(), 1.0, 4.0), 0.0, Color::white(0.16));
        p.text(vec2(left, zone.bottom() + 6.0), &l, FAINT);
    }
    let fill = if lines.len() == 1 { 0.18 } else { 0.0 };
    let mut p = ui.painter();
    for l in lines {
        draw(&mut p, zone, l, (from, to), (low, high), 1.8, fill);
    }

    let Some(pointer) = response.pointer.filter(|p| response.hovered && p.x >= zone.left() - 4.0) else { return };
    let aim = from + (((pointer.x - zone.left()) / zone.width()).clamp(0.0, 1.0) as f64 * (to - from) as f64) as i64;
    let nearest = |l: &Line| l.points.iter().min_by_key(|p| (p.0 - aim).abs()).copied();
    let Some(at) = lines.iter().filter_map(nearest).map(|p| p.0).min_by_key(|t| (t - aim).abs()) else { return };
    // Une autre courbe n'a pas forcément de mesure à cet instant précis.
    let close = ((to - from) / 100).max(1);
    let rows: Vec<_> = lines
        .iter()
        .map(|l| (l, nearest(l).filter(|p| (p.0 - at).abs() <= close).and_then(|p| p.1).filter(|v| v.is_finite())))
        .collect();
    let mut p = ui.painter();
    p.fill(rect(x(at).round(), zone.top(), 1.0, zone.height()), 0.0, Color::white(0.34));
    for (l, v) in &rows {
        if let Some(v) = v {
            let c = vec2(x(at), y(*v));
            p.fill(Rect::from_center_size(c, vec2(10.0, 10.0)), Corner::Capsule, theme::NIGHT);
            p.fill(Rect::from_center_size(c, vec2(7.0, 7.0)), Corner::Capsule, l.color);
        }
    }
    let when = if relative { format!("{}:{:02}", at / 60_000, at / 1000 % 60) } else { format::time(at) };
    let when = ui.layout_text(&when, &TextStyle::new(12.0));
    let cells: Vec<_> = rows
        .iter()
        .map(|(l, v)| {
            let value = v.map_or("Pas de mesure".into(), |v| unit.show(Some(v)));
            let name = ui.layout_text(&l.label, &TextStyle::new(13.0)).size.x.min(150.0);
            (l, name, ui.layout_text(&value, &TextStyle::new(13.0).weight(Weight::Semibold)))
        })
        .collect();
    let w = cells.iter().map(|c| c.1 + c.2.size.x + 32.0).fold(when.size.x, f32::max) + 24.0;
    let size = vec2(w, 33.0 + 19.0 * cells.len() as f32);
    let left = if x(at) + 12.0 + w > r.right() { x(at) - 12.0 - w } else { x(at) + 12.0 };
    let tip = Rect::from_min_size(vec2(left.max(r.left()), zone.top() + 4.0), size);
    let mut p = ui.painter();
    p.shadow(tip, 12.0, 10.0, Color::black(0.4));
    p.fill(tip, 12.0, Color::hex(0x2B2B2A));
    p.stroke(tip.shrink(0.5), 12.0, 1.0, Color::white(0.14));
    p.text(tip.min + vec2(12.0, 8.0), &when, FAINT);
    for (i, (l, name, value)) in cells.iter().enumerate() {
        let at = tip.min + vec2(12.0, 26.0 + 19.0 * i as f32);
        ui.painter().fill(rect(at.x, at.y + 7.0, 10.0, 3.0), Corner::Capsule, l.color);
        text(ui, at + vec2(16.0, 0.0), &l.label, 13.0, Weight::Regular, MUTED, name + 0.5);
        ui.painter().text(vec2(tip.right() - 12.0 - value.size.x, at.y), value, INK);
    }
}

/// Premier et dernier instants ; une minute de recul tant qu'il n'y a qu'un point.
fn span(lines: &[Line]) -> Option<(i64, i64)> {
    let times = || lines.iter().flat_map(|l| l.points.iter().map(|p| p.0));
    let (from, to) = (times().min()?, times().max()?);
    Some(if to > from { (from, to) } else { (to - 60_000, to) })
}

/// Bas, haut et pas de l'échelle : 3 à 5 traits sur des valeurs rondes.
fn scale(unit: Unit, values: impl Iterator<Item = f64>) -> (f64, f64, f64) {
    let (min, max) = values.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    match unit {
        // Un cœur de processeur compté à 100 % peut dépasser : l'échelle s'agrandit au lieu de couper.
        Unit::Percent if max <= 100.0 => (0.0, 100.0, 25.0),
        Unit::Percent => {
            let step = round_step(max / 4.0, 10.0);
            (0.0, step * (max / step).ceil(), step)
        }
        Unit::Celsius => {
            let step = [5.0, 10.0, 20.0, 25.0, 50.0].into_iter().find(|s| (max / s).ceil() - (min / s).floor() <= 4.0).unwrap_or(100.0);
            let low = (min / step).floor();
            let high = (max / step).ceil().max(low + 2.0);
            (low * step, high * step, step)
        }
        Unit::BytesPerSecond => {
            let max = max.max(4096.0);
            // Rond dans l'unité affichée, qui avance par 1024.
            let base = 1024f64.powf((max / 4.0).log(1024.0).floor());
            let step = round_step(max / 4.0 / base, 10.0).min(1024.0) * base;
            (0.0, step * (max / step).ceil().max(3.0), step)
        }
    }
}

/// Le plus petit de 1, 2, 2,5, 5 (fois une puissance de `base`) au moins égal à `v`.
fn round_step(v: f64, base: f64) -> f64 {
    let p = base.powf(v.log(base).floor());
    [1.0, 2.0, 2.5, 5.0].into_iter().map(|k| k * p).find(|s| *s >= v * 0.999_999).unwrap_or(10.0 * p)
}

/// Écart entre deux heures sous l'axe, et la première.
fn hours(from: i64, to: i64, width: f32) -> (i64, i64) {
    const STEPS: [i64; 13] = [5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600];
    let most = (width / 90.0).clamp(1.0, 7.0) as i64;
    let step = STEPS.into_iter().map(|s| s * 1000).find(|s| (to - from) / s <= most).unwrap_or(86_400_000);
    (step, from.div_euclid(step) * step + if from.rem_euclid(step) == 0 { 0 } else { step })
}

/// Le temps saute entre `i - 1` et `i` : veille, arrêt, horloge changée. Comparé aux écarts voisins, car
/// l'intervalle peut changer (préférence, ou économie quand la fenêtre est cachée).
fn jump(points: &[(i64, Option<f64>)], i: usize) -> bool {
    let gap = |i: usize| if i == 0 { None } else { Some(points.get(i)?.0 - points[i - 1].0) };
    let Some(dt) = gap(i) else { return false };
    let usual = gap(i - 1).max(gap(i + 1)).unwrap_or(dt).max(1000);
    !(0..=150_000).contains(&dt) || dt as f64 > usual as f64 * 3.5
}

/// Suites de points à relier, à l'écran. Chaque tranche de `step` garde son minimum et son maximum.
fn runs(points: &[(i64, Option<f64>)], step: f32, place: impl Fn(i64, f64) -> Vec2) -> Vec<Vec<Vec2>> {
    let mut all: Vec<Vec<Vec2>> = Vec::new();
    let mut run = Vec::new();
    let mut slice: Option<(Vec2, Vec2, f32)> = None;
    let flush = |run: &mut Vec<Vec2>, slice: &mut Option<(Vec2, Vec2, f32)>| {
        if let Some((a, b, _)) = slice.take() {
            run.push(if a.x <= b.x { a } else { b });
            if a != b {
                run.push(if a.x <= b.x { b } else { a });
            }
        }
    };
    for (i, (t, v)) in points.iter().enumerate() {
        let v = v.filter(|v| v.is_finite());
        if v.is_none() || jump(points, i) {
            flush(&mut run, &mut slice);
            all.push(std::mem::take(&mut run));
        }
        let Some(v) = v else { continue };
        let at = place(*t, v);
        match &mut slice {
            Some((a, b, start)) if at.x - *start < step => {
                if at.y < a.y {
                    *a = at;
                } else if at.y > b.y {
                    *b = at;
                }
            }
            _ => {
                flush(&mut run, &mut slice);
                slice = Some((at, at, at.x));
            }
        }
    }
    flush(&mut run, &mut slice);
    all.push(run);
    all.retain(|r| !r.is_empty());
    all
}

/// Trace une courbe dans `zone`. `fill` : opacité du remplissage en haut de la zone, nulle en bas.
fn draw(p: &mut Painter, zone: Rect, line: &Line, time: (i64, i64), range: (f64, f64), width: f32, fill: f32) {
    let place = |t: i64, v: f64| {
        let x = (t - time.0) as f64 / (time.1 - time.0) as f64;
        let y = ((v - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
        vec2(zone.left() + x as f32 * zone.width(), zone.bottom() - y as f32 * zone.height())
    };
    for run in runs(&line.points, 1.5, place) {
        if let [only] = run[..] {
            p.fill(Rect::from_center_size(only, vec2(width, width) * 2.0), Corner::Capsule, line.color);
            continue;
        }
        if fill > 0.0 {
            under(p, zone, &run, line.color, fill);
        }
        stroke(p, &run, width, line.color);
    }
}

/// Remplissage sous la courbe, en colonnes de deux points au plus.
fn under(p: &mut Painter, zone: Rect, run: &[Vec2], color: Color, opacity: f32) {
    const COLUMN: f32 = 2.0;
    let (Some(first), Some(last)) = (run.first(), run.last()) else { return };
    let mut i = 0;
    let mut x = first.x.floor();
    while x < last.x {
        let right = (x + COLUMN).min(last.x.ceil());
        let c = ((x + right) * 0.5).clamp(first.x, last.x);
        while i + 2 < run.len() && run[i + 1].x < c {
            i += 1;
        }
        let (a, b) = (run[i], run[i + 1]);
        let y = a.y + (b.y - a.y) * ((c - a.x) / (b.x - a.x).max(1e-3)).clamp(0.0, 1.0);
        let top = color.fade(opacity * (zone.bottom() - y) / zone.height());
        // Chaque colonne s'arrête net à la suivante : ni couture claire, ni couture sombre.
        let clip = p.clip;
        p.clip = clip.intersect(rect(x, zone.top(), right - x, zone.height()));
        p.gradient(rect(x - 1.0, y, right - x + 2.0, zone.bottom() - y), 0.0, top, color.fade(0.0), vec2(0.0, 1.0));
        p.clip = clip;
        x = right;
    }
}

/// Ligne continue. Deux traits à bouts ronds se recouvrent à chaque point, et leur bord lissé, peint deux fois,
/// y ferait une perle : quand la direction change peu, chaque trait s'arrête donc net au point commun.
fn stroke(p: &mut Painter, run: &[Vec2], width: f32, color: Color) {
    // La carte graphique arrondit les bords au 1/256 de pixel : sans ce recouvrement, un pixel centré sur la coupe
    // n'est peint par aucun des deux traits.
    const OVERLAP: f32 = 0.01;
    let clip = p.clip;
    let step = |i: usize| run[i + 1] - run[i];
    // Coupe entre les traits `i - 1` et `i` : direction commune, si elle existe.
    let joint = |i: usize| {
        if i == 0 || i + 1 >= run.len() {
            return None;
        }
        let (a, b) = (step(i - 1).normalized(), step(i).normalized());
        (a.dot(b) > 0.9).then_some(a + b)
    };
    for i in 0..run.len() - 1 {
        let mut c = clip;
        for (at, d, start) in [(run[i], joint(i), true), (run[i + 1], joint(i + 1), false)] {
            let Some(d) = d else { continue };
            if d.x.abs() >= d.y.abs() {
                if start { c.min.x = c.min.x.max(at.x - OVERLAP) } else { c.max.x = c.max.x.min(at.x + OVERLAP) }
            } else if start == (d.y > 0.0) {
                c.min.y = c.min.y.max(at.y - OVERLAP);
            } else {
                c.max.y = c.max.y.min(at.y + OVERLAP);
            }
        }
        p.clip = c;
        p.line(run[i], run[i + 1], width, color);
    }
    p.clip = clip;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn at(t: i64, v: f64) -> Vec2 {
        vec2(t as f32 / 1000.0, -v as f32)
    }
    fn every(ms: i64, n: i64) -> Vec<(i64, Option<f64>)> {
        (0..n).map(|i| (i * ms, Some(i as f64 % 7.0))).collect()
    }

    #[test]
    fn un_trou_reste_un_trou() {
        let mut p = every(3000, 20);
        assert_eq!(runs(&p, 0.5, at).len(), 1);
        p[5].1 = None;
        p[6].1 = Some(f64::NAN);
        let r = runs(&p, 0.5, at);
        assert_eq!(r.iter().map(Vec::len).collect::<Vec<_>>(), [5, 13]);
        // Veille : les deux côtés ont une valeur, mais le temps a sauté.
        let mut p = every(3000, 20);
        p[10..].iter_mut().for_each(|q| q.0 += 40_000);
        assert_eq!(runs(&p, 0.5, at).len(), 2);
        assert!(runs(&[(0, None), (1000, None)], 0.5, at).is_empty());
        assert!(runs(&[], 0.5, at).is_empty());
    }

    #[test]
    fn changer_l_intervalle_n_est_pas_un_trou() {
        let mut p = every(1000, 10);
        p.extend((1..5).map(|i| (9000 + i * 60_000, Some(1.0))));
        assert_eq!(runs(&p, 0.5, at).len(), 1);
    }

    #[test]
    fn la_reduction_garde_les_extremes() {
        let mut p: Vec<_> = (0..3600).map(|i| (i * 1000, Some(50.0))).collect();
        p[1234].1 = Some(99.0);
        p[2345].1 = Some(1.0);
        let r = runs(&p, 1.5, |t, v| vec2(t as f32 / 3_600_000.0 * 600.0, -v as f32));
        assert_eq!(r.len(), 1);
        assert!(r[0].len() <= 802, "{}", r[0].len());
        assert!(r[0].iter().any(|q| q.y == -99.0) && r[0].iter().any(|q| q.y == -1.0));
        assert!(r[0].windows(2).all(|w| w[0].x <= w[1].x));
    }

    #[test]
    fn echelles_rondes() {
        assert_eq!(scale(Unit::Percent, [3.0, 40.0].into_iter()), (0.0, 100.0, 25.0));
        assert_eq!(scale(Unit::Percent, [260.0].into_iter()), (0.0, 300.0, 100.0));
        assert_eq!(scale(Unit::Celsius, [48.0, 67.0].into_iter()), (40.0, 70.0, 10.0));
        const MO: f64 = 1024.0 * 1024.0;
        assert_eq!(scale(Unit::BytesPerSecond, [23.0 * MO].into_iter()), (0.0, 30.0 * MO, 10.0 * MO));
        for v in [0.0, 1.0, 5e3, 9.9e5, 1.05e6, 7e8, 3e10, 1e13] {
            let (low, high, step) = scale(Unit::BytesPerSecond, [v].into_iter());
            let n = (high - low) / step;
            assert!(high >= v && (3.0..=4.0).contains(&n), "{v} : {n}");
        }
    }

    #[test]
    fn heures_rondes_et_peu_nombreuses() {
        for (span, width) in [(20_000, 300.0), (540_000, 560.0), (3_600_000, 1200.0), (90_000_000, 500.0)] {
            let from = 1_798_000_123_456;
            let (step, first) = hours(from, from + span, width);
            assert_eq!(first % step, 0);
            assert!(first >= from && first - from < step);
            assert!(span / step <= 7);
        }
    }

    #[test]
    fn valeurs_absentes_et_resume() {
        let h = demo::history(100);
        assert_eq!(Series::Gpu.value(&h[97], 0), None);
        assert_eq!(Series::Gpu.value(&h[10], 3), None);
        assert!(Series::Vram.value(&h[10], 0).is_some_and(|v| (0.0..100.0).contains(&v)));
        let mut s = h[10].clone();
        s.gpus[0].total.value = Some(0.0);
        s.network.clear();
        assert_eq!((Series::Vram.value(&s, 0), Series::Download.value(&s, 0)), (None, None));
        let l = Line { label: "a".into(), color: INK, points: vec![(0, Some(2.0)), (1, None), (2, Some(4.0))] };
        assert_eq!(l.stats(), Some((2.0, 3.0, 4.0)));
        assert_eq!(Line { points: vec![(0, None)], ..l }.stats(), None);
        assert_eq!(Unit::Percent.show(Some(42.0)), "42,0\u{a0}%");
        assert_eq!(Unit::BytesPerSecond.show(None), "—");
    }
}
