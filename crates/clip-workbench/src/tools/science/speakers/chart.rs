//! Synchronized log-frequency probes. Each graph uses the current and
//! pinned design to set its scale so changes remain directly comparable.
use super::{
    acoustics::{self, Curve, HIGH, LOW, Point},
    view,
};
use crate::tools::view::number_size;
use egui::{Align2, Color32, FontId, Painter, Rect, Sense, Shape, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Default)]
enum Metric {
    #[default]
    Response,
    Level,
    Travel,
    Air,
    Ohms,
    Delay,
}
use Metric::*;

impl Metric {
    const ALL: [Self; 6] = [Response, Level, Travel, Air, Ohms, Delay];
    fn name(self) -> &'static str {
        match self {
            Response => "Response",
            Level => "SPL at 1 m",
            Travel => "Cone travel",
            Air => "Port speed",
            Ohms => "Impedance",
            Delay => "Group delay",
        }
    }
    fn unit(self) -> &'static str {
        match self {
            Response | Level => "dB",
            Travel => "mm",
            Air => "m/s",
            Ohms => "Ω",
            Delay => "ms",
        }
    }
    fn value(self, p: &Point) -> f64 {
        match self {
            Response => p.db,
            Level => p.spl,
            Travel => p.excursion,
            Air => p.velocity,
            Ohms => p.impedance,
            Delay => p.delay,
        }
    }
    fn probe(self, curve: &Curve, hz: f64) -> f64 {
        let t = acoustics::fraction(hz).clamp(0., 1.) * (curve.points.len() - 1) as f64;
        let i = (t as usize).min(curve.points.len() - 2);
        let a = self.value(&curve.points[i]);
        a + (self.value(&curve.points[i + 1]) - a) * (t - i as f64)
    }
    fn reference(self, c: &Curve) -> Option<(f64, &'static str)> {
        match self {
            Response => Some((-3., "−3 dB")),
            Travel => Some((c.model.xmax, "Xmax")),
            Air => Some((0.05 * acoustics::SPEED, "Mach 0.05")),
            _ => None,
        }
    }
    fn range(self, curves: &Curves<'_>, h: f32) -> Scale {
        let (mut low, mut high) = match self {
            Response => (-6., 0.),
            Level => (f64::INFINITY, f64::NEG_INFINITY),
            _ => (0., 0.),
        };
        for curve in std::iter::once(curves.current).chain(curves.pinned) {
            for sample in &curve.points {
                let v = self.value(sample);
                low = low.min(v);
                high = high.max(v);
            }
        }
        if self == Response {
            let step = if h < 155. { 12. } else { 6. };
            return Scale {
                lo: (low.max(-54.) / step).floor() * step,
                hi: ((high + 2.) / 6.).ceil() * 6.,
                step,
            };
        }
        if let Some((limit, _)) = self.reference(curves.current) {
            high = high.max(limit * 1.04);
        }
        Scale::new(low, high, h)
    }
}
pub(super) struct Curves<'a> {
    pub current: &'a Curve,
    pub complete: bool,
    pub proposed: bool,
    pub pinned: Option<&'a Curve>,
}
impl Curves<'_> {
    fn metrics(&self) -> impl Iterator<Item = Metric> {
        let vented =
            self.current.model.tuning > 0. || self.pinned.is_some_and(|v| v.model.tuning > 0.);
        Metric::ALL.into_iter().filter(move |m| *m != Air || vented)
    }
}

struct Scale {
    lo: f64,
    hi: f64,
    step: f64,
}
impl Scale {
    fn new(low: f64, high: f64, height: f32) -> Self {
        let interval = (high - low).max(0.1) / f64::from((height / 31.).clamp(2., 9.));
        let magnitude = 10_f64.powf(interval.log10().floor());
        let step = [1., 2., 2.5, 5., 10.]
            .into_iter()
            .map(|v| magnitude * v)
            .find(|&v| v >= interval)
            .unwrap_or(interval);
        let lo = (low / step).floor() * step;
        let hi = ((high / step).ceil() * step).max(lo + step);
        Self { lo, hi, step }
    }
}

pub(super) struct Charts {
    cursor: f64,
    selected: Metric,
    large: bool,
}
impl Default for Charts {
    fn default() -> Self {
        Self {
            cursor: 40.,
            selected: Response,
            large: false,
        }
    }
}

impl Charts {
    pub fn show(&mut self, ui: &mut Ui, curves: &Curves<'_>, height: f32, overview: bool) {
        let top = ui.cursor().top();
        if !curves.metrics().any(|m| m == self.selected) {
            self.selected = Response;
        }
        self.controls(ui, curves, overview);
        let single = self.large || overview;
        let available = height - (ui.cursor().top() - top);
        self.display(ui, curves, overview, single, available);
    }

