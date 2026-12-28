//! Keep named coordinates as references. A gesture replaces the interior
//! of one pair of parentheses and keeps all other TeX tokens as written.
use super::*;
use clip_ui::vectors::svg::Trace;
use drawing::plane::Plane;

const ANCHORS: [[(&str, &str); 3]; 3] = [
    [("north west", "↖"), ("north", "↑"), ("north east", "↗")],
    [("west", "←"), ("center", "•"), ("east", "→")],
    [("south west", "↙"), ("south", "↓"), ("south east", "↘")],
];

pub(super) struct Landing {
    pub index: usize,
    pub anchor: &'static str,
    pub point: Pos2,
    pub rect: Rect,
}

impl Landing {
    fn new(index: usize, rect: Rect, p: Pos2) -> Self {
        let region = |n: f32| {
            if n < 0.23 {
                0
            } else if n > 0.77 {
                2
            } else {
                1
            }
        };
        let t = (p - rect.min) / rect.size();
        let (x, y) = (region(t.x), region(t.y));
        let anchor = if (x, y) == (1, 1) {
            ""
        } else {
            ANCHORS[y][x].0
        };
        Self {
            index,
            anchor,
            point: rect.lerp_inside(vec2(x as f32, y as f32) * 0.5),
            rect,
        }
    }
}

impl Item {
    fn endpoints(&self) -> Option<&[source::Reference; 2]> {
        let route = self.route.as_ref()?;
        let refs: &[source::Reference; 2] = self.refs.as_slice().try_into().ok()?;
        (self.kind == Command::Connect
            && self.pick.is_some()
            && self.mapping.is_some()
            && refs[0].span.end <= route.start
            && route.end <= refs[1].span.start)
            .then_some(refs)
    }
}

impl Picture {
    pub(super) fn grips(&self, plane: &Plane<'_>, index: usize) -> Option<[Pos2; 2]> {
        let refs = self.items[index].endpoints()?;
        let from = self.items[..index]
            .iter()
            .position(|i| i.name() == Some(&refs[0].name))?;
        let start = plane.item_rect(from)?.center();
        let paths = plane
            .parts
            .iter()
            .filter(|p| p.index == index)
            .filter_map(|p| p.trace);
        Trace::connection_handles(paths, |p| plane.map * p, Some(start))
    }

    pub(super) fn landing(
        &self,
        plane: &Plane<'_>,
        link: usize,
        slot: usize,
        pt: Pos2,
    ) -> Option<Landing> {
        let refs = self.items[link].endpoints()?;
        // A routed line may be the topmost painted part at the point of
        // contact. Resolve the named node beneath it, never the line.
        let mut hit = None;
        for part in &plane.parts {
            if part.index >= link {
                continue;
            }
            let node = &self.items[part.index];
            if node.kind != Command::Node
                || node.name().is_none_or(|name| name == refs[1 - slot].name)
            {
                continue;
            }
            let rect = plane.map.transform_rect(part.rect);
            if rect.expand(6.).contains(pt) {
                hit = Some(part.index);
            }
        }
        let i = hit?;
        Some(Landing::new(i, plane.item_rect(i)?, pt))
    }

    pub(super) fn attach(
        &self,
        s: &str,
        link: usize,
        slot: usize,
        node: usize,
        anchor: Option<&str>,
    ) -> Option<String> {
        let refs = self.items.get(link)?.endpoints()?;
        let chosen = refs.get(slot)?;
        let node = self.items.get(..link)?.get(node)?;
        let name = node.name()?;
        if name == refs[1 - slot].name {
            return None;
        }
        let span = trimmed(s, chosen.span.clone());
        let mut dest = name.to_owned();
        match anchor {
            None => dest.push_str(&s[span.start + chosen.name.len()..span.end]),
            Some("") => {}
            Some(key)
                if node.kind == Command::Node && ANCHORS.iter().flatten().any(|a| a.0 == key) =>
            {
                dest.push('.');
                dest.push_str(key);
            }
            _ => return None,
        }
        (s[span.clone()] != dest).then(|| replace(s, span, &dest))
    }

    pub(super) fn endpoints_ui(&self, ui: &mut Ui, s: &str, index: usize) -> Option<String> {
        let item = &self.items[index];
        let Some(refs) = item.endpoints() else {
            ui.weak("Use Source for computed endpoints.");
            return None;
        };
        let (a, b) = item.options.arrow(s).endpoints(0, 1);
        let mut edit = None;
        for (slot, title) in [(a, "From"), (b, "To")] {
            let reference = &refs[slot];
            let anchor = s[reference.span.clone()]
                .trim()
                .split_once('.')
                .map_or("", |(_, key)| key);
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([40., 23.], egui::Label::new(title));
                egui::ComboBox::from_id_salt(("target", index, slot))
                    .selected_text(short(&reference.name, 15))
                    .width(112.)
                    .show_ui(ui, |ui| {
                        for (i, node) in self.items[..index].iter().enumerate() {
                            let Some(name) = node.name() else { continue };
                            let enabled = name != refs[1 - slot].name;
                            if ui
                                .add_enabled_ui(enabled, |ui| {
                                    ui.selectable_label(reference.name == name, name)
                                })
                                .inner
                                .clicked()
                            {
                                let reset = (node.kind == Command::Coordinate).then_some("");
                                edit = self.attach(s, index, slot, i, reset);
                            }
                        }
                    });
                if let Some(node) = self.items[..index]
                    .iter()
                    .position(|n| n.name() == Some(&reference.name))
                    && self.items[node].kind == Command::Node
                    && let Some(choice) = anchor_picker(ui, slot, anchor)
                {
                    edit = self.attach(s, index, slot, node, Some(choice));
                }
            });
        }
        edit
    }
}

fn anchor_picker(ui: &mut Ui, slot: usize, anchor: &str) -> Option<&'static str> {
    let mut chosen = None;
    let label = if anchor.is_empty() { "Auto" } else { anchor };
    egui::ComboBox::from_id_salt(("anchor", slot))
        .width(91.)
        .height(195.)
        .selected_text(short(label, 12))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(anchor.is_empty(), "Auto")
                .on_hover_text("Meet the node border along the current route")
                .clicked()
            {
                chosen = Some("");
            }
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            for row in ANCHORS {
                ui.horizontal(|ui| {
                    for (name, icon) in row {
                        if ui
                            .add_sized([27., 24.], egui::Button::selectable(name == anchor, icon))
                            .on_hover_text(name)
                            .clicked()
                        {
                            chosen = Some(name);
                        }
                    }
                });
            }
            if chosen.is_some() {
                ui.close();
            }
        })
        .response
        .on_hover_text("Choose the connection point on this node");
    chosen
}
