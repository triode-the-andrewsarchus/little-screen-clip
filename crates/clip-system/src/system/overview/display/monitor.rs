//! Compare advertised mode names. One EDID timing or repeated sysfs names
//! cannot identify the active mode, supported refresh set or desktop layout.
use super::*;
use crate::system::strip::line;
use egui::{Align2, FontId, Sense, StrokeKind};
use std::collections::BTreeMap;

pub(in crate::system::overview) fn screen(
    ui: &Ui,
    rect: Rect,
    c: WorkbenchColors,
    state: &str,
    size: Option<(u8, u8)>,
) -> egui::Color32 {
    let ink = match state {
        "connected" => c.accent,
        "disconnected" => c.text_secondary,
        _ => c.warning,
    };
    let (body, stand) = rect.split_top_bottom_at_fraction(0.8);
    let (width, height) = size.unwrap_or((16, 9));
    let aspect = f32::from(width) / f32::from(height);
    let h = body.height().min(body.width() / aspect);
    let panel = Rect::from_center_size(body.center(), vec2(h * aspect, h));
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let stroke = (1.6, ink);
    if state == "connected" {
        p.rect_filled(panel, 3.0, ink.gamma_multiply(0.11));
    }
    p.rect_stroke(panel, 3.0, stroke, StrokeKind::Inside);
    let foot = stand.bottom() - 1.0;
    p.vline(stand.center().x, panel.bottom()..=foot, stroke);
    p.hline(panel.x_range().shrink(panel.width() * 0.32), foot, stroke);
    if size.is_some() && panel.width() >= 74.0 && panel.height() >= 42.0 {
        let diagonal = f32::from(width).hypot(f32::from(height)) / 2.54;
        let inside = panel.shrink(6.0);
        let end = inside.size() * 0.18;
        p.line_segment(
            [
                inside.left_bottom(),
                inside.left_bottom() + vec2(end.x, -end.y),
            ],
            stroke,
        );
        p.line_segment(
            [inside.right_top(), inside.right_top() - vec2(end.x, -end.y)],
            stroke,
        );
        p.text(
            panel.center(),
            Align2::CENTER_CENTER,
            format!("≈{diagonal:.1} in"),
            FontId::proportional(if panel.width() >= 106.0 { 17.0 } else { 13.0 }),
            c.text_primary,
        );
    }
    ink
}

fn lengths(value: &str, split: char) -> Option<(u16, u16)> {
    let (w, h) = value.split_once(split)?;
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

struct Modes<'a> {
    entries: usize,
    names: Vec<(&'a str, usize)>,
}

impl<'a> Modes<'a> {
    fn from_source(raw: &'a str) -> Self {
        let mut counts = BTreeMap::new();
        let mut entries = 0;
        for name in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
            entries += 1;
            *counts.entry(name).or_default() += 1;
        }
        let mut names: Vec<_> = counts.into_iter().collect();
        names.sort_by_cached_key(|(name, _)| std::cmp::Reverse(lengths(name, 'x')));
        Self { entries, names }
    }

    fn draw(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Advertised mode names");
            ui.weak(format!(
                "{} distinct · {} entries",
                self.names.len(),
                self.entries
            ));
            if ui.link("View raw list").clicked() {
                focus.query = "Advertised mode names".into();
            }
        });
        let columns = ((ui.available_width() / 148.0) as usize).clamp(1, 5);
        let (width, height) = self
            .names
            .iter()
            .filter_map(|(name, _)| lengths(name, 'x'))
            .fold((1, 1), |(w, h), (x, y)| (w.max(x), h.max(y)));
        let scale = (35.0 / f32::from(width)).min(22.0 / f32::from(height));
        for row in self.names.chunks(columns).take(5) {
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::hover());
            let span = area.width() / columns as f32;
            for (index, &(name, count)) in row.iter().enumerate() {
                let left = area.min + vec2(span * index as f32, 0.0);
                let cell = Rect::from_min_size(left, vec2(span, area.height()));
                let (pic, label) = cell.split_left_right_at_x(left.x + 43.0);
                if let Some((w, h)) = lengths(name, 'x') {
                    let bounds = Rect::from_center_size(
                        pic.center(),
                        vec2(f32::from(w), f32::from(h)) * scale,
                    );
                    let p = ui.painter();
                    p.rect_filled(bounds, 1.0, c.accent.gamma_multiply(0.18));
                    p.rect_stroke(bounds, 1.0, (1.0, c.accent), StrokeKind::Inside);
                }
                let (label, repeats) = label.split_left_right_at_x(cell.right() - 30.0);
                line(ui, label, name, 14.0, c.text_primary);
                if count > 1 {
                    line(ui, repeats, &format!("×{count}"), 13.0, c.text_secondary);
                }
            }
        }
        if self.names.len() > columns * 5 {
            ui.weak(format!(
                "{} more names in Fields",
                self.names.len() - columns * 5
            ));
        }
        ui.weak("Rectangles compare pixel dimensions. Counts group repeated names. Active settings were not queried.");
    }
}

