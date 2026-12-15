//! Low-pressure equilibrium estimates. See phase/SOURCES.md for each
//! dataset's limits. Never project a curve beyond the supplied pressures.
use super::{Element, LazyLock, view};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Ui, pos2, vec2};
use std::collections::BTreeMap;

const INTERVALS: usize = 24;
const AIR: f32 = 101.325; // standard atmosphere in kPa

struct Curve {
    source: &'static str,
    low: f32,
    high: f32,
    melt: f32,
    high_melt: f32,
    temperatures: [f32; INTERVALS + 1],
}

static CURVES: LazyLock<BTreeMap<&str, Curve>> = LazyLock::new(|| {
    include_str!("phase/curves.tsv")
        .lines()
        .map(|line| {
            let mut row = line.split('\t');
            let symbol = row.next().unwrap();
            let source = row.next().unwrap();
            let mut number = || row.next().unwrap().parse().unwrap();
            let curve = Curve {
                source,
                low: number(),
                high: number(),
                melt: number(),
                high_melt: number(),
                temperatures: std::array::from_fn(|_| number()),
            };
            (symbol, curve)
        })
        .collect()
});

impl Curve {
    fn description(&self) -> (&'static str, &'static str) {
        match self.source {
            "sub" => (
                "Sublimation · up to triple point",
                "Interpolated between the normal sublimation and triple points (CRC, via mendeleev). No liquid region below the triple pressure.",
            ),
            "fluid" if self.melt == 0. => (
                "Helium · saturation estimate",
                "CoolProp helium-4 above the lambda point. No solid at these pressures. The curve ends at the critical point.",
            ),
            "fluid" if self.melt != self.high_melt => (
                "Saturation · estimated melt curve",
                "CoolProp liquid–vapor saturation from the triple point to the critical point. The melt line is interpolated in pressure between the triple point and the melting temperature at the upper pressure limit.",
            ),
            "fluid" => (
                "Saturation · fixed melting point",
                "CoolProp liquid–vapor equilibrium from the triple point to the critical point. Melting is approximated at the triple temperature.",
            ),
            "fit" => (
                "Vapor fit · fixed melting point",
                "Mondal et al. (2023), Table 2. The fitted boundary can differ from the listed PubChem boiling point. Melting is held constant.",
            ),
            "nist" => (
                "Vapor fit · fixed melting point",
                "NIST vapor-pressure data. The melting temperature is held constant. Solid allotropes are grouped together.",
            ),
            _ => (
                "Estimate · fixed melting point",
                "Clausius–Clapeyron estimate near normal boiling, with constant heat of vaporization and fixed melting temperature. For comparison only.",
            ),
        }
    }
    fn pressure(&self, f: f32) -> f32 {
        self.low * (self.high / self.low).powf(f)
    }
    fn fraction(&self, p: f32) -> f32 {
        (p / self.low).ln() / (self.high / self.low).ln()
    }
    fn vapor(&self, f: f32) -> f32 {
        let sample = f.clamp(0., 1.) * INTERVALS as f32;
        let index = (sample as usize).min(INTERVALS - 1);
        egui::lerp(
            self.temperatures[index]..=self.temperatures[index + 1],
            sample - index as f32,
        )
    }
    fn solid_limit(&self, f: f32) -> f32 {
        if self.source == "sub" {
            self.vapor(f)
        } else {
            let ratio = (self.pressure(f) - self.low) / (self.high - self.low);
            egui::lerp(self.melt..=self.high_melt, ratio).min(self.vapor(f))
        }
    }
    fn state(&self, t: f32, f: f32) -> &'static str {
        if t >= self.vapor(f) {
            "Gas"
        } else if t < self.solid_limit(f) {
            "Solid"
        } else {
            "Liquid"
        }
    }
    fn range(&self) -> [f32; 2] {
        let first = self.vapor(0.);
        let last = self.vapor(1.);
        let start = match self.source {
            "sub" => first - (last - first) * 0.5,
            "fluid" if self.melt == 0. => first,
            _ => (self.melt.min(first) - (last - self.melt.min(first)) * 0.33).max(0.),
        };
        [start, last + (last - start) * 0.18]
    }
}