    fn controls(&mut self, ui: &mut Ui, curves: &Curves<'_>, overview: bool) {
        let single = self.large || overview;
        ui.horizontal_wrapped(|ui| {
            if !overview {
                if ui.selectable_label(!single, "All graphs").clicked() {
                    self.large = false;
                }
                if ui.selectable_label(single, "Single").clicked() {
                    self.large = true;
                }
                ui.separator();
            }
            if single {
                egui::ComboBox::from_id_salt("response_metric")
                    .selected_text(self.selected.name())
                    .width(136.)
                    .show_ui(ui, |ui| {
                        for m in curves.metrics() {
                            ui.selectable_value(&mut self.selected, m, m.name());
                        }
                    });
            }
            ui.label("Probe");
            ui.add(
                egui::DragValue::new(&mut self.cursor)
                    .min_size(number_size(ui, "88888.8 Hz"))
                    .speed(0.1)
                    .range(LOW..=HIGH)
                    .suffix(" Hz")
                    .fixed_decimals(1),
            );
            if !overview {
                view::copy_action(ui, "Copy CSV", curves.complete, || curves.current.csv());
            }
            if curves.pinned.is_some() {
                let [primary, pinned] = colors(ui);
                ui.colored_label(primary, "Current");
                ui.colored_label(
                    pinned,
                    if curves.proposed {
                        "Proposed"
                    } else {
                        "Pinned"
                    },
                );
            }
        });
    }
    fn display(
        &mut self,
        ui: &mut Ui,
        curves: &Curves<'_>,
        overview: bool,
        single: bool,
        available: f32,
    ) {
        if overview && ui.available_width() >= 1090. {
            let n = if ui.available_width() >= 1430. { 3 } else { 2 };
            let selected = self.selected;
            let metrics = std::iter::once(selected).chain(
                [Response, Travel, Air, Ohms]
                    .into_iter()
                    .filter(|&m| m != selected && curves.metrics().any(|v| v == m)),
            );
            ui.columns(n, |cols| {
                for (col, metric) in cols.iter_mut().zip(metrics) {
                    self.graph(col, metric, curves, available.max(134.));
                }
            });
        } else if single {
            self.graph(ui, self.selected, curves, available.max(134.));
        } else {
            self.dashboard(ui, curves, available);
        }
    }

    fn dashboard(&mut self, ui: &mut Ui, curves: &Curves<'_>, available: f32) {
        let count = curves.metrics().count();
        let columns = if ui.available_width() > 1290. && available < ui.available_width() * 0.85 {
            3
        } else if ui.available_width() >= 650. {
            2
        } else {
            1
        };
        let rows = count.div_ceil(columns);
        let gap = ui.spacing().item_spacing;
        let h = ((available + gap.y) / rows as f32 - gap.y).max(154.);
        let metrics: Vec<_> = curves.metrics().collect();
        for chunk in metrics.chunks(columns) {
            ui.columns(chunk.len(), |cols| {
                for (ui, &metric) in cols.iter_mut().zip(chunk) {
                    self.graph(ui, metric, curves, h);
                }
            });
        }
    }

    fn graph(&mut self, ui: &mut Ui, m: Metric, curves: &Curves<'_>, h: f32) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let plot = Rect::from_min_max(r.min + vec2(47., 34.), r.max - vec2(25., 24.));
        if let Some(pos) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            && (plot.contains(pos) || response.dragged())
        {
            let t = egui::remap_clamp(pos.x, plot.x_range(), 0.0..=1.);
            let next = acoustics::freq(t.into());
            if next != self.cursor {
                self.cursor = next;
                ui.ctx().request_repaint();
            }
        }
        if response.double_clicked() {
            self.selected = m;
            self.large = !self.large;
        }
        response.on_hover_cursor(egui::CursorIcon::Crosshair);
        let scale = m.range(curves, plot.height());
        let chart = Plot {
            p: ui.painter_at(r),
            rect: plot,
            scale,
            m,
            cursor: self.cursor,
        };
        chart.axes(ui, r, curves.current);
        let [active, saved] = colors(ui);
        if let Some(old) = curves.pinned {
            chart.series(old, saved, true);
        }
        chart.series(curves.current, active, false);
        chart.readout(ui, r, curves);
    }
}

fn colors(ui: &Ui) -> [Color32; 2] {
    [
        Color32::from_rgb(62, 204, 185),
        Color32::from_rgb(255, 180, 85),
    ]
    .map(|ink| view::trace_color(ui, ink))
}