#[test]
fn duplicate_mode_names_are_counted_without_inventing_refresh_rates() {
    let modes = Modes::from_source("1920x1080\n720x480i\n\n3840x2160\n1920x1080\n");
    assert_eq!(modes.entries, 4);
    assert_eq!(
        modes.names,
        [("3840x2160", 1), ("1920x1080", 2), ("720x480i", 1)]
    );
    for name in ["720x480i", "0x27", "480x0", "1x2x3", "400000x22"] {
        assert_eq!(lengths(name, 'x'), None);
    }
}

impl<'a> Port<'a> {
    pub(super) fn size(&self) -> Option<(u8, u8)> {
        let (width, height) = lengths(
            self.identity("EDID physical size")?.strip_suffix(" cm")?,
            '×',
        )?;
        Some((width.try_into().ok()?, height.try_into().ok()?))
    }

    pub(super) fn diagram(
        &self,
        ui: &mut Ui,
        c: WorkbenchColors,
        bounds: egui::Vec2,
    ) -> egui::Color32 {
        let (area, response) = ui.allocate_exact_size(bounds, Sense::hover());
        let size = self.size();
        if let Some((width, height)) = size {
            response.on_hover_text(format!(
                "Estimated diagonal from EDID dimensions · {width}×{height} cm"
            ));
        }
        screen(ui, area, c, self.status, size)
    }

    pub(super) fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        let mut items = vec![("Encoder", self.encoder.to_string())];
        if let Some(timing) = self.identity(TIMING) {
            items.push(("Advertised EDID timing", timing.to_owned()));
        }
        if let Some(size) = self.identity("EDID physical size") {
            items.push(("Physical size", size.to_owned()));
        }
        if let Some(modes) = self.modes {
            items.push((
                "Mode names",
                format!("{} distinct", Modes::from_source(modes).names.len()),
            ));
        }
        cells(ui, rect, c, items.len(), |ui, cell, i| {
            let area = if i == 0 { self.icon(ui, cell, c) } else { cell };
            pair(ui, area, c, items[i].0, &items[i].1);
        });
    }

    pub(super) fn details(
        &self,
        ui: &mut Ui,
        view: &View<'a>,
        c: WorkbenchColors,
        focus: &mut Focus,
    ) {
        visual::panel(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(name) = self.identity("Monitor name") {
                    ui.heading(name);
                    ui.label(self.name);
                } else {
                    ui.heading(self.name);
                }
                if let Some(card) = self.path.parent() {
                    focus.link(ui, view.doc, card, leaf(card));
                }
                if !self.edid.is_empty() && ui.link("EDID details").clicked() {
                    focus.query = "edid".into();
                }
            });
            if ui.available_width() >= 405.0 {
                ui.horizontal_top(|ui| {
                    self.diagram(ui, c, vec2(162.0, 108.0));
                    ui.vertical(|ui| self.description(ui, c));
                });
            } else {
                self.description(ui, c);
            }
            let mut metrics = vec![
                ("Connection status", self.status, "Connection status"),
                ("Encoder association", self.encoder, "Encoder association"),
            ];
            if let Some(dpms) = self.dpms {
                metrics.push(("Reported DPMS", dpms, "Reported DPMS"));
            }
            visual::metrics(ui, c, focus, &metrics);
            ui.weak("Connection reports monitor detection. Enabled means an encoder is assigned.");
        });
        if self.status != "connected" {
            return;
        }
        ui.add_space(6.0);
        visual::panel(ui, c, |ui| match self.modes {
            Some("") => {
                ui.label("No mode names advertised.");
            }
            Some(modes) => Modes::from_source(modes).draw(ui, c, focus),
            None => {
                ui.label("Advertised mode names unavailable.");
            }
        });
    }

    fn description(&self, ui: &mut Ui, c: WorkbenchColors) {
        if self.status != "connected" {
            ui.strong(if self.status == "disconnected" {
                "No monitor detected"
            } else {
                "Monitor presence unconfirmed"
            });
            ui.weak("Monitor identity and timings are shown only for a connected port.");
            return;
        }
        let id = [
            ("Maker", "EDID manufacturer"),
            ("Product", "EDID product"),
            ("Year", "EDID manufacture/model year"),
        ]
        .into_iter()
        .filter_map(|(caption, label)| Some(format!("{caption} {}", self.identity(label)?)))
        .collect::<Vec<_>>();
        if id.is_empty() {
            let problem = self
                .edid
                .iter()
                .find(|f| f.label == "EDID identity")
                .map(|f| f.outcome.to_string())
                .unwrap_or_else(|| "Unavailable".into());
            ui.colored_label(c.text_secondary, format!("Monitor identity · {problem}"));
            return;
        }
        ui.label(id.join(" · "));
        if let Some(size) = self.identity("EDID physical size") {
            ui.label(format!("Physical size · {size}"));
        }
        for fact in self
            .edid
            .iter()
            .filter(|f| f.label == TIMING && f.outcome == Outcome::Observed)
        {
            ui.colored_label(c.text_secondary, "Advertised EDID timing");
            ui.strong(fact.display_value());
        }
    }
}