pub(super) fn show(ui: &mut Ui, e: &Element, map: &mut super::maps::Scheme) {
    let Some(curve) = CURVES.get(e.symbol) else {
        ui.weak("No pressure curve in this dataset.");
        return;
    };
    let (title, help) = curve.description();
    let header = ui.horizontal(|ui| {
        ui.strong("Phases");
        ui.allocate_exact_size(vec2(ui.available_width(), 19.), Sense::hover())
            .0
    });
    header.response.on_hover_text(help);
    let height = (ui.clip_rect().height() * 0.31).clamp(148., 226.);
    let sense = if map.state() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let frame = Rect::from_min_max(r.min + vec2(48., 14.), r.max - vec2(8., 24.));
    if frame.width() < 80. {
        return;
    }
    let chart = Chart {
        frame,
        curve,
        range: curve.range(),
    };
    chart.draw(ui);
    if map.state() {
        chart.map_cursor(ui, &response, map);
        ui.horizontal_wrapped(|ui| {
            ui.strong(classify(e, map.temperature, map.pressure));
            ui.weak("Drag the chart to set table conditions.");
        });
    }
    let (label, ink) = if let Some(p) = response.hover_pos().filter(|&p| frame.contains(p)) {
        response.on_hover_cursor(egui::CursorIcon::Crosshair);
        (chart.probe(ui, p), ui.visuals().text_color())
    } else {
        (title.to_string(), ui.visuals().weak_text_color())
    };
    ui.painter().text(
        header.inner.left_center(),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.),
        ink,
    );
}

fn compact(x: f32) -> String {
    if x.abs() >= 100. {
        return format!("{x:.0}");
    }
    match x.abs() {
        v if v >= 10. => format!("{x:.1}"),
        v if v >= 1. => format!("{x:.2}"),
        _ => format!("{x:.3}"),
    }
    .trim_end_matches('0')
    .trim_end_matches('.')
    .to_string()
}

