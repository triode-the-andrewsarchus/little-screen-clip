//! Stage peaks are measured on the audio thread. The master also supplies RMS.
use super::*;

const CLIP: Color32 = Color32::from_rgb(255, 107, 108);

fn tint(db: f32) -> Color32 {
    if db >= 0. {
        CLIP
    } else if db >= -6. {
        GOLD
    } else {
        AQUA
    }
}

pub(super) fn meter(ui: &mut Ui, peaks: &[f32], rms: Option<&[f32]>) {
    let lead = if peaks.len() == 2 { 27. } else { 14. };
    let compact = ui.spacing().interact_size.y <= 30.;
    let line = if compact {
        14.
    } else if ui.available_width() > 480. {
        23.
    } else {
        19.
    };
    let headroom = if compact { 3. } else { 6. };
    let (rect, hover) = graph(
        ui,
        line * peaks.len() as f32 + if compact { 18. } else { 25. },
    );
    hover.on_hover_text(if rms.is_some() {
        "RMS with peak markers · dBFS"
    } else {
        "Peak level after gain · dBFS"
    });
    let p = ui.painter();
    let range = (rect.left() + lead)..=(rect.right() - 88.).max(rect.left() + lead + 2.);
    let x = |d: f32| egui::lerp(range.clone(), ((d + 60.) / 60.).clamp(0., 1.));
    for (channel, &amp) in peaks.iter().enumerate() {
        let y = rect.top() + headroom + line * (channel as f32 + 0.5);
        if peaks.len() == 2 {
            p.text(
                pos2(rect.left() + 12., y),
                Align2::CENTER_CENTER,
                ["L", "R"][channel],
                FontId::monospace(12.),
                ui.visuals().text_color(),
            );
        }
        let peak = db(amp);
        let value = rms.map_or(peak, |values| db(values[channel]));
        draw_bar(ui, y, line, value, peak, x);
        let reading = if peak > -120. {
            format!("{peak:.1}")
        } else {
            "—".to_owned()
        };
        p.text(
            pos2(rect.right() - 9., y),
            Align2::RIGHT_CENTER,
            format!("{reading} dBFS"),
            FontId::monospace(12.),
            if peak >= -6. {
                trace_color(ui, tint(peak))
            } else {
                ui.visuals().text_color()
            },
        );
    }
    let wide = x(0.) - x(-60.) >= 280.;
    let ticks = if wide {
        &[-60, -48, -36, -24, -18, -12, -6, 0][..]
    } else {
        &[-60, -36, -18, -6, 0][..]
    };
    for &d in ticks {
        let pos = x(d as f32);
        p.text(
            pos2(pos, rect.bottom() - if compact { 7. } else { 9. }),
            Align2::CENTER_CENTER,
            d,
            FontId::monospace(10.5),
            ui.visuals().text_color(),
        );
        p.vline(
            pos,
            rect.top() + 1.0..=rect.top() + headroom,
            (1., ui.visuals().text_color()),
        );
    }
}

fn draw_bar(ui: &Ui, y: f32, line: f32, value: f32, peak: f32, x: impl Fn(f32) -> f32) {
    let p = ui.painter();
    let bar = |a, b| Rect::from_min_max(pos2(x(a), y - line * 0.33), pos2(x(b), y + line * 0.33));
    p.rect_filled(bar(-60., 0.), 2., plot_grid(ui));
    for (lo, hi, color) in [(-60., -6., AQUA), (-6., -1., GOLD), (-1., 0., CLIP)] {
        if value > lo {
            p.rect_filled(bar(lo, value.min(hi)), 0., color);
        }
    }
    if peak > -60. {
        p.vline(
            x(peak),
            bar(-60., 0.).y_range(),
            (
                2.,
                if peak >= 0. {
                    CLIP
                } else {
                    ui.visuals().strong_text_color()
                },
            ),
        );
    }
}

