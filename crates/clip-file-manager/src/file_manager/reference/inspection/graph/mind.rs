//! XMind sheets share the inspector's graph, including cross-topic links.
use super::{Align2, FontId, Graph, Rect, Report, Ui, Vec2, View, WorkbenchColors, vec2};
use egui::{Painter, emath::TSTransform};

// Leave room for the curved links between consecutive columns.
const COLUMN_SCALE: f32 = 1.22;
pub(super) const NODE_SIZE: Vec2 = Vec2::new(166., 44.);

/// Topics have preorder indices. Place the leaves in reading order and
/// center each visible parent between its outermost children. Relationships
/// never affect placement and folding a branch closes the gap it occupied.
pub(super) fn arrange(g: &Graph, positions: &mut [Option<Vec2>]) {
    let mut spans = vec![None; positions.len()];
    let mut leaf = 0.;
    for (i, point) in positions.iter_mut().enumerate().rev() {
        let Some(p) = point else { continue };
        p.x *= COLUMN_SCALE;
        p.y = if let Some((first, last)) = spans[i] {
            (first + last) * 0.5
        } else {
            leaf -= 58.;
            leaf
        };
        if let Some(parent) = g.nodes[i].parent {
            let range = spans[parent].get_or_insert((p.y, p.y));
            range.0 = p.y;
        }
    }
}

pub(super) fn hover_transform(rect: Rect, bounds: Rect, pointer: Vec2) -> Option<TSTransform> {
    if !bounds.is_finite() || !rect.is_positive() {
        return None;
    }
    let bounds = bounds.expand(10.);
    let scale = (rect.size() / bounds.size()).min_elem().clamp(1., 1.5);
    let overflow = (bounds.size() * scale - rect.size()).max(Vec2::ZERO);
    let focus = (pointer * 1.2 - Vec2::splat(0.1)).clamp(Vec2::ZERO, Vec2::splat(1.));
    let center = rect.center() + overflow * (Vec2::splat(0.5) - focus);
    Some(TSTransform::new(
        center.to_vec2() - bounds.center().to_vec2() * scale,
        scale,
    ))
}

pub(super) fn label(
    p: &Painter,
    r: Rect,
    name: &str,
    selected: bool,
    folded: bool,
    c: WorkbenchColors,
) {
    if r.height() < 12. {
        return;
    }
    let color = if selected { c.canvas } else { c.text_primary };
    let prefix = if folded { "▸ " } else { "" };
    let mut job = egui::text::LayoutJob::simple(
        format!("{prefix}{name}"),
        FontId::proportional((r.height() * 0.34).clamp(9., 17.)),
        color,
        (r.width() - 10.).max(1.),
    );
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job.halign = egui::Align::Center;
    let text = p.layout_job(job);
    p.with_clip_rect(r)
        .galley(r.center() - text.rect.center().to_vec2(), text, color);
}

pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, g: &Graph, c: WorkbenchColors) {
    let count = g.sheets.len();
    if count == 0 {
        return;
    }
    let columns = count.min((rect.width() / 242.).floor().clamp(1., 4.) as usize);
    let width = rect.width() / columns as f32;
    let pointer = crate::file_manager::ui::preview_hovered(ui, rect)
        .then(|| ui.ctx().pointer_hover_pos())
        .flatten();
    for i in 0..columns {
        let cell = Rect::from_min_size(
            rect.min + vec2(width * i as f32, 0.),
            vec2(width, rect.height()),
        );
        let start = i * count / columns;
        let end = (i + 1) * count / columns;
        let local = pointer
            .filter(|p| {
                ((p.x - rect.left()) / width)
                    .floor()
                    .min(columns as f32 - 1.)
                    == i as f32
            })
            .map(|p| (p - cell.min) / cell.size());
        let (index, focus) = sheet_focus(start, end, local);
        let Some(sheet) = Sheet::new(g, index) else {
            clip_ui::ui_ext::fitted_line(
                Align2::CENTER_CENTER,
                &ui.painter_at(cell),
                cell,
                &format!("{} · No topics", g.sheets[index]),
                13.,
                c.text_muted,
            );
            continue;
        };
        sheet.paint(ui, cell.shrink2(vec2(3., 0.)), doc, g, c);
        if let Some(focus) = focus {
            ui.painter()
                .rect_stroke(cell, 3., (1., c.accent), egui::StrokeKind::Inside);
            sheet.hover(ui, cell, focus, doc, g, c);
        }
    }
}

/// Wide workbooks share a cell. Its horizontal range scrubs the sheets
/// while each sheet still gets its own local coordinates for panning.
fn sheet_focus(start: usize, end: usize, pointer: Option<Vec2>) -> (usize, Option<Vec2>) {
    let Some(p) = pointer else {
        return (start, None);
    };
    let x = p.x * (end - start) as f32;
    let offset = (x.floor() as usize).min(end - start - 1);
    (start + offset, Some(vec2(x - offset as f32, p.y)))
}