struct Chart<'a> {
    frame: Rect,
    curve: &'a Curve,
    range: [f32; 2],
}
impl Chart<'_> {
    fn x(&self, t: f32) -> f32 {
        egui::remap(t, self.range[0]..=self.range[1], self.frame.x_range())
    }
    fn y(&self, f: f32) -> f32 {
        self.frame.bottom() - f * self.frame.height()
    }
    fn draw(&self, ui: &Ui) {
        let p = ui.painter();
        let bg = view::plot_bg(ui);
        let colors = [
            Color32::from_rgb(117, 163, 244),
            Color32::from_rgb(77, 191, 165),
            Color32::from_rgb(244, 170, 80),
        ]
        .map(|c| bg.lerp_to_gamma(c, 0.34));
        p.rect_filled(self.frame, 0., colors[2]);
        let contour = |solid: bool| {
            (0..=INTERVALS)
                .map(|i| {
                    let f = i as f32 / INTERVALS as f32;
                    let t = if solid {
                        self.curve.solid_limit(f)
                    } else {
                        self.curve.vapor(f)
                    };
                    pos2(self.x(t), self.y(f))
                })
                .collect::<Vec<_>>()
        };
        if self.curve.source != "sub" {
            self.region(ui, contour(false), colors[1]);
        }
        if self.curve.melt > 0. || self.curve.source == "sub" {
            self.region(ui, contour(true), colors[0]);
        }
        self.axes(ui);
        self.labels(ui);
        for &(f, _) in self.endpoints() {
            let center = pos2(self.x(self.curve.vapor(f)), self.y(f));
            p.circle_filled(center, 3.8, bg);
            p.circle_stroke(center, 3.8, (1.5, ui.visuals().text_color()));
        }
    }
    fn region(&self, ui: &Ui, line: Vec<Pos2>, color: Color32) {
        let mut mesh = egui::Mesh::default();
        for (i, &p) in line.iter().enumerate() {
            mesh.colored_vertex(pos2(self.frame.left(), p.y), color);
            mesh.colored_vertex(p, color);
            if i > 0 {
                let j = 2 * i as u32;
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j + 1, j - 1);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
        ui.painter()
            .add(Shape::line(line, (1.3, ui.visuals().text_color())));
    }
    fn axes(&self, ui: &Ui) {
        let p = ui.painter();
        let ink = ui.visuals().text_color();
        let font = FontId::proportional(11.);
        let air = self.curve.fraction(AIR);
        // Prioritize the endpoints and one atmosphere, then fill with
        // powers of ten where there is room for another full tick label.
        let mut ticks = vec![0., 1.];
        for pressure in [AIR, 0.1, 1., 10., 100., 1000., 10000.] {
            let f = self.curve.fraction(pressure);
            if (0.0..1.0).contains(&f) && ticks.iter().all(|t| (self.y(*t) - self.y(f)).abs() > 18.)
            {
                ticks.push(f);
            }
        }
        for f in ticks {
            let y = self.y(f);
            let label = if f == air {
                "1 atm".into()
            } else {
                compact(self.curve.pressure(f))
            };
            p.text(
                pos2(self.frame.left() - 5., y),
                Align2::RIGHT_CENTER,
                label,
                font.clone(),
                ink,
            );
            if f == air && f > 0. {
                let path = [pos2(self.frame.left(), y), pos2(self.frame.right(), y)];
                p.extend(Shape::dashed_line(
                    &path,
                    (1., ink.gamma_multiply(0.45)),
                    4.,
                    4.,
                ));
            } else {
                p.hline(
                    self.frame.left() - 3.0..=self.frame.left() + 4.,
                    y,
                    (1., ink.gamma_multiply(0.6)),
                );
            }
        }
        p.text(
            self.frame.left_top() - vec2(5., 9.),
            Align2::RIGHT_BOTTOM,
            "kPa · log",
            font.clone(),
            ink,
        );
        let y = self.frame.bottom() + 5.;
        for f in [0., 0.5, 1.] {
            let t = egui::lerp(self.range[0]..=self.range[1], f);
            let a = if f == 0. {
                Align2::LEFT_TOP
            } else if f == 1. {
                Align2::RIGHT_TOP
            } else {
                Align2::CENTER_TOP
            };
            p.text(
                pos2(self.x(t), y),
                a,
                format!("{} K", compact(t)),
                font.clone(),
                ink,
            );
        }
    }
    fn labels(&self, ui: &Ui) {
        let left = self.frame.left();
        let right = self.frame.right();
        for (name, f) in [("Solid", 0.49), ("Liquid", 0.7), ("Gas", 0.27)] {
            let air = self.curve.fraction(AIR);
            let f = if (self.y(f) - self.y(air)).abs() < 10. {
                f + (f - air).signum() * 0.12
            } else {
                f
            };
            let a = self.x(self.curve.solid_limit(f)).max(left);
            let b = self.x(self.curve.vapor(f));
            let (lo, hi) = match name {
                "Solid" => (left, a),
                "Liquid" => (a, b),
                _ => (b, right),
            };
            let label = ui.painter().layout_no_wrap(
                name.into(),
                FontId::proportional(13.),
                ui.visuals().text_color(),
            );
            if label.size().x + 5. < hi - lo {
                let center = pos2((lo + hi) * 0.5, self.y(f));
                ui.painter().galley(
                    center - label.size() * 0.5,
                    label,
                    ui.visuals().text_color(),
                );
            }
        }
    }
    fn endpoints(&self) -> &'static [(f32, &'static str)] {
        match self.curve.source {
            "sub" => &[(1., "Triple point")],
            "fluid" if self.curve.melt > 0. => &[(0., "Triple point"), (1., "Critical point")],
            "fluid" => &[(1., "Critical point")],
            _ => &[],
        }
    }

    fn sample(&self, p: Pos2) -> (f32, f32, &'static str) {
        for &(f, name) in self.endpoints() {
            let t = self.curve.vapor(f);
            if p.distance(pos2(self.x(t), self.y(f))) < 7. {
                return (t, f, name);
            }
        }
        let f = (self.frame.bottom() - p.y) / self.frame.height();
        let vapor = self.curve.vapor(f);
        let solid = self.curve.solid_limit(f);
        if (p.x - self.x(vapor)).abs() < 4. {
            let name = if vapor <= solid {
                "Solid + gas"
            } else {
                "Liquid + gas"
            };
            return (vapor, f, name);
        }
        if solid < vapor && (p.x - self.x(solid)).abs() < 4. {
            return (solid, f, "Solid + liquid");
        }
        let t = egui::remap(p.x, self.frame.x_range(), self.range[0]..=self.range[1]);
        (t, f, self.curve.state(t, f))
    }
    fn map_cursor(&self, ui: &Ui, response: &egui::Response, map: &mut super::maps::Scheme) {
        if (response.clicked() || response.dragged())
            && let Some(p) = response.interact_pointer_pos()
        {
            let (t, f, _) = self.sample(self.frame.clamp(p));
            map.temperature = t.clamp(1., 7000.);
            map.pressure = self.curve.pressure(f).clamp(0.1, 20000.);
            ui.ctx().request_repaint();
        }
        let selected = pos2(
            self.x(map.temperature),
            self.y(self.curve.fraction(map.pressure)),
        );
        if self.frame.contains(selected) {
            ui.painter().circle_filled(selected, 4., Color32::WHITE);
            ui.painter()
                .circle_stroke(selected, 4., (2., Color32::BLACK));
        }
    }
    fn probe(&self, ui: &Ui, p: Pos2) -> String {
        let (t, f, state) = self.sample(p);
        let kpa = self.curve.pressure(f);
        let cross = ui.visuals().text_color();
        ui.painter()
            .hline(self.frame.x_range(), self.y(f), (1., cross));
        ui.painter()
            .vline(self.x(t), self.frame.y_range(), (1., cross));
        format!("≈ {state}   {} K  ·  {} kPa", compact(t), compact(kpa))
    }
}

