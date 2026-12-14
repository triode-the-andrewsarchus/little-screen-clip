//! Stage peaks are measured on the audio thread. The master also supplies RMS.
use super::*;
use std::ops::RangeInclusive;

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
                FG,
            );
        }
        let peak = db(amp);
        let value = rms.map_or(peak, |values| db(values[channel]));
        draw_bar(p, y, line, value, peak, x);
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
            if peak >= -6. { tint(peak) } else { FG },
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
            FG,
        );
        p.vline(pos, rect.top() + 1.0..=rect.top() + headroom, (1., FG));
    }
}

fn draw_bar(p: &egui::Painter, y: f32, line: f32, value: f32, peak: f32, x: impl Fn(f32) -> f32) {
    let bar = |a, b| Rect::from_min_max(pos2(x(a), y - line * 0.33), pos2(x(b), y + line * 0.33));
    p.rect_filled(bar(-60., 0.), 2., GRID);
    for (lo, hi, color) in [(-60., -6., AQUA), (-6., -1., GOLD), (-1., 0., CLIP)] {
        if value > lo {
            p.rect_filled(bar(lo, value.min(hi)), 0., color);
        }
    }
    if peak > -60. {
        p.vline(
            x(peak),
            bar(-60., 0.).y_range(),
            (2., if peak >= 0. { CLIP } else { Color32::WHITE }),
        );
    }
}

pub(super) fn fader(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    reset: f32,
) {
    ui.horizontal(|ui| {
        let label = crate::tools::view::aligned(ui, 86., 20., egui::Label::new(name));
        ui.spacing_mut().slider_width = (ui.available_width() - 98.).max(42.);
        let response = ui
            .add(
                egui::Slider::new(value, range)
                    .fixed_decimals(1)
                    .step_by(0.1)
                    .suffix(" dB"),
            )
            .labelled_by(label.id)
            .on_hover_text(format!("Double-click to reset to {reset} dB"));
        if response.enabled() && clip_ui::sliders::slider_double_clicked(ui, &response) {
            *value = reset;
        }
    });
}

pub(super) fn gain(ui: &mut Ui, name: &str, value: &mut f32, peaks: &[f32]) {
    meter(ui, peaks, None);
    fader(ui, name, value, -60.0..=24., 0.);
}
