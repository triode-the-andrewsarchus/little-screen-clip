//! The native renderer may place two service icons at one position even
//! with distinct authored sockets. Report actual collisions once per worker
//! result. Changing a port must remain an explicit, undoable decision.
use super::*;
use clip_ui::vectors::svg::Geometry;

#[derive(Default)]
pub(super) struct OutputCheck {
    affected: Vec<usize>,
    first: Option<[usize; 2]>,
    alternate: Option<(usize, usize, Side)>,
}

impl OutputCheck {
    pub(super) fn inspect(net: &Network, image: &Geometry) -> Self {
        let mut check = Self::default();
        let mut icons = Vec::new();
        for (i, node) in net.nodes.iter().enumerate() {
            if node.part.kind != Kind::Service {
                continue;
            }
            let key = format!("graph-0-architecture-service-{}", node.part.id);
            if let Some(&bounds) = image.groups.get(&key)
                && bounds.is_positive()
                && bounds.is_finite()
            {
                icons.push((i, bounds));
            }
        }
        for (n, &(a, ra)) in icons.iter().enumerate() {
            for &(b, rb) in &icons[n + 1..] {
                let overlap = ra.intersect(rb);
                let margin = ra.size().min_elem().min(rb.size().min_elem()) * 0.04;
                if overlap.size().min_elem() > margin {
                    check.affected.extend([a, b]);
                    check.first.get_or_insert([a, b]);
                }
            }
        }
        check.affected.sort_unstable();
        check.affected.dedup();
        if let Some(pair) = check.first {
            check.alternate = net.opposite_port(pair);
        }
        check
    }

    pub(super) fn has_collision(&self) -> bool {
        self.first.is_some()
    }
    pub(super) fn affected(&self, i: usize) -> bool {
        self.affected.binary_search(&i).is_ok()
    }

    pub(super) fn notice(
        &self,
        ui: &mut Ui,
        net: &Network,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let [a, b] = self.first?.map(|i| short(net.nodes[i].part.caption(), 18));
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{a} and {b} overlap in Rendered."),
            );
            let Some((i, end, side)) = self.alternate else {
                ui.small("Change a port or add a junction.");
                return None;
            };
            let c = &net.links[i].connection;
            let name = short(&net.nodes[c.ends[end].node].part.id, 16);
            let label = format!("Try {name}:{}", side.code());
            if ui
                .add(ButtonRole::Secondary.for_ui(ui, label).compact())
                .on_hover_text("Move the endpoint to a free, opposite port and check the result")
                .clicked()
            {
                let mut draft = c.clone();
                draft.ends[end].side = side;
                view.field_focus = Some(i.into());
                return Some(net.change_link(s, i, &draft));
            }
            None
        })
        .inner
    }
}

impl Network {
    pub(super) fn opposite_port(&self, pair: [usize; 2]) -> Option<(usize, usize, Side)> {
        for node in pair {
            for &i in self.nodes[node].sockets.iter().flatten() {
                let c = &self.links[i].connection;
                let end = usize::from(c.ends[0].node != node);
                let side = c.ends[1 - end].side.opposite();
                if side != c.ends[end].side
                    && self.free(Socket { node, side }, None)
                    && !c.boundary[end]
                {
                    return Some((i, end, side));
                }
            }
        }
        None
    }
}
