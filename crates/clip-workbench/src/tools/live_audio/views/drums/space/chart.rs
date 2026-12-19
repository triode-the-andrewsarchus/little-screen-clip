//! Broadband pressure transfer, before channel EQ, polarity and
//! faders. Keep narrow notches visible even when several peaks land in a pixel.
use super::*;
mod low;
use egui::{Align2, FontId, Sense, Shape};
use rustfft::num_complex::Complex32;

#[derive(Default)]
pub(super) struct Plot {
    arrivals: bool,
    bass: low::Graph,
    direct: sound::paths::Direct,
    basis: Vec<(f32, acoustics::Bands)>,
    samples: Vec<[f32; 2]>,
}

const LO: f32 = 24.;
const HI: f32 = 18000.;
fn frequency(x: f32) -> f32 {
    LO * (HI / LO).powf(x)
}
fn ratio(hz: f32) -> f32 {
    (hz / LO).ln() / (HI / LO).ln()
}

fn amplitude(s: &Study, hz: f32) -> [f32; 2] {
    let direct = s.direct.transfer(&s.paths[0], hz);
    let images = s.paths[1..]
        .iter()
        .map(|path| s.direct.transfer(path, hz))
        .sum::<Complex32>();
    [db(direct.norm()), db((direct + images).norm())]
}

impl Plot {
    fn update(&mut self, s: &Study, count: usize) {
        let basis = s.paths.iter().map(|a| (a.ray.distance, a.gain));
        if self.direct == s.direct
            && self.samples.len() == count
            && self.basis.iter().copied().eq(basis.clone())
        {
            return;
        }
        self.direct = s.direct;
        self.basis.clear();
        self.basis.extend(basis);
        self.samples.clear();
        self.samples
            .extend((0..count).map(|n| amplitude(s, frequency(n as f32 / (count - 1) as f32))));
    }
}

fn canvas(ui: &mut Ui) -> (Rect, egui::Response) {
    let (area, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), (ui.available_height() - 2.).max(98.)),
        Sense::click(),
    );
    ui.painter().rect_filled(area, 6., plot_bg(ui));
    (
        area.shrink2(vec2(35., 22.)).translate(vec2(7., -3.)),
        response,
    )
}

fn db_axis(ui: &Ui, r: Rect, top: f32, step: f32) -> impl Fn(f32) -> f32 + use<> {
    let p = ui.painter();
    let ink = ui.visuals().weak_text_color();
    let y = move |db: f32| r.top() + r.height() * ((top - db) / (4. * step)).clamp(0., 1.);
    for tick in 0..=4 {
        let level = top - step * tick as f32;
        p.hline(r.x_range(), y(level), (1., plot_grid(ui)));
        p.text(
            pos2(r.left() - 5., y(level)),
            Align2::RIGHT_CENTER,
            format!("{level:.0}"),
            FontId::monospace(11.),
            ink,
        );
    }
    p.text(
        r.left_top() - vec2(35., 16.),
        Align2::LEFT_TOP,
        "dB",
        FontId::proportional(11.),
        ink,
    );
    y
}

pub(super) fn show(ui: &mut Ui, editor: &mut Editor, s: &Study) {
    if editor.tab == Tab::Modes
        && let Some(mode) = s.mode(editor)
    {
        if let Some(order) = editor.chart.bass.show(ui, s, mode) {
            editor.order = order;
        }
        return;
    }
    let plot = &mut editor.chart;
    ui.horizontal_wrapped(|ui|{
        ui.selectable_value(&mut plot.arrivals,false,"Response");
        ui.selectable_value(&mut plot.arrivals,true,"Arrivals");
        ui.separator();
        if plot.arrivals {
            ui.weak("Signed mid-band gain · click a path");
        } else {
            ui.colored_label(trace_color(ui,GOLD),"Direct");
            ui.colored_label(trace_color(ui,AQUA),"Direct + early");
        }
        if s.fixed {ui.weak("Virtual pair preview");}
        if matches!(s.target,Destination::Close(other,_) if other!=s.id){ui.weak("Spill · front source · floor only");}
        if s.direct.advance!=0. {ui.weak(format!("Aligned {:+.2} ms",-milliseconds(s.direct.advance)));}
        ui.weak("Unit pressure").on_hover_text("Unit pressure at the selected source. Includes microphone pattern, propagation, reflection budget, delay alignment and receiver filters. Excludes strike and axial components, local vibration, room modes, late reverb and mixer sends. Close direct uses the capsule’s own face. The source selector controls reflections.");
    });
    let (r, res) = canvas(ui);
    let cursor = res.hover_pos().filter(|pt| r.contains(*pt));
    if plot.arrivals {
        if let Some(i) = arrivals(ui, r, s, editor, cursor)
            && res.clicked()
        {
            editor.path = studio::key(&s.paths[i]);
            editor.tab = Tab::Paths;
        }
    } else {
        plot.update(s, (r.width() * 2.).clamp(400., 5000.) as usize);
        response(ui, r, s, &plot.samples, cursor);
    }
}

