use super::{Automation, Axis, Ink, Studio, envelope::Lane, text, timecode};
use clip_timeline::{Audio, Clip, Kind, Session, Track};
use egui::{Align2, Color32, Mesh, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

pub(super) fn meter(ui: &Ui, rect: Rect, peak: f32, ink: Ink) {
    let w = (1. + peak.max(0.001).log10() / 3.).clamp(0., 1.) * rect.width();
    let color = if peak > 1. {
        ink.red
    } else if peak > 0.95 {
        ink.warm
    } else {
        ink.focus
    };
    ui.painter().hline(
        rect.left()..=rect.left() + w,
        rect.bottom() - 2.,
        (2., color),
    );
}

impl Studio {
    pub(super) fn content(
        &self,
        ui: &Ui,
        lane: Axis,
        session: &Session,
        t: &Track,
        tint: Color32,
        ink: Ink,
    ) {
        if t.kind == Kind::Instrument {
            notes(ui, lane, session, t, tint, ink, &self.live);
        }
        let active = self.automation != Automation::Off;
        let curve = self.automation.lane(t);
        let alpha = if active && curve.is_some() { 0.32 } else { 1. };
        for c in &t.clips {
            if c.end() < lane.left || c.start > lane.right() {
                continue;
            }
            let Some(audio) = session.media.get(&c.source) else {
                continue;
            };
            let picked = self.clip == Some(c.id);
            let shade = c.color.map_or(tint, |[r, g, b]| Color32::from_rgb(r, g, b));
            let muted = c.muted || t.mute;
            let color = if muted { ink.dim } else { shade }.gamma_multiply(alpha);
            region(ui, lane, c, picked, color, ink);
            waveform(ui, lane, c, audio, color, !active);
            if !active && !c.cuts.is_empty() {
                super::super::cuts::markers(ui, lane, c, ink);
            }
        }
        if let Some(control) = curve {
            let bounds = control.bounds(lane);
            if bounds.is_positive() {
                let bright = active && self.track == Some(t.id);
                draw_envelope(ui, lane, &control, ink, active, bright);
            }
        }
    }
}

fn draw_envelope(ui: &Ui, lane: Axis, control: &Lane<'_>, ink: Ink, active: bool, bright: bool) {
    let p = ui.painter();
    let bounds = control.bounds(lane);
    let color = ink.warm.gamma_multiply(if active { 1. } else { 0.45 });
    if active {
        let y = control.mapping.y(lane.rect, control.base);
        p.hline(bounds.x_range(), y, (1., ink.text.gamma_multiply(0.28)));
        text(
            ui,
            Rect::from_min_size(
                pos2(bounds.left() + 4., (y - 25.).max(bounds.top())),
                vec2(bounds.width() - 8., 16.),
            ),
            Align2::LEFT_CENTER,
            control.label,
            11.,
            ink.soft,
        );
    }
    let points = (0..=bounds.width().ceil() as usize)
        .map(|i| {
            let x = (bounds.left() + i as f32).min(bounds.right());
            let value = control.curve.at(control.local(lane.time(x)), control.base);
            pos2(x, control.mapping.y(lane.rect, value))
        })
        .collect();
    p.add(Shape::line(
        points,
        Stroke::new(if bright { 2. } else { 1.25 }, color),
    ));
    if !active {
        return;
    }
    for i in control.visible(lane) {
        let pos = control.position(lane, control.curve.points[i]);
        p.circle(pos, 4., color, Stroke::new(1., ink.panel));
    }
    if let Some(pos) = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|pos| bounds.contains(*pos))
    {
        let (at, value) = if let Some(i) = control.nearest(lane, pos) {
            let point = control.curve.points[i];
            (control.timeline(point.time), point.value)
        } else {
            (lane.time(pos.x), control.mapping.value(lane.rect, pos.y))
        };
        let label = format!("{}   {}", timecode(at), control.mapping.describe(value));
        let size = vec2(159., 18.);
        let center = if pos.x < lane.rect.center().x {
            pos.x + 94.
        } else {
            pos.x - 94.
        };
        let hint = Rect::from_center_size(
            pos2(center, pos.y.clamp(bounds.top() + 9., bounds.bottom() - 9.)),
            size,
        );
        p.rect_filled(hint, 3, ink.panel);
        text(ui, hint, Align2::CENTER_CENTER, label, 12., ink.text);
    }
}

