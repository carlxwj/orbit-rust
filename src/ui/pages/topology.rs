//! Cartographie : de l'ordinateur vers ses composants, avec les liens confirmés par Windows.
use crate::diagnostics::topology::{Edge, Node, NodeKind, build};
use crate::model::*;
use crate::ui::kit::{self, clickable, note, text};
use crate::ui::state::{AppState, category_icon};
use crate::ui::theme::*;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct State {
    /// Horodatage de l'inventaire dessiné.
    key: Option<i64>,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    icons: Vec<Icon>,
    /// Id du nœud choisi ; vide = l'ordinateur.
    selected: String,
    list: usize,
    filter: usize,
}

/// Parents, enfants éventuels, titre.
const SECTIONS: [(NodeKind, Option<NodeKind>, &str); 4] = [
    (NodeKind::Gpu, Some(NodeKind::Display), "Cartes graphiques et écrans"),
    (NodeKind::Disk, Some(NodeKind::Volume), "Disques et volumes"),
    (NodeKind::Device, None, "Périphériques"),
    (NodeKind::Network, None, "Réseau"),
];
const KINDS: [NodeKind; 6] =
    [NodeKind::Gpu, NodeKind::Display, NodeKind::Disk, NodeKind::Volume, NodeKind::Device, NodeKind::Network];

/// Traits opaques : deux morceaux qui se recouvrent ne laissent pas de point plus clair.
const WIRE: Color = Color::hex(0x5C5C5A);
const NODE: f32 = 46.0;
const ROW: f32 = NODE + 8.0;
/// Les composants commencent ici ; à gauche passent le tronc et les rails.
const INDENT: f32 = 78.0;
const TRUNK: f32 = 22.0;
/// Du bord d'une colonne à son rail.
const RAIL: f32 = 18.0;

fn kind_name(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Computer => "Ordinateur",
        NodeKind::Gpu => "Carte graphique",
        NodeKind::Display => "Écran",
        NodeKind::Disk => "Disque physique",
        NodeKind::Volume => "Volume",
        NodeKind::Device => "Périphérique",
        NodeKind::Network => "Réseau",
    }
}

fn plural_name(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Computer => "Ordinateur",
        NodeKind::Gpu => "Cartes graphiques",
        NodeKind::Display => "Écrans",
        NodeKind::Disk => "Disques physiques",
        NodeKind::Volume => "Volumes",
        NodeKind::Device => "Périphériques",
        NodeKind::Network => "Réseau",
    }
}

fn icon(n: &Node, inventory: Option<&Inventory>) -> Icon {
    match n.kind {
        NodeKind::Computer => Icon::Cpu,
        NodeKind::Gpu => Icon::Gpu,
        NodeKind::Display => Icon::Desktop,
        NodeKind::Disk => Icon::Disk,
        NodeKind::Volume => Icon::Folder,
        NodeKind::Network => Icon::Wifi,
        NodeKind::Device => inventory
            .and_then(|i| i.devices.iter().find(|d| !d.id.is_empty() && n.id.ends_with(&d.id)))
            .map_or(Icon::Devices, |d| category_icon(d.category)),
    }
}