pub(super) fn classify(e: &Element, t: f32, p: f32) -> &'static str {
    if let Some(c) = CURVES.get(e.symbol) {
        if (c.low..=c.high).contains(&p) {
            return c.state(t, c.fraction(p));
        }
        if c.source == "fluid" && p > c.high && t > c.vapor(1.) {
            return "Supercritical";
        }
    }
    if (p - AIR).abs() < 0.01 {
        if matches!(e.symbol, "C" | "As") {
            return if t >= e.properties[5].parse().unwrap_or(f32::INFINITY) {
                "Gas"
            } else {
                "Solid"
            };
        }
        if let (Ok(m), Ok(b)) = (
            e.properties[4].parse::<f32>(),
            e.properties[5].parse::<f32>(),
        ) {
            if t >= b {
                return "Gas";
            }
            return if t < m && e.symbol != "He" {
                "Solid"
            } else {
                "Liquid"
            };
        }
        if (t - 298.15).abs() < 0.01 && matches!(e.state, "Solid" | "Liquid" | "Gas") {
            return e.state;
        }
    }
    "Unknown"
}

#[cfg(test)]
mod tests {
    use super::super::ELEMENTS;
    use super::*;

    #[test]
    fn curves_are_bounded_increasing_and_only_for_supported_elements() {
        assert_eq!(CURVES.len(), 91);
        assert_eq!(
            CURVES.len(),
            include_str!("phase/curves.tsv").lines().count()
        );
        assert!(!CURVES.contains_key("Og"));
        for (&symbol, c) in CURVES.iter() {
            assert!(ELEMENTS.iter().any(|e| e.symbol == symbol));
            assert!(matches!(
                c.source,
                "sub" | "fit" | "fluid" | "latent" | "nist"
            ));
            assert!(c.low > 0. && c.low < c.high);
            assert!(c.temperatures.windows(2).all(|p| p[0] > 0. && p[0] < p[1]));
            let [start, end] = c.range();
            assert!(start >= 0. && end.is_finite());
            for step in 0..=100 {
                let f = step as f32 / 100.;
                assert!((c.fraction(c.pressure(f)) - f).abs() < 1e-5);
                assert!(c.solid_limit(f) <= c.vapor(f));
                assert!(start <= c.vapor(f) && c.vapor(f) < end);
            }
        }
    }

    #[test]
    fn representative_normal_boiling_points_and_pressure_dependence() {
        for (symbol, expected, tolerance) in [
            ("Fe", 3134., 4.),
            ("O", 90.19, 0.03),
            ("N", 77.35, 0.03),
            ("Hg", 629.88, 0.1),
        ] {
            let c = &CURVES[symbol];
            assert!(
                (c.vapor(c.fraction(AIR)) - expected).abs() < tolerance,
                "{symbol}"
            );
        }
        let o = &CURVES["O"];
        assert_eq!(o.state(45., o.fraction(AIR)), "Solid");
        assert_eq!(o.state(100., o.fraction(AIR)), "Gas");
        assert_eq!(o.state(100., o.fraction(1000.)), "Liquid");
        assert!(o.solid_limit(1.) > o.solid_limit(0.));
    }

    #[test]
    fn sublimation_and_helium_have_no_spurious_phase_band() {
        for symbol in ["C", "As"] {
            let c = &CURVES[symbol];
            for f in [0., 0.5, 1.] {
                assert_eq!(c.state(c.vapor(f) - 1., f), "Solid");
                assert_eq!(c.state(c.vapor(f) + 1., f), "Gas");
            }
        }
        let c = &CURVES["He"];
        assert_eq!(c.state(3., c.fraction(AIR)), "Liquid");
        assert_eq!(c.state(5., c.fraction(AIR)), "Gas");
    }

    #[test]
    fn hover_identifies_saturation_lines_and_endpoints() {
        let curve = &CURVES["O"];
        let chart = Chart {
            frame: Rect::from_min_max(Pos2::ZERO, pos2(300., 150.)),
            curve,
            range: curve.range(),
        };
        for (f, expected) in [
            (0., "Triple point"),
            (0.5, "Liquid + gas"),
            (1., "Critical point"),
        ] {
            let p = pos2(chart.x(curve.vapor(f)), chart.y(f));
            assert_eq!(chart.sample(p).2, expected);
        }
        assert_eq!(
            chart
                .sample(pos2(chart.x(curve.solid_limit(0.5)), chart.y(0.5)))
                .2,
            "Solid + liquid"
        );
    }
}

#[cfg(test)]
#[test]
fn whole_table_reports_critical_limits_and_unknowns() {
    let oxygen = &super::ELEMENTS[7];
    assert_eq!(classify(oxygen, 80., AIR), "Liquid");
    assert_eq!(classify(oxygen, 300., 6000.), "Supercritical");
    assert_eq!(classify(&super::ELEMENTS[117], 300., 6000.), "Unknown");
}