fn response(ui: &Ui, r: Rect, s: &Study, samples: &[[f32; 2]], cursor: Option<Pos2>) {
    let p = ui.painter();
    let text = ui.visuals().weak_text_color();
    let top = (samples.iter().flatten().copied().fold(-72., f32::max) / 6.).ceil() * 6. + 6.;
    let y = db_axis(ui, r, top, 12.);
    for (hz, label) in [
        (30., "30"),
        (60., "60"),
        (100., "100"),
        (200., "200"),
        (500., "500"),
        (1000., "1k"),
        (2000., "2k"),
        (5000., "5k"),
        (10000., "10k"),
        (16000., "16k"),
    ] {
        let x = r.left() + ratio(hz) * r.width();
        p.vline(x, r.y_range(), (1., plot_grid(ui)));
        p.text(
            pos2(x, r.bottom() + 4.),
            Align2::CENTER_TOP,
            label,
            FontId::monospace(11.),
            text,
        );
    }
    for (band, color) in [GOLD, AQUA].into_iter().enumerate() {
        let line = samples
            .iter()
            .enumerate()
            .map(|(i, g)| {
                pos2(
                    r.left() + r.width() * i as f32 / (samples.len() - 1) as f32,
                    y(g[band]),
                )
            })
            .collect();
        p.add(Shape::line(
            line,
            (if band == 0 { 1. } else { 1.6 }, trace_color(ui, color)),
        ));
    }
    if let Some(pt) = cursor {
        let hz = frequency((pt.x - r.left()) / r.width());
        let [dry, all] = amplitude(s, hz);
        p.vline(pt.x, r.y_range(), (1., text));
        p.circle_filled(pos2(pt.x, y(all)), 3.5, trace_color(ui, AQUA));
        readout(
            ui,
            r,
            pt.x,
            format!("{hz:.1} Hz   {all:+.1} dB   Δ {:+.1} dB", all - dry),
        );
    }
}

fn arrivals(ui: &Ui, r: Rect, s: &Study, e: &Editor, cursor: Option<Pos2>) -> Option<usize> {
    let p = ui.painter();
    let text = ui.visuals().weak_text_color();
    let end = s.paths.iter().map(|a| s.ms(a)).fold(0., f32::max);
    let step = (end / 7.).ceil().max(1.);
    let maximum = step * 8.;
    let peak = s
        .paths
        .iter()
        .map(|path| path.gain[1].abs())
        .fold(1e-5, f32::max);
    let x = |path: &Arrival| r.left() + r.width() * s.ms(path) / maximum;
    for i in 0..=8 {
        let t = i as f32 * step;
        let x = r.left() + r.width() * t / maximum;
        p.vline(x, r.y_range(), (1., plot_grid(ui)));
        p.text(
            pos2(x, r.bottom() + 5.),
            Align2::CENTER_TOP,
            format!("{t:.0}"),
            FontId::monospace(11.),
            text,
        );
    }
    p.text(
        r.left_bottom() - vec2(30., 0.),
        Align2::LEFT_TOP,
        "ms",
        FontId::proportional(12.),
        text,
    );
    let base = r.center().y;
    p.hline(r.x_range(), base, (1., text));
    let hot = cursor.and_then(|pt| {
        s.paths
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (x(a) - pt.x).abs().total_cmp(&(x(b) - pt.x).abs()))
            .filter(|(_, a)| (x(a) - pt.x).abs() < 16.)
            .map(|(i, _)| i)
    });
    let chosen = hot.unwrap_or_else(|| s.selected(e));
    for (i, a) in s.paths.iter().enumerate() {
        let tip = pos2(x(a), base - 0.46 * r.height() * a.gain[1] / peak);
        let ink = trace_color(ui, if i == 0 { GOLD } else { AQUA });
        p.line_segment([pos2(tip.x, base), tip], (2., ink));
        p.circle_filled(tip, 3., ink);
        if chosen == i {
            p.circle_stroke(tip, 5., (1.4, ui.visuals().text_color()));
        }
    }
    let path = &s.paths[chosen];
    readout(
        ui,
        r,
        x(path),
        format!(
            "{}   {:.2} ms   {:+.1} dB",
            inspect::path_name(path),
            s.ms(path),
            db(path.gain[1])
        ),
    );
    hot
}

fn readout(ui: &Ui, r: Rect, x: f32, text: String) {
    let p = ui.painter();
    let (pos, align) = if x > r.center().x {
        (r.left_top(), Align2::LEFT_TOP)
    } else {
        (r.right_top(), Align2::RIGHT_TOP)
    };
    let galley = p.layout_no_wrap(text, FontId::monospace(13.), ui.visuals().text_color());
    let rect = align.anchor_size(pos, galley.size());
    p.rect_filled(rect.expand(4.), 3., plot_bg(ui));
    p.galley(rect.min, galley, ui.visuals().text_color());
}
