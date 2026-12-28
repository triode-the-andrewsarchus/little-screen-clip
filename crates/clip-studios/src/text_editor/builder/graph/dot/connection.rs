//! The two grips are always in DOT statement order. A reverse arrowhead,
//! compass point or inherited headport must never change which end moves.
use super::*;
use edit::Draft;

pub(super) const COMPASS: &[tools::Choice] = &[
    ("Auto", ""),
    ("North", "n"),
    ("NE", "ne"),
    ("East", "e"),
    ("SE", "se"),
    ("South", "s"),
    ("SW", "sw"),
    ("West", "w"),
    ("NW", "nw"),
    ("Center", "c"),
    ("Default", "_"),
];

pub(super) fn checked_port(port: &str) -> Result<&str, &'static str> {
    if port.len() > 512 || port.contains(['"', '\\', '\n', '\r']) || port.matches(':').count() > 1 {
        return Err("Edit long or escaped port names in Source.");
    }
    Ok(port)
}

fn named(n: &Node, key: &str) -> bool {
    !key.is_empty() && n.members.iter().any(|field| field.key == key)
}

pub(super) fn attachment<'a>(n: &Node, value: &'a str) -> (&'a str, &'a str) {
    if let Some(pair) = value.split_once(':') {
        pair
    } else if named(n, value) || !COMPASS.iter().any(|(_, key)| *key == value) {
        (value, "")
    } else {
        ("", value)
    }
}

pub(super) fn suffix(target: &Node, port: &str, compass: &str) -> Draft {
    if port.is_empty() && named(target, compass) {
        return Err("This compass point names a target port. Choose Auto first.");
    }
    if !port.is_empty() && !named(target, port) {
        return Err("This node lacks that port. Choose Whole node or drag the end circle.");
    }
    if port.contains(':') {
        return Err("Edit port names containing a colon in Source.");
    }
    Ok(match (port, compass) {
        ("", _) => compass.into(),
        (_, "") => port.into(),
        _ => format!("{port}:{compass}"),
    })
}

impl Editor {
    // Ports shows caption-only fields too. A drop on one must never
    // silently attach to the whole record.
    pub(super) fn field_key<'a>(&self, g: &'a Graph, port: Port) -> Result<&'a str, &'static str> {
        if port.node >= self.places.len() {
            return Err("Choose a node or port inside the cluster.");
        }
        if port.row.is_none() {
            return Ok("");
        }
        let key = g.endpoint(port).key.as_str();
        if key.is_empty() {
            return Err("This field has no port key. Choose the node header or a named port.");
        }
        if key.contains(':') {
            return Err("Edit port names containing a colon in Source.");
        }
        checked_port(key)
    }

    pub(super) fn check_pair(
        &self,
        g: &Graph,
        skip: Option<usize>,
        pair: [usize; 2],
    ) -> Result<(), &'static str> {
        if self.strict
            && g.links.iter().enumerate().any(|(i, l)| {
                skip != Some(i)
                    && (pair == [l.from, l.to] || (!g.directed && pair == [l.to, l.from]))
            })
        {
            return Err("Strict graphs allow just one link between these nodes.");
        }
        Ok(())
    }

    pub(super) fn editable_ends(&self, s: &str, i: usize) -> [bool; 2] {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        // Editing the shared middle of a chain would reconnect two links.
        let outer = [statement.chain.first(), statement.chain.last()];
        std::array::from_fn(|side| {
            outer[side] == Some(&segment.ends[side].span)
                && statement.style.read(s, ["ltail", "lhead"][side]).is_empty()
        })
    }

    pub(super) fn rewire(
        &self,
        s: &str,
        g: &Graph,
        i: usize,
        side: usize,
        to: usize,
        replacement: Option<&str>,
    ) -> Draft {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        let end = &segment.ends[side];
        if !self.editable_ends(s, i)[side] {
            return Err("Use Source for cluster ends and endpoint sets, or split this chain.");
        }
        if to >= self.places.len() {
            return Err("Choose a node or port inside the cluster.");
        }
        let target = &g.nodes[to];
        if statement.scope != 0 && self.scope(target.parent) != statement.scope {
            return Err("This link also assigns group membership. Choose a node in that group.");
        }
        let mut pair = segment.ends.each_ref().map(|e| e.node);
        pair[side] = to;
        self.check_pair(g, Some(i), pair)?;

        let current = statement.port(s, end, side);
        // Attributes and suffixes follow the node token, so replacing one
        // first leaves all the identifier offsets below intact.
        let next = replacement
            .filter(|&v| v != current)
            .map(|port| statement.attach(s, end, side, port))
            .transpose()?;
        if to == end.node {
            // The declaration and this reference can quote the same name
            // differently. A field-only move must not respell its node.
            return Ok(next.unwrap_or_else(|| s.to_owned()));
        }
        if next.is_none() {
            let (field, compass) = attachment(&g.nodes[end.node], current);
            suffix(target, field, compass)?;
        }
        let id = end.span.start..end.span.start + end.name_len;
        let mut changes = vec![(id, target.id.clone())];
        if self.keep(statement.scope, end.node, &end.span, 1) {
            let at = statement.chain[0].start;
            changes.push((at..at, format!("{}; ", g.nodes[end.node].id)));
        }
        Ok(patches(next.as_deref().unwrap_or(s), changes))
    }

    pub(super) fn reverse(&self, s: &str, g: &Graph, i: usize) -> Draft {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        if !g.directed || self.editable_ends(s, i) != [true; 2] {
            return Err("Only individual, directed links without cluster ends can be reversed.");
        }
        let [a, b] = &segment.ends;
        self.check_pair(g, Some(i), [b.node, a.node])?;
        // A suffix moves as authored. Where a default or an explicit
        // attribute would override it, only override this edge's attributes.
        let keys = ["tailport", "headport"];
        let spans = keys.map(|key| statement.attrs.other.get(key).cloned());
        let mut updates = vec![];
        for (side, end) in [b, a].into_iter().enumerate() {
            let expected = statement.port(s, end, 1 - side);
            if statement.port(s, end, side) != expected {
                updates.push((&spans[side], keys[side], checked_port(expected)?));
            }
        }
        let next = statement
            .attrs
            .props
            .update(s, &updates)
            .ok_or("Check the port attributes.")?;
        Ok(swap(&next, [a.span.clone(), b.span.clone()]))
    }
}