struct Sheet {
    index: usize,
    first: usize,
    topics: usize,
}

impl Sheet {
    fn new(g: &Graph, index: usize) -> Option<Self> {
        let first = g.nodes.partition_point(|n| n.sheet < index);
        let topics = g.nodes[first..].partition_point(|n| n.sheet == index);
        (topics > 0).then_some(Self {
            index,
            first,
            topics,
        })
    }

    fn view(&self, hover: Option<Vec2>) -> View {
        View {
            sheet: self.index,
            last: Some(self.first),
            hover,
            ..View::default()
        }
    }

    fn paint(&self, ui: &Ui, cell: Rect, doc: &Report, g: &Graph, c: WorkbenchColors) {
        let (miniature, info) = cell.split_left_right_at_fraction(0.52);
        self.view(None).draw(ui, miniature, doc, g, c, None);
        let p = ui.painter_at(info);
        let line = |dy: f32, text: &str, color| {
            let top = info.left_center() + vec2(8., dy - 9.);
            let row = Rect::from_min_size(top, vec2((info.width() - 13.).max(1.), 18.));
            clip_ui::ui_ext::fitted_line(Align2::LEFT_CENTER, &p, row, text, 13., color);
        };
        line(-18., &g.sheets[self.index], c.link);
        line(0., &doc.rows[self.first].name, c.text_primary);
        line(
            18.,
            &format!(
                "{} {} · {} / {}",
                self.topics,
                if self.topics == 1 { "topic" } else { "topics" },
                self.index + 1,
                g.sheets.len()
            ),
            c.text_secondary,
        );
    }

    fn hover(&self, ui: &Ui, cell: Rect, focus: Vec2, doc: &Report, g: &Graph, c: WorkbenchColors) {
        let screen = ui.ctx().content_rect();
        let room = (cell.top() - screen.top()).max(screen.bottom() - cell.bottom());
        let available = vec2(screen.width() - 40., room - 70.).max(Vec2::splat(32.));
        let max_x = g.nodes[self.first..self.first + self.topics]
            .iter()
            .map(|node| node.pos[0])
            .fold(0., f32::max);
        let size = vec2(
            (max_x * COLUMN_SCALE + NODE_SIZE.x + 20.) * 1.28,
            56. + 36. * self.topics as f32,
        )
        .clamp(vec2(340., 150.), vec2(960., 560.))
        .min(available);
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique("xmind-strip-sheet"),
            egui::PopupAnchor::ParentRect(cell),
        )
        .show(|ui| {
            ui.set_width(size.x);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{}   ·   {}/{}",
                        g.sheets[self.index],
                        self.index + 1,
                        g.sheets.len()
                    ))
                    .strong(),
                )
                .truncate(),
            );
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            self.view(Some(focus)).draw(ui, rect, doc, g, c, None);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_file_formats::inspection::graph::Node;

    #[test]
    fn branch_centers_follow_visible_children_and_skip_other_sheets() {
        let mut g = Graph::default();
        for (i, parent) in [None, Some(0), Some(1), Some(1), Some(0), None]
            .into_iter()
            .enumerate()
        {
            g.nodes.push(Node {
                parent,
                sheet: if i == 5 { 2 } else { 0 },
                pos: [190. * i as f32, 0.],
                scene: None,
                size: None,
                ports: [0; 2],
                target: None,
            });
        }
        assert!(Sheet::new(&g, 1).is_none());
        assert_eq!(Sheet::new(&g, 2).unwrap().first, 5);
        let mut view = Sheet::new(&g, 0).unwrap().view(None);
        let mut layout = view.layout(&g);
        arrange(&g, &mut layout);
        let y = |i: usize| layout[i].unwrap().y;
        assert_eq!(y(1), (y(2) + y(3)) * 0.5);
        assert_eq!(y(0), (y(1) + y(4)) * 0.5);
        assert!(y(3) + NODE_SIZE.y < y(4));
        assert!(layout[5].is_none());
        view.folded.insert(1);
        let mut folded = view.layout(&g);
        arrange(&g, &mut folded);
        assert!(folded[2].is_none() && folded[3].is_none());
        assert!(folded[1].unwrap().y > y(1));
    }

    #[test]
    fn every_sheet_is_reachable_and_large_maps_pan_to_both_edges() {
        for i in 0..=12 {
            let (sheet, _) = sheet_focus(4, 16, Some(vec2(i as f32 / 12., 0.)));
            assert_eq!(sheet, (4 + i).min(15));
        }
        let rect = Rect::from_min_size(egui::pos2(10., 40.), vec2(400., 300.));
        let bounds = Rect::from_min_size(egui::pos2(-800., -1600.), vec2(1800., 2000.));
        for t in [0., 1.] {
            let pointer = Vec2::splat(t);
            let ts = hover_transform(rect, bounds, pointer).unwrap();
            assert!(rect.contains(ts * bounds.lerp_inside(pointer)));
            assert!(ts.scaling >= 1.);
        }
    }
}