struct Plot {
    p: Painter,
    rect: Rect,
    scale: Scale,
    m: Metric,
    cursor: f64,
}
impl Plot {
    fn x(&self, hz: f64) -> f32 {
        egui::lerp(self.rect.x_range(), acoustics::fraction(hz) as f32)
    }
    fn y(&self, v: f64) -> f32 {
        let t = (v - self.scale.lo) / (self.scale.hi - self.scale.lo);
        egui::lerp(self.rect.bottom()..=self.rect.top(), t as f32)
    }

    fn axes(&self, ui: &Ui, r: Rect, c: &Curve) {
        let ink = ui.visuals().text_color();
        let grid = view::plot_grid(ui);
        let p = &self.p;
        p.rect_filled(r, 6., view::plot_bg(ui));
        let s = &self.scale;
        let font = FontId::monospace(11.);
        let intervals = ((s.hi - s.lo) / s.step).floor() as usize;
        for i in 0..=intervals {
            let v = s.lo + i as f64 * s.step;
            let y = self.y(v);
            p.hline(self.rect.x_range(), y, (1., grid));
            let label = if v.abs() >= 10000. {
                format!("{:.0}k", v / 1000.)
            } else if (v.round() - v).abs() < 1e-7 {
                format!("{v:.0}")
            } else {
                format!("{v:.2}")
            };
            p.text(
                pos2(self.rect.left() - 6., y),
                Align2::RIGHT_CENTER,
                label,
                font.clone(),
                ink,
            );
        }
        let mut previous = f32::NEG_INFINITY;
        for hz in [5., 10., 20., 30., 50., 80., 100., 150., 200., 300.] {
            let x = self.x(hz);
            if x - previous < 34. || hz < HIGH && self.rect.right() - x < 45. {
                continue;
            }
            previous = x;
            let label = if hz == HIGH {
                "300 Hz".into()
            } else {
                format!("{hz:.0}")
            };
            p.vline(x, self.rect.y_range(), (1., grid));
            p.text(
                pos2(x, r.bottom() - 11.),
                Align2::CENTER_CENTER,
                label,
                font.clone(),
                ink,
            );
        }
        if let Some((y, label)) = self.m.reference(c) {
            let y = self.y(y);
            let color = view::trace_color(ui, Color32::from_rgb(226, 128, 126));
            let line = [pos2(self.rect.left(), y), pos2(self.rect.right(), y)];
            p.extend(Shape::dashed_line(&line, (1., color), 5., 4.));
            let below = y < self.rect.top() + 16.;
            let offset = if below { 9. } else { -9. };
            p.text(
                pos2(self.rect.left() + 4., y + offset),
                Align2::LEFT_CENTER,
                label,
                font,
                color,
            );
        }
        p.vline(
            self.x(self.cursor),
            self.rect.y_range(),
            (1., ink.gamma_multiply(0.65)),
        );
    }

    fn series(&self, curve: &Curve, ink: Color32, pinned: bool) {
        let p = self.p.with_clip_rect(self.rect.expand(1.));
        let count = curve.points.len() - 1;
        let points: Vec<_> = curve
            .points
            .iter()
            .enumerate()
            .map(|(i, sample)| {
                pos2(
                    egui::lerp(self.rect.x_range(), i as f32 / count as f32),
                    self.y(self.m.value(sample)),
                )
            })
            .collect();
        if pinned {
            p.extend(Shape::dashed_line(&points, (1.8, ink), 6., 3.));
        } else {
            p.add(Shape::line(points, (2.2, ink)));
        }
        let y = self.y(self.m.probe(curve, self.cursor));
        p.circle_filled(
            pos2(self.x(self.cursor), y),
            if pinned { 4.8 } else { 3.5 },
            ink,
        );
    }

    fn readout(&self, ui: &Ui, r: Rect, curves: &Curves<'_>) {
        let m = self.m;
        let [active, saved] = colors(ui);
        let name = format!("{} · {}", m.name(), m.unit());
        let font = FontId::monospace(13.);
        let ink = ui.visuals().strong_text_color();
        let v = |curve: &Curve| m.probe(curve, self.cursor);
        let y = r.top() + 15.;
        self.p.text(
            pos2(r.left() + 10., y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(15.),
            ink,
        );
        let mut x = r.right() - 10.;
        if let Some(old) = curves.pinned {
            x = self
                .p
                .text(
                    pos2(x, y),
                    Align2::RIGHT_CENTER,
                    format!("{:.2}", v(old)),
                    font.clone(),
                    saved,
                )
                .left()
                - 12.;
        }
        self.p.text(
            pos2(x, y),
            Align2::RIGHT_CENTER,
            format!("{:.2}", v(curves.current)),
            font,
            active,
        );
    }
}