/// A single gain stage. Gain and signal level have different scales. The left
/// scale follows the actual control range, the right is always −60 to 0 dBFS.
pub(super) struct Strip<'a> {
    pub name: &'a str,
    pub gain: &'a mut f32,
    pub peaks: &'a [f32],
    pub rms: Option<&'a [f32]>,
    pub max: f32,
    pub reset: f32,
    pub active: bool,
}
impl<'a> Strip<'a> {
    pub fn new(name: &'a str, gain: &'a mut f32, peaks: &'a [f32]) -> Self {
        Self {
            name,
            gain,
            peaks,
            rms: None,
            max: 24.,
            reset: 0.,
            active: true,
        }
    }
    pub fn show(mut self, ui: &mut Ui, height: f32, color: Color32) {
        let title = ui.label(RichText::new(self.name).size(15.).strong());
        let peak = db(self.peaks.iter().copied().fold(0., f32::max));
        let ink = if peak >= -6. {
            trace_color(ui, tint(peak))
        } else {
            ui.visuals().text_color()
        };
        let text = if peak <= -120. {
            "— dBFS".to_owned()
        } else {
            format!("{peak:.1} dBFS")
        };
        ui.label(RichText::new(text).monospace().size(12.).color(ink))
            .on_hover_ui(|ui| {
                for (i, &v) in self.peaks.iter().enumerate() {
                    let channel = if self.peaks.len() == 2 {
                        ["L", "R"][i]
                    } else {
                        "Mono"
                    };
                    ui.monospace(format!("{channel} peak  {:.1} dBFS", db(v)));
                    if let Some(rms) = self.rms {
                        ui.monospace(format!("{channel} RMS   {:.1} dBFS", db(rms[i])));
                    }
                }
            });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        // Reserve space for both the gain and dBFS scales on dense consoles.
        let width = (r.width() * 0.26)
            .min(r.width() * 0.5 - 24.)
            .clamp(16., 48.);
        let fader = Rect::from_min_size(
            pos2(r.center().x - width - 1., r.top()),
            vec2(width, height),
        );
        let span = r.y_range().shrink(width * 0.24);
        let track = Rect::from_min_max(
            pos2(r.center().x + 5., span.min),
            pos2(r.center().x + width - 1., span.max),
        );
        scale(ui, track, 0., false);
        for (idx, &peak) in self.peaks.iter().enumerate() {
            let w = track.width() / self.peaks.len() as f32;
            let lane = Rect::from_min_size(
                track.min + vec2(w * idx as f32, 0.),
                vec2(w - 1., track.height()),
            );
            lane_meter(
                ui,
                lane,
                db(peak),
                db(self.rms.map_or(peak, |values| values[idx])),
            );
        }
        ui.add_enabled_ui(self.active, |ui| {
            scale(
                ui,
                Rect::from_x_y_ranges(fader.x_range(), span),
                self.max,
                true,
            );
            self.fader(ui, fader, color, title.id);
            ui.add(
                egui::DragValue::new(self.gain)
                    .min_size(number_size(ui, "−88.8 dB"))
                    .range(-60.0..=self.max)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            )
            .accessible_name(format!("{} gain in dB", self.name))
            .on_hover_text("Drag to adjust · Click to type");
        });
    }
    fn fader(&mut self, ui: &mut Ui, r: Rect, color: Color32, label: egui::Id) {
        let builder = egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::top_down(egui::Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().interact_size.y = r.width();
            ui.spacing_mut().slider_width = r.height();
            ui.spacing_mut().slider_rail_height = 5.;
            let rail = ui
                .visuals()
                .panel_fill
                .lerp_to_gamma(ui.visuals().text_color(), 0.24);
            ui.visuals_mut().widgets.inactive.bg_fill = rail;
            let response = ui
                .add(
                    egui::Slider::new(self.gain, -60.0..=self.max)
                        .vertical()
                        .show_value(false)
                        .trailing_fill(false)
                        // A measured mic trim can sit between ticks. Snap only
                        // on interaction, never merely by showing this view.
                        .clamping(egui::SliderClamping::Edits)
                        .step_by(0.1)
                        .smart_aim(false)
                        .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.6 }),
                )
                .labelled_by(label)
                .on_hover_text(format!(
                    "{} · Double-click to reset to {} dB",
                    self.name, self.reset
                ));
            if response.enabled() && clip_ui::sliders::slider_double_clicked(ui, &response) {
                *self.gain = self.reset;
            }
            let span = response.rect.y_range().shrink(r.width() * 0.24);
            let y = egui::remap_clamp(*self.gain, -60.0..=self.max, span.max..=span.min);
            let center = pos2(response.rect.center().x, y);
            let cap = Rect::from_center_size(center, vec2(r.width() * 0.89, r.width() * 0.57));
            let fill = if response.hovered() || response.dragged() {
                color.lerp_to_gamma(ui.visuals().strong_text_color(), 0.25)
            } else {
                color
            };
            let p = ui.painter();
            p.rect_filled(
                cap.translate(vec2(0., 1.5)),
                3.,
                Color32::from_black_alpha(50),
            );
            p.rect_filled(cap, 3., fill);
            p.hline(
                cap.x_range().shrink(3.),
                cap.top() + 1.,
                (1., Color32::from_white_alpha(90)),
            );
            p.hline(cap.x_range().shrink(2.), y, (2., plot_bg(ui)));
        });
    }
}
fn scale(ui: &Ui, r: Rect, top: f32, gain: bool) {
    let p = ui.painter();
    let step = if r.height() < 225. { 12 } else { 6 };
    let x = if gain { r.left() } else { r.right() };
    let d = if gain { -1. } else { 1. };
    let align = if gain {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    let point = |v: f32| egui::remap(v, -60.0..=top, r.bottom()..=r.top());
    for tick in (-60..=top as i32).step_by(3) {
        let y = point(tick as f32);
        let major = tick % step == 0;
        let ink = if tick == 0 {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color()
        };
        p.line_segment(
            [pos2(x, y), pos2(x + if major { 4. * d } else { 2. * d }, y)],
            (1., if major { ink } else { plot_grid(ui) }),
        );
        if major && (!gain || tick == 0 || tick == top as i32) {
            let label = if tick > 0 {
                format!("+{tick}")
            } else {
                tick.to_string()
            };
            p.text(
                pos2(x + 5. * d, y),
                align,
                label,
                FontId::monospace(if r.width() < 21. { 9.5 } else { 10.5 }),
                ink,
            );
        }
    }
}
fn lane_meter(ui: &Ui, r: Rect, peak: f32, level: f32) {
    let p = ui.painter();
    let y = |n| egui::remap_clamp(n, -60.0..=0., r.bottom()..=r.top());
    let fill = |lo, hi, color| {
        p.rect_filled(
            Rect::from_min_max(pos2(r.left(), y(hi)), pos2(r.right(), y(lo))),
            0.,
            color,
        )
    };
    fill(-60., 0., plot_bg(ui));
    p.rect_stroke(r, 1., (1., plot_grid(ui)), egui::StrokeKind::Outside);
    for (lo, hi, ink) in [(-60., -6., AQUA), (-6., -1., GOLD), (-1., 0., CLIP)] {
        if level > lo {
            fill(lo, level.min(hi), ink);
        }
    }
    for i in (-60..0).step_by(3) {
        p.hline(
            r.x_range(),
            y(i as f32),
            (1., plot_bg(ui).gamma_multiply(0.6)),
        );
    }
    if peak > -60. {
        p.hline(
            r.x_range(),
            y(peak),
            (
                2.,
                if peak >= 0. {
                    CLIP
                } else {
                    ui.visuals().strong_text_color()
                },
            ),
        );
    }
}
