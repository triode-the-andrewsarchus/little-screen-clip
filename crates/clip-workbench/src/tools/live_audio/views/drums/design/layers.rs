//! Pattern arrays stay procedural. Moving a single opening suppresses
//! just that array member and creates one independently editable cut.
use super::*;
use mw::{Layout, Pattern};

impl Editor {
    pub(super) fn layers(&mut self, ui: &mut Ui, face: &Face, sheet: &Sheet) {
        if face.patterns.is_empty() {
            ui.weak("Add an array or use Punch for individual openings.");
            return;
        }
        let mut counts = vec![0; face.patterns.len()];
        for hole in &sheet.cuts {
            if let Origin::Array(i, _) = hole.origin {
                counts[i] += 1;
            }
        }
        egui::ScrollArea::vertical()
            .max_height(142.)
            .id_salt("patterns")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, layer) in face.patterns.iter().enumerate() {
                    let highlighted = matches!(self.focus,Selection::Layer(j) if i==j);
                    let name = match layer.layout {
                        Layout::Ring => "Ring",
                        Layout::Rosette => "Rosette",
                        Layout::Spiral => "Spiral",
                    };
                    let number = counts[i];
                    let w = 2. * layer.tool.width * sheet.radius_mm;
                    let caption = format!("{}   {name}   ·   {number} × {w:.1} mm", i + 1);
                    let r = ui.add_sized(
                        [ui.available_width(), 26.],
                        egui::Button::selectable(highlighted, caption),
                    );
                    if r.clicked() {
                        self.choose(Tool::Move);
                        self.focus = Selection::Layer(i);
                    }
                }
            });
    }

    pub(super) fn add_layer(&mut self, face: &mut Face, sheet: &Sheet, layout: Layout) {
        let mut layer = match layout {
            Layout::Ring => Pattern::default(),
            Layout::Spiral => Pattern {
                layout,
                turns: 1.75,
                reach: 0.29,
                ..Pattern::ring(27, 0.57, 0.031)
            },
            Layout::Rosette => Pattern {
                layout,
                clusters: 5,
                reach: 0.082,
                ..Pattern::ring(25, 0.72, 0.03)
            },
        };
        // Try progressively smaller tools at several radii. Prefer an
        // entire array that fits over a larger but truncated pattern.
        let mut score = 0;
        let mut best = layer.clone();
        let width = layer.tool.width;
        'search: for size in [1., 0.6, 0.3] {
            layer.tool = mw::Cutter::round(width * size);
            for r in [best.radius, 0.49, 0.84, 0.61, 0.32, 0.9, 0.41, 0.77] {
                layer.radius = r;
                for offset in [0., 0.5] {
                    layer.offset = std::f32::consts::TAU * offset / f32::from(layer.count);
                    let fit = layer
                        .instances()
                        .filter(|(_, c)| sheet.clearance(&c.bore(), None).is_ok())
                        .count();
                    if fit > score {
                        best = layer.clone();
                        score = fit;
                        if fit == layer.count as usize {
                            break 'search;
                        }
                    }
                }
            }
        }
        self.choose(Tool::Move);
        self.focus = Selection::Layer(face.patterns.len());
        face.patterns.push(best);
    }

    pub(super) fn place(
        &mut self,
        ui: &Ui,
        sheet: &Sheet,
        face: &mut Face,
        skip: Option<usize>,
        cut: Cut,
    ) {
        if let Err(why) = sheet.clearance(&cut.bore(), skip) {
            self.warn(ui, why);
            return;
        }
        let old = skip.map(|i| sheet.cuts[i].origin);
        if let Some(origin) = face.replace(old, cut) {
            self.message = None;
            self.focus = Selection::Single(origin);
        } else {
            self.warn(ui, "Remove a hand cut to make room");
        }
    }
}
