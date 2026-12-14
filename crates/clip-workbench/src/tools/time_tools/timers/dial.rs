//! Shared clock face. The countdown thumb selects whole minutes, preserving
//! the seconds field and tracking complete turns through twelve o'clock.
use super::{Ui, stamp};
use egui::{Align2, FontId, Rect, Sense, Vec2};
use std::{f32::consts::TAU, time::Duration};

fn size(ui: &Ui) -> Vec2 {
    Vec2::splat((ui.available_width() * 0.41).clamp(152., 265.))
}

fn direction(fraction: f32) -> Vec2 {
    Vec2::angled(TAU * (fraction - 0.25))
}

fn minute_at(delta: Vec2, previous: Option<u32>) -> u32 {
    let tick = ((delta.angle() / TAU + 0.25).rem_euclid(1.) * 60.).round() as i32;
    match previous {
        None => {
            if tick == 0 {
                60
            } else {
                tick as u32
            }
        }
        Some(mins) => {
            let advance = (tick - mins as i32 + 30).rem_euclid(60) - 30;
            (mins as i32 + advance).clamp(0, 10080) as u32
        }
    }
}

pub(super) fn countdown(ui: &mut Ui, minutes: &mut u32, seconds: u32) {
    let (rect, response) = ui.allocate_exact_size(size(ui), Sense::click_and_drag());
    if (response.clicked() || response.dragged())
        && let Some(pos) = response.interact_pointer_pos()
        && (pos - rect.center()).length() > rect.width() * 0.13
    {
        let previous = if response.drag_started() {
            ui.input(|i| i.pointer.press_origin()).map(|origin| {
                let start = origin - rect.center();
                let thumb = direction(*minutes as f32 / 60.) * (rect.width() * 0.44);
                if (start - thumb).length() <= 14. {
                    *minutes
                } else {
                    minute_at(start, None)
                }
            })
        } else {
            response.dragged().then_some(*minutes)
        };
        *minutes = minute_at(pos - rect.center(), previous);
    }
    response
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text("Click for 1–60 minutes. Drag past the top to add another hour.");
    let fraction = if *minutes > 0 && (*minutes).is_multiple_of(60) {
        1.
    } else {
        (*minutes % 60) as f32 / 60.
    };
    let thumb = face(ui, rect, fraction, "60");
    let p = ui.painter();
    let accent = ui.visuals().hyperlink_color;
    p.circle_filled(thumb, 8., accent);
    p.circle_filled(thumb, 3.5, ui.visuals().extreme_bg_color);
    let time = if *minutes < 60 {
        format!("{minutes:02}:{seconds:02}")
    } else {
        stamp(i64::from(*minutes) * 60 + i64::from(seconds))
    };
    let scale = rect.width() / (time.len() as f32 * 1.38);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        time,
        FontId::monospace(scale),
        accent,
    );
}

pub(super) fn stopwatch(ui: &mut Ui, elapsed: Duration) {
    let (rect, _) = ui.allocate_exact_size(size(ui), Sense::hover());
    let point = face(ui, rect, (elapsed.as_secs_f64() % 60. / 60.) as f32, "0");
    let center = rect.center();
    let color = ui.visuals().hyperlink_color;
    let hand = point - center;
    let tip = point - hand.normalized() * 35.;
    ui.painter()
        .line_segment([center - hand * 0.12, tip], (2.5, color));
    ui.painter().circle_filled(center, 5., color);
}

fn face(ui: &Ui, rect: Rect, fraction: f32, top: &str) -> egui::Pos2 {
    let center = rect.center();
    let r = rect.width() * 0.44;
    let p = ui.painter();
    let ink = ui.visuals().weak_text_color();
    p.circle_stroke(center, r, (6., ui.visuals().extreme_bg_color));
    for i in 0..60 {
        let d = direction(i as f32 / 60.);
        let major = i % 5 == 0;
        let a = center + d * (r - 6.);
        let b = center + d * (r - if major { 14. } else { 9. });
        p.line_segment([a, b], (if major { 1.8 } else { 1. }, ink));
    }
    for (i, text) in [top, "15", "30", "45"].iter().enumerate() {
        p.text(
            center + direction(i as f32 / 4.) * (r - 23.),
            Align2::CENTER_CENTER,
            text,
            FontId::monospace((r * 0.15).clamp(11., 16.)),
            ink,
        );
    }
    if fraction > 0. {
        let steps = (fraction * 140.).ceil() as usize;
        p.add(egui::Shape::line(
            (0..=steps)
                .map(|i| center + direction(fraction * i as f32 / steps as f32) * r)
                .collect(),
            (6., ui.visuals().hyperlink_color),
        ));
    }
    center + direction(fraction) * r
}

#[test]
fn whole_minute_marks_can_be_dragged_across_the_hour_in_both_directions() {
    for i in 1..=60 {
        assert_eq!(minute_at(direction(i as f32 / 60.), None), i);
    }
    assert_eq!(minute_at(direction(1. / 60.), Some(59)), 61);
    assert_eq!(minute_at(direction(59. / 60.), Some(60)), 59);
    assert_eq!(minute_at(direction(59. / 60.), Some(0)), 0);
    assert_eq!(minute_at(direction(1. / 60.), Some(10080)), 10080);
}