/// Le dessin, relatif au coin haut gauche.
#[derive(Default)]
struct Plan {
    height: f32,
    /// Numéro du nœud et sa place.
    nodes: Vec<(usize, Rect)>,
    /// Centre de l'icône, titre, nombre de composants, icône.
    heads: Vec<(Vec2, &'static str, usize, NodeKind)>,
    wires: Vec<(Vec2, Vec2)>,
    /// Emplacement de la mention « lien non communiqué ».
    unlinked: Vec<Rect>,
}

/// Chaque nœud a une place et une seule, même si sa relation manque.
fn plan(nodes: &[Node], edges: &[Edge], width: f32) -> Plan {
    let mut out = Plan::default();
    let of = |k: NodeKind| (0..nodes.len()).filter(move |&i| nodes[i].kind == k);
    if let Some(i) = of(NodeKind::Computer).next() {
        out.nodes.push((i, rect(0.0, 0.0, 300f32.min(width), NODE)));
    }
    let mut y = NODE;
    let mut trunk = y;
    for (parent, child, title) in SECTIONS {
        let count = of(parent).count() + child.map_or(0, |c| of(c).count());
        if count == 0 {
            continue;
        }
        y += 18.0;
        let head = vec2(INDENT - RAIL, y + 11.0);
        out.heads.push((head, title, count, parent));
        out.wires.push((vec2(TRUNK, head.y), vec2(head.x - 14.0, head.y)));
        trunk = head.y;
        y += 34.0;
        let bus = y - 8.0;
        let mut rail = None;
        if let Some(child) = child {
            let w = ((width - INDENT - 72.0) * 0.5).min(400.0);
            let right = INDENT + w + 72.0;
            let mut left: Vec<usize> = of(child).collect();
            for p in of(parent) {
                let linked = |k: &usize| edges.iter().any(|e| e.from == nodes[p].id && e.to == nodes[*k].id);
                let (kids, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(linked);
                left = rest;
                let rows = kids.len().max(1) as f32;
                let r = rect(INDENT, y + (rows - 1.0) * ROW * 0.5, w, NODE);
                out.wires.push((vec2(head.x, r.center().y), vec2(INDENT, r.center().y)));
                rail = Some(r.center().y);
                out.nodes.push((p, r));
                for (j, k) in kids.into_iter().enumerate() {
                    out.nodes.push((k, rect(right, y + j as f32 * ROW, w, NODE)));
                }
                y += rows * ROW;
            }
            if !left.is_empty() {
                out.unlinked.push(rect(INDENT, y, w, NODE));
            }
            for k in left {
                out.nodes.push((k, rect(right, y, w, NODE)));
                y += ROW;
            }
            if let Some(end) = rail {
                out.wires.push((vec2(head.x, head.y + 12.0), vec2(head.x, end)));
            }
        } else {
            let gap = 30.0;
            let n = (((width - INDENT + gap) / (220.0 + gap)) as usize).clamp(1, 4);
            let w = (width - INDENT - gap * (n as f32 - 1.0)) / n as f32;
            let items: Vec<usize> = of(parent).collect();
            for (j, k) in items.iter().enumerate() {
                let r = rect(INDENT + (j % n) as f32 * (w + gap), y + (j / n) as f32 * ROW, w, NODE);
                out.wires.push((vec2(r.left() - RAIL, r.center().y), vec2(r.left(), r.center().y)));
                // Le dernier de sa colonne : le rail descend jusqu'à lui.
                if j + n >= items.len() {
                    out.wires.push((vec2(r.left() - RAIL, bus), vec2(r.left() - RAIL, r.center().y)));
                }
                out.nodes.push((*k, r));
            }
            let last = INDENT + (items.len().min(n) - 1) as f32 * (w + gap) - RAIL;
            out.wires.push((vec2(head.x, head.y + 12.0), vec2(head.x, bus)));
            out.wires.push((vec2(head.x, bus), vec2(last, bus)));
            y += items.len().div_ceil(n) as f32 * ROW;
        }
    }
    if trunk > NODE {
        out.wires.push((vec2(TRUNK, NODE), vec2(TRUNK, trunk)));
    }
    out.height = y;
    out
}

/// Courbe horizontale aux deux bouts, en petits segments.
fn curve(p: &mut rust_glass::paint::Painter, a: Vec2, b: Vec2, width: f32, color: Color) {
    let steps = if (a.y - b.y).abs() < 0.5 { 1 } else { 20 };
    let at = |i: i32| {
        let t = i as f32 / steps as f32;
        vec2(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t * t * (3.0 - 2.0 * t))
    };
    for i in 0..steps {
        p.line(at(i), at(i + 1), width, color);
    }
}

impl State {
    fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// Les composants liés à `id`, et d'où vient l'information.
    fn links<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (&'a Node, &'static str)> {
        self.edges.iter().filter_map(move |e| {
            let other = if e.from == id { &e.to } else if e.to == id { &e.from } else { return None };
            Some((self.node(other)?, e.source))
        })
    }
    fn links_text(&self, id: &str) -> String {
        let label = |n: &Node| match n.kind {
            // Deux volumes portent souvent le même nom : la lettre les distingue.
            NodeKind::Volume if n.description != n.label => format!("{} ({})", n.label, n.description),
            _ => n.label.clone(),
        };
        self.links(id).map(|(n, _)| label(n)).collect::<Vec<_>>().join(", ")
    }
}

/// La fiche du composant choisi, toujours de la même hauteur.
fn card(ui: &mut Ui, st: &State) {
    let Some(i) = st.nodes.iter().position(|n| n.id == st.selected) else { return };
    let n = &st.nodes[i];
    ui.card(|ui| {
        let r = ui.allocate(vec2(ui.available_width(), 70.0));
        let disc = rect(r.left(), r.top() + 8.0, 54.0, 54.0);
        ui.painter().fill(disc, Corner::Capsule, Color::white(0.10));
        ui.painter().icon(disc.center(), 26.0, st.icons[i], INK);
        let (x, w) = (r.left() + 70.0, r.width() - 70.0);
        text(ui, vec2(x, r.top() + 1.0), &n.label, 19.0, Weight::Bold, INK, w);
        let kind = kind_name(n.kind);
        let redundant = n.description.trim().is_empty() || n.description.starts_with(kind);
        let about = if redundant { kind.into() } else { format!("{kind} · {}", n.description) };
        text(ui, vec2(x, r.top() + 28.0), &about, 13.5, Weight::Regular, MUTED, w);
        let links = st.links_text(&n.id);
        let line = if n.kind == NodeKind::Computer {
            let (c, e) = (st.nodes.len() - 1, st.edges.len());
            let s = |n: usize| if n > 1 { "s" } else { "" };
            format!("{c} composant{0} détecté{0}, {e} lien{1} confirmé{1} par Windows", s(c), s(e))
        } else if links.is_empty() {
            "Windows ne dit pas à quoi il est relié. Ce composant n’est pas forcément débranché.".into()
        } else {
            let source = st.links(&n.id).next().map_or("", |l| l.1);
            format!("Relié à {links} · {source}")
        };
        text(ui, vec2(x, r.top() + 49.0), &line, 13.0, Weight::Regular, if links.is_empty() { FAINT } else { INK }, w);
    });
}

fn graph(ui: &mut Ui, st: &State) -> Option<String> {
    let plan = plan(&st.nodes, &st.edges, ui.available_width());
    let zone = ui.allocate(vec2(ui.available_width(), plan.height));
    let o = zone.min;
    let accent = ui.ctx.theme.accent;
    let computer = st.node(&st.selected).is_none_or(|n| n.kind == NodeKind::Computer);
    let near = |id: &str| id == st.selected || st.links(&st.selected).any(|(n, _)| n.id == id);

    let mut p = ui.painter();
    for (a, b) in &plan.wires {
        p.line(o + *a, o + *b, 1.5, WIRE);
    }
    let place = |id: &str| plan.nodes.iter().find(|(i, _)| st.nodes[*i].id == id).map(|x| x.1);
    for e in &st.edges {
        // Deux nœuds d'une même colonne : pas de trait, la fiche et la liste donnent le lien.
        if let (Some(a), Some(b)) = (place(&e.from), place(&e.to))
            && b.left() > a.right()
        {
            let lit = e.from == st.selected || e.to == st.selected;
            let (a, b) = (o + vec2(a.right(), a.center().y), o + vec2(b.left(), b.center().y));
            curve(&mut p, a, b, if lit { 2.5 } else { 1.5 }, if lit { accent } else { MUTED.lerp(WIRE, 0.4) });
            for c in [a, b] {
                p.fill(Rect::from_center_size(c, vec2(7.0, 7.0)), Corner::Capsule, if lit { accent } else { MUTED });
            }
        }
    }
    for (c, title, count, kind) in &plan.heads {
        let i = match kind {
            NodeKind::Gpu => Icon::Desktop,
            NodeKind::Disk => Icon::Disk,
            NodeKind::Device => Icon::Keyboard,
            _ => Icon::Wifi,
        };
        ui.painter().icon(o + *c, 18.0, i, MUTED);
        let used = text(ui, o + *c + vec2(18.0, -9.5), title, 14.0, Weight::Semibold, INK, zone.width() - 130.0);
        text(ui, o + *c + vec2(26.0 + used, -8.5), &count.to_string(), 13.0, Weight::Regular, FAINT, 40.0);
    }
    for r in &plan.unlinked {
        text(ui, o + r.min + vec2(2.0, 14.0), "Lien non communiqué par Windows", 12.5, Weight::Regular, FAINT, r.width() - 4.0);
    }

    let mut clicked = None;
    for (i, r) in &plan.nodes {
        let n = &st.nodes[*i];
        let r = Rect { min: o + r.min, max: o + r.max };
        let chosen = n.id == st.selected;
        let name = format!("{}, {}{}", n.label, kind_name(n.kind), if chosen { ", choisi" } else { "" });
        let (resp, h) = clickable(ui, &n.id, r, &name, 12.0);
        let lit = near(&n.id);
        let dim = if computer || lit || h > 0.5 { 1.0 } else { 0.55 };
        let mut p = ui.painter();
        p.fill(r, 12.0, Color::white(if chosen { 0.18 } else { 0.07 + 0.06 * h }));
        if chosen || (lit && !computer) {
            p.stroke(r.shrink(0.75), 12.0, 1.5, if chosen { INK } else { accent });
        }
        p.icon(vec2(r.left() + 22.0, r.center().y), 20.0, st.icons[*i], MUTED.fade(dim));
        let (x, w) = (r.left() + 42.0, r.width() - 52.0);
        let alone = n.description.trim().is_empty();
        text(ui, vec2(x, r.top() + if alone { 14.0 } else { 5.0 }), &n.label, 13.5, Weight::Semibold, INK.fade(dim), w);
        text(ui, vec2(x, r.top() + 24.0), &n.description, 12.0, Weight::Regular, FAINT.fade(dim), w);
        if resp.clicked() {
            clicked = Some(n.id.clone());
        }
    }
    clicked
}

fn list(ui: &mut Ui, st: &State) -> Option<String> {
    let mut clicked = None;
    for (k, kind) in KINDS.into_iter().enumerate() {
        if st.filter != 0 && st.filter != k + 1 {
            continue;
        }
        let nodes: Vec<_> = st.nodes.iter().filter(|n| n.kind == kind).collect();
        kit::panel(ui, [Icon::Gpu, Icon::Desktop, Icon::Disk, Icon::Folder, Icon::Keyboard, Icon::Wifi][k], plural_name(kind), |ui| {
            if nodes.is_empty() {
                kit::body(ui, "Aucun composant détecté.");
            }
            ui.spacing = 2.0;
            for n in nodes {
                let r = ui.allocate(vec2(ui.available_width(), 34.0));
                let chosen = n.id == st.selected;
                let links = st.links_text(&n.id);
                let link = if links.is_empty() { "Lien non communiqué".into() } else { format!("Relié à {links}") };
                let name = format!("{}, {}, {link}{}", n.label, n.description, if chosen { ", choisi" } else { "" });
                let (resp, h) = clickable(ui, &n.id, r, &name, 10.0);
                ui.painter().fill(r, 10.0, Color::white(if chosen { 0.14 } else { 0.07 * h }));
                let w = r.width() - 20.0;
                let at = |k: f32| r.min + vec2(10.0 + w * k, 7.5);
                text(ui, at(0.0), &n.label, 13.5, Weight::Medium, INK, w * 0.42);
                text(ui, at(0.44), &n.description, 13.0, Weight::Regular, MUTED, w * 0.22);
                text(ui, at(0.68), &link, 13.0, Weight::Regular, if links.is_empty() { FAINT } else { MUTED }, w * 0.32);
                if resp.clicked() {
                    clicked = Some(n.id.clone());
                }
            }
        });
    }
    clicked
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let Some(inventory) = app.inventory.as_deref() else {
        ui.card(|ui| kit::empty(ui, "Lecture de l’inventaire matériel…", "", true));
        return;
    };
    if st.key != Some(inventory.timestamp) {
        st.key = Some(inventory.timestamp);
        (st.nodes, st.edges) = build(Some(inventory));
        st.icons = st.nodes.iter().map(|n| icon(n, Some(inventory))).collect();
    }
    if st.node(&st.selected).is_none() {
        st.selected = st.nodes.first().map_or(String::new(), |n| n.id.clone());
    }

    card(ui, st);
    ui.horizontal(|ui| {
        ui.add(Segmented::new(&mut st.list, &["Graphe", "Liste"]).width(200.0));
        if st.list == 1 {
            let mut names = vec!["Tous les composants"];
            names.extend(KINDS.map(plural_name));
            ComboBox::new(&mut st.filter, &names).width(220.0).show(ui);
        }
    });
    let clicked = if st.list == 1 { list(ui, st) } else { ui.card(|ui| graph(ui, st)) };
    if let Some(id) = clicked {
        st.selected = id;
        ui.ctx.request_relayout();
    }
    note(
        ui,
        "Orbit ne trace entre deux composants que les liens donnés par Windows. Il n’en devine aucun, par exemple entre un \
         récepteur USB et une souris.",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn node(kind: NodeKind, i: usize, label: &str, description: &str) -> Node {
        Node { id: format!("{kind:?}:{i}"), label: label.into(), kind, description: description.into() }
    }

    fn sample(devices: usize) -> (Vec<Node>, Vec<Edge>) {
        let mut n = vec![node(NodeKind::Computer, 0, "PC-DEMO", "Ordinateur local")];
        n.push(node(NodeKind::Gpu, 0, "AMD Radeon RX 9070 XT", "AMD"));
        n.push(node(NodeKind::Display, 0, "OLED 27 pouces", "2560 × 1440"));
        n.push(node(NodeKind::Display, 1, "Écran secondaire", "1920 × 1080"));
        n.push(node(NodeKind::Display, 2, "Écran sans lien", "1920 × 1080"));
        for (i, v) in [2, 1, 0].into_iter().enumerate() {
            n.push(node(NodeKind::Disk, i, "Démo NVMe 2 To", "NVMe"));
            n.extend((0..v).map(|j| node(NodeKind::Volume, i * 10 + j, "Jeux", "D:\\")));
        }
        let long = "Périphérique".repeat(9);
        n.extend((0..devices).map(|i| node(NodeKind::Device, i, if i == 1 { &long } else { "Souris sans fil" }, "Bluetooth")));
        n.push(node(NodeKind::Network, 0, "Ethernet", "Ethernet"));
        let e = |a: &str, b: &str| Edge { from: a.into(), to: b.into(), source: "Association vérifiée" };
        let edges = vec![
            e("Gpu:0", "Display:0"),
            e("Gpu:0", "Display:1"),
            e("Disk:0", "Volume:0"),
            e("Disk:0", "Volume:1"),
            e("Disk:1", "Volume:10"),
        ];
        (n, edges)
    }

    #[test]
    fn chaque_composant_a_une_place_libre() {
        for devices in [0, 1, 2, 30] {
            for width in [580.0, 962.0, 1240.0] {
                let (n, e) = sample(devices);
                let p = plan(&n, &e, width);
                let mut seen: Vec<_> = p.nodes.iter().map(|x| x.0).collect();
                seen.sort();
                assert_eq!(seen, (0..n.len()).collect::<Vec<_>>());
                for (i, (_, a)) in p.nodes.iter().enumerate() {
                    assert!(a.left() >= 0.0 && a.right() <= width + 0.5 && a.bottom() <= p.height, "{a:?}");
                    for (_, b) in &p.nodes[i + 1..] {
                        assert!(a.right() <= b.left() || b.right() <= a.left() || a.bottom() <= b.top() || b.bottom() <= a.top());
                    }
                }
            }
        }
        assert_eq!(plan(&[], &[], 580.0).nodes.len(), 0);
    }

    fn shell(devices: usize, selected: &str, list: usize) -> crate::ui::Shell {
        let mut s = super::super::diagnostics::still(Page::Topology);
        let st = &mut s.pages.topology;
        (st.nodes, st.edges) = sample(devices);
        st.icons = st.nodes.iter().map(|n| icon(n, None)).collect();
        st.key = s.app.inventory.as_ref().map(|i| i.timestamp);
        (st.selected, st.list) = (selected.into(), list);
        s
    }

    #[test]
    fn un_clic_choisit_le_composant() {
        let mut s = shell(1, "", 0);
        let mut screen = super::super::diagnostics::Screen::new(900, 1100);
        screen.click(&mut s, "OLED 27 pouces, Écran");
        assert_eq!(s.pages.topology.selected, "Display:0");
        assert_eq!(s.pages.topology.links_text("Disk:1"), "Jeux (D:\\)");
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn captures_de_la_carte() {
        demo::capture(&mut shell(1, "", 0), 900, 1100, "g topologie 1", |_, _| {});
        demo::capture(&mut shell(30, "Disk:0", 0), 900, 1750, "g topologie 30", |_, _| {});
        demo::capture(&mut shell(30, "Device:3", 0), 1280, 1400, "g topologie 30 large", |_, _| {});
        demo::capture(&mut shell(5, "Volume:0", 1), 900, 1400, "g topologie liste", |_, _| {});
        demo::capture(&mut shell(0, "", 0), 900, 620, "g topologie absente", |_, s| s.app.inventory = None);
    }
}
