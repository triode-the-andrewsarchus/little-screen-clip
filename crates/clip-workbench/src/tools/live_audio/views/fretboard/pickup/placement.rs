//! Distances from the middle saddle, positive toward the nut.
use super::*;

impl Rig {
    pub(super) fn spacing(&self, layout: Layout) -> f32 {
        self.spacing_mm
            .unwrap_or(if layout.bass { 18. } else { 10.5 })
    }
}

impl Site {
    fn course(self) -> usize {
        self.wire / self.layout.partners()
    }
    fn across(self) -> f32 {
        self.course() as f32 / (self.layout.courses() - 1) as f32 - 0.5
    }
    fn saddle(self) -> f32 {
        self.across() * self.fan
    }
    fn lateral(self, spacing: f32) -> f32 {
        let k = self.layout.partners();
        let within = (self.wire % k) as f32 - 0.5 * (k - 1) as f32;
        self.across() * (self.layout.courses() - 1) as f32 * spacing + within * 2.3
    }
}

impl Pickup {
    fn axis(&self, site: Site, spacing: f32) -> f32 {
        let side = if site.course() * 2 < site.layout.courses() {
            0.5
        } else {
            -0.5
        };
        let offset = if self.kind == 4 {
            self.split_mm * side
        } else {
            0.
        };
        self.distance + offset - site.lateral(spacing) * self.angle.to_radians().tan()
    }

    pub(super) fn at(&self, site: Site, spacing: f32) -> f32 {
        self.axis(site, spacing) - site.saddle()
    }

    fn drag_end(&mut self, span: f32, treble: bool, delta: f32) {
        let sign = if treble { -1. } else { 1. };
        let slope = self.angle.to_radians().tan();
        let next = (slope + sign * delta / span)
            .atan()
            .to_degrees()
            .clamp(-30., 30.);
        self.distance =
            (self.distance + sign * (next.to_radians().tan() - slope) * span * 0.5).clamp(5., 320.);
        self.angle = next;
    }

    pub(super) fn plan(&mut self, ui: &mut Ui, site: Site, spacing: f32, color: Color32) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 155.), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 5., plot_bg(ui));
        let end = site.layout.count - 1;
        let first = Site { wire: 0, ..site };
        let span = first.lateral(spacing).abs() * 2.;
        let scale = (rect.height() - 40.) / span;
        let center = rect.center();
        let y = |s: Site| center.y - s.lateral(spacing) * scale;
        let points: Vec<_> = (0..=end)
            .map(|wire| {
                let s = Site { wire, ..site };
                pos2(
                    center.x - (self.axis(s, spacing) - self.distance) * scale,
                    y(s),
                )
            })
            .collect();
        let point = |s: Site| points[s.wire];
        let ink = ui.visuals().text_color();
        let label = FontId::proportional(13.);
        let mut previous = None;
        for wire in 0..=end {
            let s = Site { wire, ..site };
            let at = point(s);
            let tint = if wire == site.wire {
                trace_color(ui, BLUE)
            } else {
                ui.visuals().weak_text_color()
            };
            let d = self.at(s, spacing);
            let saddle = at.x + d * scale;
            p.hline(
                rect.left() + 36. ..=saddle.min(rect.right() - 86.),
                at.y,
                (1., tint),
            );
            if saddle < rect.right() - 86. {
                p.vline(saddle, at.y - 3. ..=at.y + 3., (3., ink));
            }
            if wire.is_multiple_of(site.layout.partners()) {
                let mid =
                    y(Site { wire, ..s }) - 1.15 * (site.layout.partners() - 1) as f32 * scale;
                let side = if wire == 0 {
                    "Bass".into()
                } else if s.course() + 1 == site.layout.courses() {
                    "Treble".into()
                } else {
                    (site.layout.courses() - s.course()).to_string()
                };
                p.text(
                    pos2(rect.left() + 3., mid),
                    Align2::LEFT_CENTER,
                    side,
                    label.clone(),
                    ink,
                );
                let dist = self.at(
                    Site {
                        wire: wire + site.layout.partners() / 2,
                        ..site
                    },
                    spacing,
                );
                p.text(
                    pos2(rect.right() - 6., mid),
                    Align2::RIGHT_CENTER,
                    format!("{dist:.1} mm"),
                    label.clone(),
                    if dist < 0. {
                        ui.visuals().warn_fg_color
                    } else {
                        ink
                    },
                );
            }
            if let Some(last) = previous
                && !(self.kind == 4
                    && wire == site.layout.courses().div_ceil(2) * site.layout.partners())
            {
                p.line_segment([last, at], (15., color.gamma_multiply(0.65)));
            }
            previous = Some(at);
        }
        for wire in 0..=end {
            let at = point(Site { wire, ..site });
            p.circle_filled(at, 3., Color32::BLACK);
        }
        for wire in [0, end] {
            let at = point(Site { wire, ..site });
            p.circle_filled(at, 8., color);
            p.circle_stroke(at, 5., (1.5, Color32::BLACK));
            let r = ui
                .interact(
                    Rect::from_center_size(at, vec2(24., 24.)),
                    ui.scope_id().with(("angle", wire)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag this end to set the angle and center distance");
            if r.dragged() {
                self.drag_end(span, wire == end, -r.drag_delta().x / scale);
                break;
            }
        }
    }
}

#[test]
fn drag_fixes_opposite_end_and_accounts_for_bridge_and_stagger() {
    let bass = Site {
        layout: Layout {
            bass: true,
            count: 4,
        },
        wire: 0,
        fan: 12.,
    };
    let treble = Site { wire: 3, ..bass };
    let mut p = Pickup::new(4, 75., 1.);
    assert_eq!(p.at(bass, 18.), 91.);
    assert_eq!(p.at(treble, 18.), 59.);
    p.drag_end(54., true, -10.);
    assert!((p.at(bass, 18.) - 91.).abs() < 1e-4);
    assert!((p.at(treble, 18.) - 49.).abs() < 1e-4);
    p.drag_end(54., false, 90.);
    assert_eq!(p.angle, 30.);
    p.split_mm = -20.;
    assert!(p.at(treble, 18.) > 49.);
}