fn region(ui: &Ui, lane: Axis, c: &Clip, picked: bool, color: Color32, ink: Ink) {
    let x = lane.x(c.start);
    let end = lane.x(c.end()).max(x + 1.);
    let r = Rect::from_x_y_ranges(x..=end, lane.rect.y_range());
    let edge = if picked {
        ink.text
    } else {
        color.gamma_multiply(0.7)
    };
    let p = ui.painter();
    let fill = ink
        .canvas
        .lerp_to_gamma(color, if picked { 0.3 } else { 0.16 });
    p.rect_filled(r, 4, fill);
    let header = Rect::from_x_y_ranges(r.x_range(), r.top()..=r.top() + 21.);
    p.rect_filled(
        header,
        egui::CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        },
        color.gamma_multiply(0.19),
    );
    p.rect_stroke(
        r,
        4,
        (if picked { 1.7 } else { 1. }, edge),
        StrokeKind::Inside,
    );
    if r.width() > 26. {
        let link = if c.link.is_some() { "↔  " } else { "" };
        let reverse = if c.reverse { "←  " } else { "" };
        let title = format!("{link}{reverse}{}", c.name);
        text(
            ui,
            header.intersect(lane.rect).shrink2(vec2(10., 1.)),
            Align2::LEFT_CENTER,
            title,
            12.,
            ink.text,
        );
        if picked {
            for cx in [x + 5., end - 5.] {
                p.circle_filled(pos2(cx, r.top() + 6.), 3., ink.text);
            }
        }
    }
}

fn waveform(ui: &Ui, lane: Axis, c: &Clip, audio: &Audio, color: Color32, show_gain: bool) {
    let mut bounds = lane.range(c.start, c.end());
    bounds.min.y += 22.;
    bounds.max.y -= 3.;
    if !bounds.is_positive() {
        return;
    }
    let rate = audio.rate as f64;
    let height = bounds.height() / audio.channels() as f32;
    let mut mesh = Mesh::default();
    let mut envelope = Vec::new();
    let first = bounds.left().floor() as i32;
    let last = bounds.right().ceil() as i32;
    for x in first..last {
        let time = lane.time(x as f32).clamp(c.start, c.end());
        let a = (c.source_time(time) * rate).max(0.);
        let b = (c.source_time(lane.time(x as f32 + 1.).clamp(c.start, c.end())) * rate).max(0.);
        let gain = c.fades(time) * c.gain * c.envelope.at(a / rate, 1.);
        if show_gain && (c.fade_in + c.fade_out > 0. || !c.envelope.points.is_empty()) {
            envelope.push(pos2(
                x as f32,
                bounds.bottom() - bounds.height() * gain.min(1.),
            ));
        }
        for channel in 0..audio.channels() {
            let peak = audio.peak(channel, a.min(b) as u64, a.max(b).ceil() as u64);
            let mid = bounds.top() + height * (channel as f32 + 0.5);
            let y = |v: f32| mid - (v * gain).clamp(-1., 1.) * height * 0.47;
            let top = y(peak.hi);
            let bottom = y(peak.lo).max(top + 0.9);
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x as f32, top), pos2(x as f32 + 1., bottom)),
                color,
            );
        }
    }
    let painter = ui.painter().with_clip_rect(bounds);
    painter.add(Shape::mesh(mesh));
    if envelope.len() > 1 {
        painter.add(Shape::line(
            envelope,
            Stroke::new(1.2, color.lerp_to_gamma(Color32::WHITE, 0.55)),
        ));
    }
}

fn notes(
    ui: &Ui,
    lane: Axis,
    s: &Session,
    t: &Track,
    tint: Color32,
    ink: Ink,
    live: &crate::arrangement::live::Live,
) {
    let events = &t.sequence.events;
    let mut previous = f32::NEG_INFINITY;
    for e in events {
        let x = lane.bx(&s.project.clock, e.beat);
        if x < lane.rect.left() || x > lane.rect.right() || x < previous + 3. {
            continue;
        }
        ui.painter()
            .vline(x, lane.rect.top()..=lane.rect.top() + 9., (2., ink.warm));
        if x >= previous + 100. {
            ui.painter().text(
                pos2(x + 3., lane.rect.top() + 1.),
                Align2::LEFT_TOP,
                crate::arrangement::live::label(&e.data),
                egui::FontId::monospace(10.),
                ink.warm,
            );
            previous = x;
        }
    }
    let take = live
        .take_layer(t.id)
        .map_or(&[][..], |(seq, _)| seq.notes.as_slice());
    let notes = &t.sequence.notes;
    if live.on_track(t.id) && notes.is_empty() && take.is_empty() {
        return;
    }
    if notes.is_empty() && take.is_empty() {
        text(
            ui,
            lane.rect.shrink(14.),
            Align2::LEFT_CENTER,
            "Double-click to draw notes",
            13.,
            ink.soft,
        );
        return;
    }
    let clock = &s.project.clock;
    let visible = notes.iter().chain(take).map(|n| n.key);
    let min = visible.clone().min().unwrap_or(0) as f32;
    let max = visible.max().unwrap_or(127) as f32;
    let scale = ((lane.rect.height() - 18.) / (max - min + 1.)).min(10.);
    let center = lane.rect.center().y;
    for (note, tint) in notes
        .iter()
        .map(|n| (n, tint))
        .chain(take.iter().map(|n| (n, ink.red)))
    {
        let y = center + ((min + max) * 0.5 - note.key as f32) * scale;
        let x = lane.bx(clock, note.beat);
        let end = lane.bx(clock, note.end());
        if end > lane.rect.left() && x < lane.rect.right() {
            ui.painter().hline(
                x..=end.max(x + 1.),
                y,
                (
                    scale.clamp(2., 6.),
                    tint.gamma_multiply(0.35 + 0.65 * note.velocity),
                ),
            );
        }
    }
}
