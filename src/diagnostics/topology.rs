//! Cartographie : seules les relations vérifiées donnent une arête.
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Computer,
    Gpu,
    Display,
    Disk,
    Volume,
    Device,
    Network,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub source: &'static str,
}

pub fn build(inventory: Option<&Inventory>) -> (Vec<Node>, Vec<Edge>) {
    let Some(inv) = inventory else { return Default::default() };
    let node = |prefix: &str, id: &str, label: &str, kind, description: &str| Node {
        id: format!("{prefix}:{id}"),
        label: label.into(),
        kind,
        description: description.into(),
    };
    let host = if inv.system.hostname.is_empty() { "Ordinateur" } else { &inv.system.hostname };
    let mut nodes =
        vec![Node { id: "computer".into(), label: host.into(), kind: NodeKind::Computer, description: "Ordinateur local".into() }];
    let mut edges = Vec::new();
    nodes.extend(inv.gpus.iter().map(|g| node("gpu", &g.id, &g.name, NodeKind::Gpu, &g.vendor)));
    nodes.extend(inv.displays.iter().map(|d| node("display", &d.id, &d.name, NodeKind::Display, &format!("{} × {}", d.width, d.height))));
    nodes.extend(inv.disks.iter().map(|d| node("disk", &d.id, &d.model, NodeKind::Disk, &d.bus)));
    for v in &inv.volumes {
        let label = if v.label.is_empty() { &v.id } else { &v.label };
        nodes.push(node("volume", &v.id, label, NodeKind::Volume, &v.id));
        if let Some(disk) = v.physical_id.as_ref().filter(|id| inv.disks.iter().any(|d| d.id == **id)) {
            edges.push(Edge {
                from: format!("disk:{disk}"),
                to: format!("volume:{}", v.id),
                source: "Association disque/volume vérifiée",
            });
        }
    }
    nodes.extend(inv.devices.iter().map(|d| node("device", &d.id, &d.name, NodeKind::Device, crate::format::connection(d.connection))));
    nodes.extend(inv.adapters.iter().map(|a| node("network", &a.id, &a.name, NodeKind::Network, &a.kind)));
    (nodes, edges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn seulement_les_associations_prouvees() {
        let mut inv = demo::inventory();
        inv.volumes[1].physical_id = Some("introuvable".into());
        inv.volumes[2].physical_id = None;
        inv.volumes[2].label.clear();
        let (nodes, edges) = build(Some(&inv));
        assert_eq!(edges, [Edge { from: "disk:0".into(), to: "volume:C:\\".into(), source: "Association disque/volume vérifiée" }]);
        let find = |id: String| nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(find(format!("device:{}", inv.devices[0].id)).description, "USB");
        assert_eq!(find("volume:E:\\".into()).label, "E:\\");
        let parts = [inv.gpus.len(), inv.displays.len(), inv.disks.len(), inv.volumes.len(), inv.devices.len(), inv.adapters.len()];
        assert_eq!(nodes.len(), 1 + parts.iter().sum::<usize>());
        assert_eq!(build(None), (vec![], vec![]));
    }
}