// A missing field cannot be silently discarded. A record drop also gives
// direct access to its fields without guessing their positions from text.
impl Editor {
    pub(super) fn reconnect(&self, g: &mut Graph, ui: &mut Ui, s: &str) -> Option<Gesture> {
        let change @ (i, side, to) = g.native.changed.take()?;
        if g.board.selected != Some(Pick::Link(i)) || g.board.moving {
            return None;
        }
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        let end = &segment.ends[side];
        let (field, _) = attachment(&g.nodes[end.node], statement.port(s, end, side));
        let target = &g.nodes[to.node];
        if statement.chain.len() != 2
            || field.is_empty() && !target.members.iter().any(|m| !m.key.is_empty())
        {
            return Some(Gesture::Reconnect(i, side, to));
        }
        let anchor = Rect::from_center_size(g.native.drop_at?, Vec2::splat(4.));
        let mut open = true;
        let choice = drawing::edit_popup(ui, anchor, &mut open)
            .show(|ui| choose_port(ui, target, to, field, side))
            .and_then(|r| r.inner);
        if open && choice.is_none() {
            g.native.changed = Some(change);
        }
        Some(Gesture::Reconnect(i, side, choice?))
    }

    pub(super) fn drop_port(&self, s: &str, g: &Graph, i: usize, side: usize, to: Port) -> Draft {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        let end = &segment.ends[side];
        let (_, compass) = attachment(&g.nodes[end.node], statement.port(s, end, side));
        let key = self.field_key(g, to)?;
        let replacement = (statement.chain.len() == 2 || to.row.is_some())
            .then(|| suffix(&g.nodes[to.node], key, compass))
            .transpose()?;
        self.rewire(s, g, i, side, to.node, replacement.as_deref())
    }
}

fn choose_port(ui: &mut Ui, n: &Node, to: Port, previous: &str, side: usize) -> Option<Port> {
    ui.set_width(214.);
    ui.strong(format!("{} {}", ["From", "To"][side], short(&n.name, 22)));
    if !previous.is_empty() && !named(n, previous) {
        ui.small(format!("No port named {}", short(previous, 18)));
    }
    ui.separator();
    let mut choice = None;
    if ui
        .selectable_label(previous.is_empty(), "Whole node")
        .clicked()
    {
        choice = Some(to);
    }
    egui::ScrollArea::vertical()
        .max_height(190.)
        .show(ui, |ui| {
            for (index, field) in n
                .members
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.key.is_empty())
            {
                let label = format!("{}   {}", short(&field.name, 16), short(&field.key, 10));
                if ui
                    .selectable_label(field.key == previous, label)
                    .on_hover_text(&field.key)
                    .clicked()
                {
                    choice = Some(Port {
                        row: Some(index),
                        ..to
                    });
                }
            }
        });
    if ui
        .add(ButtonRole::Secondary.for_ui(ui, "Cancel").compact())
        .clicked()
    {
        ui.close();
    }
    choice
}
