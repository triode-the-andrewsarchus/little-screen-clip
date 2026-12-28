//! Small, theme-aware keys for comparing diagram families while the full
//! native preview of the highlighted example loads.
use super::*;
use egui::{Painter, Pos2, Shape};

struct KeyArt<'a> {
    paint: &'a Painter,
    origin: Pos2,
    scale: f32,
    tones: [Color32; 4],
}

pub(super) fn draw(ui: &Ui, paint: &Painter, r: Rect, name: &str, c: &WorkbenchColors) {
    let scale = (r.width() / 108.).min(r.height() / 44.).max(0.01);
    let art = KeyArt {
        paint,
        scale,
        origin: r.center() - vec2(54., 22.) * scale,
        tones: [c.text_secondary, c.accent, c.success, c.warning],
    };
    match name {
        "Datagram" => {
            for (y, widths) in [
                (4., [21., 35., 34.]),
                (17., [41., 24., 25.]),
                (30., [21., 41., 28.]),
            ] {
                let mut x = 7.;
                for (i, w) in widths.into_iter().enumerate() {
                    art.bar(x, y, w, 10., 1 + i);
                    x += w + 2.;
                }
            }
        }
        "Disk usage" => {
            art.bar(12., 3., 36., 37., 1);
            art.bar(50., 3., 47., 16., 2);
            art.bar(50., 21., 20., 19., 3);
            art.bar(72., 21., 25., 19., 0);
        }
        "Radii" => {
            for (x, rx, ry, tone) in [(18., 12., 12., 1), (54., 18., 9., 3), (91., 11., 11., 2)] {
                let center = art.point(x, 19.);
                let radius = vec2(rx, ry) * scale;
                let color = art.tones[tone];
                paint.add(Shape::ellipse_filled(
                    center,
                    radius,
                    color.gamma_multiply(0.2),
                ));
                paint.add(Shape::ellipse_stroke(center, radius, (1.5, color)));
                art.path(&[[x - 6., 38.], [x + 6., 38.]], tone);
            }
        }
        "Pie" => art.pie(),
        "Product comparison" => art.radar(),
        "Network" => art.network(),
        "Delivery" | "Release and rollback" => art.shapes(),
        "Blank whiteboard" => art.paper(),
        "Connected shapes" => art.shapes(),
        "Publishing board" => {
            for (x, y, tone) in [(3., 9., 1), (30., 9., 0), (50., 25., 3), (84., 9., 2)] {
                art.bar(x, y, 21., 13., tone);
                art.path(&[[x + 5., y + 6.5], [x + 16., y + 6.5]], tone);
            }
        }
        "Workshop hours" => {
            for (i, (width, plan)) in [(44., 56.), (60., 49.), (85., 72.), (39., 50.), (64., 64.)]
                .into_iter()
                .enumerate()
            {
                let y = 4. + i as f32 * 8.;
                art.bar(8., y, width, 5., 1);
                art.dot(plan + 8., y + 2.5, 3., 3);
            }
        }
        "Forecast range" => {
            for (i, (low, high)) in [
                (34., 22.),
                (29., 16.),
                (24., 8.),
                (21., 4.),
                (25., 9.),
                (31., 18.),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 8. + i as f32 * 16.;
                art.bar(x, high, 12., low - high, 1);
                art.dot(x + 6., (high + low) / 2., 2.5, 3);
            }
        }
        "Quadrants" => art.quadrants(),
        "Energy flows" => art.ribbons(),
        "Mind map" => art.tree(),
        "Git history" => art.history(),
        "Throughput" | "Latency" | "Scatter plot" | "Bars and targets" | "Area and line" => {
            art.chart(name)
        }
        "States" | "Decision" | "Order routing" => art.states(),
        "Activity" | "Dispatch" => art.activity(),
        "C4" | "C4 model" | "Use cases" => art.actor(name == "Use cases"),
        "Verilog" | "VHDL component" | "VHDL" | "Stream adapter" | "Audio interfaces" => {
            art.ports(name)
        }
        "Microphone" | "TRS insert" | "Sensor loom" | "Peripheral power" => art.wiring(ui, name),
        "Sequence" | "Request" | "Nested calls" => art.messages(name == "Nested calls"),
        "Serial transfer" | "Logic gates" => art.waves(name == "Logic gates"),
        "Gantt" | "Timeline" | "Journey" | "XY chart" => art.time(name),
        _ => art.blocks(name),
    }
}

impl KeyArt<'_> {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    fn path(&self, coordinates: &[[f32; 2]], tone: usize) {
        let points = coordinates.iter().map(|&[x, y]| self.point(x, y)).collect();
        self.paint.add(Shape::line(points, (1.7, self.tones[tone])));
    }

    fn dot(&self, x: f32, y: f32, r: f32, tone: usize) {
        self.paint
            .circle_filled(self.point(x, y), r * self.scale, self.tones[tone]);
    }

    fn bar(&self, x: f32, y: f32, w: f32, h: f32, tone: usize) {
        let rect = Rect::from_min_size(self.point(x, y), vec2(w, h) * self.scale);
        let color = self.tones[tone];
        let alpha = if h < 7. || w < 7. { 0.85 } else { 0.22 };
        self.paint.rect(
            rect,
            2.,
            color.gamma_multiply(alpha),
            (1.4, color),
            StrokeKind::Inside,
        );
    }

    fn radar(&self) {
        let angles = |i: usize, r: f32| {
            let angle = i as f32 * std::f32::consts::TAU / 6.;
            [54. + r * angle.sin(), 22. - r * angle.cos()]
        };
        for i in 0..6 {
            self.path(&[[54., 22.], angles(i, 20.)], 0);
        }
        for (radii, tone) in [
            ([20.; 6], 0),
            ([16., 12., 9., 15., 19., 12.], 1),
            ([8., 17., 16., 7., 9., 17.], 2),
        ] {
            let pts: [_; 7] = std::array::from_fn(|i| angles(i, radii[i % 6]));
            self.path(&pts, tone);
        }
    }

    fn network(&self) {
        let a = [14., 22.];
        let b = [52., 6.];
        let c = [52., 38.];
        let d = [94., 22.];
        self.path(&[a, b, d, c, a], 0);
        self.path(&[b, c], 0);
        for ([x, y], tone) in [(a, 1), (b, 2), (c, 3), (d, 1)] {
            self.dot(x, y, 5., tone);
        }
    }

    fn paper(&self) {
        self.bar(24., 2., 60., 40., 0);
        self.path(&[[45., 22.], [63., 22.]], 1);
        self.path(&[[54., 13.], [54., 31.]], 1);
    }

    fn shapes(&self) {
        self.bar(10., 10., 26., 24., 1);
        self.paint.arrow(
            self.point(37., 22.),
            vec2(28., 0.) * self.scale,
            (1.8, self.tones[0]),
        );
        self.paint.add(Shape::ellipse_stroke(
            self.point(84., 22.),
            vec2(16., 12.) * self.scale,
            (2., self.tones[2]),
        ));
    }

    fn chart(&self, name: &str) {
        let plot = Rect::from_min_max(self.point(18., 5.), self.point(90., 38.));
        let kind = match name {
            "Scatter plot" => "circle",
            "Area and line" => "area",
            _ => "bar",
        };
        chart::paint_mark(self.paint, plot, self.tones[1], kind);
        if matches!(name, "Bars and targets" | "Area and line") {
            chart::paint_mark(
                self.paint,
                plot.shrink2(vec2(0., 6. * self.scale)),
                self.tones[3],
                "line",
            );
        } else if kind == "circle" {
            for (x, y) in [(28., 14.), (47., 21.), (67., 10.), (86., 18.)] {
                self.dot(x, y, 3., 2);
            }
        }
    }

    fn history(&self) {
        self.path(&[[7., 30.], [101., 30.]], 1);
        self.path(&[[23., 30.], [42., 11.], [68., 11.], [87., 30.]], 2);
        for x in [7., 23., 57., 87., 101.] {
            self.dot(x, 30., 4., 1);
        }
        for x in [42., 68.] {
            self.dot(x, 11., 4., 2);
        }
    }

    fn tree(&self) {
        for (x, dir) in [(43., -1.), (65., 1.)] {
            for (y, tone) in [(7., 2), (22., 1), (37., 3)] {
                self.path(&[[x, 22.], [x + 14. * dir, y], [x + 28. * dir, y]], tone);
                self.dot(x + 28. * dir, y, 4.5, tone);
            }
        }
        self.bar(43., 14., 22., 16., 1);
    }

    fn pie(&self) {
        let mut start = 0.;
        for (end, tone) in [(0.45, 1), (0.79, 2), (1., 3)] {
            let mut pts = vec![self.point(54., 22.)];
            for n in 0..=20 {
                let t = std::f32::consts::TAU * egui::lerp(start..=end, n as f32 / 20.);
                pts.push(self.point(54. + t.sin() * 19., 22. - t.cos() * 19.));
            }
            self.paint.add(Shape::convex_polygon(
                pts,
                self.tones[tone].gamma_multiply(0.8),
                Stroke::NONE,
            ));
            start = end;
        }
    }

    fn quadrants(&self) {
        self.path(&[[14., 22.], [94., 22.]], 0);
        self.path(&[[54., 2.], [54., 42.]], 0);
        for (x, y, tone) in [
            (30., 28., 3),
            (41., 35., 1),
            (83., 32., 1),
            (74., 7., 2),
            (28., 11., 2),
            (66., 14., 2),
        ] {
            self.dot(x, y, 3.2, tone);
        }
    }

    fn ribbons(&self) {
        for (a, z, w, tone) in [(6., 12., 10., 1), (19., 22., 5., 3), (32., 30., 8., 2)] {
            let mut pts = Vec::new();
            for i in 0..=24 {
                let x = i as f32 / 24.;
                let y = if x < 0.5 {
                    egui::lerp(a..=z, x * 2.)
                } else {
                    egui::lerp(z..=a, (x - 0.5) * 2.)
                };
                pts.push(self.point(16. + 76. * x, y + 2.));
            }
            self.paint.add(Shape::line(
                pts,
                (w * self.scale, self.tones[tone].gamma_multiply(0.55)),
            ));
        }
        for (x, tone) in [(12., 1), (51., 2), (91., 3)] {
            self.bar(x, 2., 5., 40., tone);
        }
    }

    fn activity(&self) {
        self.dot(8., 22., 5., 0);
        self.path(
            &[
                [13., 22.],
                [37., 22.],
                [57., 8.],
                [88., 8.],
                [88., 36.],
                [57., 36.],
                [37., 22.],
            ],
            0,
        );
        self.bar(17., 14., 16., 16., 1);
        self.bar(55., 2., 20., 13., 2);
        self.bar(55., 30., 20., 13., 3);
        self.path(&[[88., 22.], [100., 22.]], 0);
        self.dot(100., 22., 3.6, 0);
        self.paint
            .circle_stroke(self.point(100., 22.), 6. * self.scale, (1.4, self.tones[0]));
    }

    fn actor(&self, use_cases: bool) {
        self.dot(17., 9., 6., 1);
        for path in [
            [[6., 18.], [17., 18.], [28., 18.]],
            [[17., 14.], [17., 26.], [9., 37.]],
            [[17., 20.], [17., 26.], [25., 37.]],
        ] {
            self.path(&path, 1);
        }
        if use_cases {
            for (y, tone) in [(11., 2), (33., 3)] {
                self.path(&[[27., 20.], [55., y]], 0);
                self.paint.add(Shape::ellipse_stroke(
                    self.point(74., y),
                    vec2(20., 9.) * self.scale,
                    (1.8, self.tones[tone]),
                ));
            }
        } else {
            self.paint.arrow(
                self.point(32., 22.),
                vec2(24., 0.) * self.scale,
                (1.6, self.tones[0]),
            );
            self.bar(57., 6., 42., 32., 2);
            self.bar(65., 14., 26., 5., 2);
            self.bar(65., 23., 17., 4., 2);
        }
    }

    fn ports(&self, name: &str) {
        let tone = match name {
            "VHDL component" => 3,
            "VHDL" | "Audio interfaces" => 2,
            "Stream adapter" => 0,
            _ => 1,
        };
        self.bar(30., 3., 48., 38., tone);
        if !matches!(name, "VHDL component" | "Audio interfaces") {
            self.path(&[[30., 6.], [36., 10.], [30., 14.]], tone);
        }
        for y in [10., 22., 34.] {
            self.path(&[[10., y], [30., y]], 0);
            self.dot(10., y, 2.5, tone);
        }
        for y in [15., 29.] {
            self.path(&[[78., y], [98., y]], 0);
            self.dot(98., y, 2.5, tone);
        }
        let text = match name {
            "VHDL component" => "16",
            "VHDL" => "8",
            "Stream adapter" => "RX/TX",
            "Audio interfaces" => "PCM",
            _ => "W",
        };
        self.paint.text(
            self.point(54., 22.),
            Align2::CENTER_CENTER,
            text,
            FontId::monospace(13. * self.scale),
            self.tones[tone],
        );
    }

    fn wiring(&self, ui: &Ui, name: &str) {
        use crate::harness::faces;
        use clip_harness::{catalog::find_connector, model::Gender};
        let connector = |id, x, y, w, gender| {
            if let Some(def) = find_connector(id) {
                let area = Rect::from_center_size(self.point(x, y), Vec2::splat(w * self.scale));
                faces::thumbnail(ui, area, def, gender);
            }
        };
        match name {
            "TRS insert" => {
                for (y, tone) in [(11., 1), (33., 3)] {
                    self.path(&[[32., 22.], [47., 22.], [64., y], [82., y]], tone);
                    connector("ts", 90., y, 21., Gender::Plug);
                }
                connector("trs", 20., 22., 36., Gender::Plug);
            }
            "Sensor loom" => {
                self.bar(7., 10., 22., 24., 1);
                for (y, tone) in [(9., 2), (35., 3)] {
                    self.path(&[[29., 21.], [49., 21.], [49., y], [82., y]], tone);
                    self.bar(82., y - 7., 20., 14., tone);
                }
                self.dot(49., 21., 4., 0);
            }
            _ => {
                let power = name == "Peripheral power";
                let id = if power { "molex_4" } else { "xlr_3" };
                let count = if power { 4 } else { 3 };
                for n in 0..count {
                    let y = 22. + (n as f32 - (count - 1) as f32 * 0.5) * 4.;
                    self.path(&[[34., y], [74., if power { 44. - y } else { y }]], n);
                }
                connector(id, 20., 22., 39., Gender::Receptacle);
                connector(id, 88., 22., 39., Gender::Plug);
            }
        }
    }

    fn messages(&self, nested: bool) {
        if nested {
            self.bar(50., 13., 8., 28., 2);
            self.bar(93., 22., 8., 13., 3);
        }
        for x in [11., 54., 97.] {
            self.path(&[[x, 10.], [x, 41.]], 0);
            self.bar(x - 9., 2., 18., 8., 1);
        }
        for (x, z, y, tone) in [(11., 54., 17., 1), (54., 97., 25., 2), (97., 11., 36., 3)] {
            let from = self.point(x, y);
            self.paint
                .arrow(from, self.point(z, y) - from, (1.7, self.tones[tone]));
        }
    }

    fn states(&self) {
        self.path(
            &[
                [11., 22.],
                [25., 22.],
                [40., 9.],
                [68., 9.],
                [83., 22.],
                [98., 22.],
            ],
            0,
        );
        self.path(&[[25., 22.], [40., 35.], [68., 35.], [83., 22.]], 0);
        self.dot(10., 22., 5., 1);
        self.dot(98., 22., 5., 2);
        self.bar(39., 3., 30., 12., 1);
        self.bar(39., 29., 30., 12., 3);
    }

    fn time(&self, name: &str) {
        match name {
            "Gantt" => {
                for (x, y, w, tone) in [
                    (10., 6., 30., 1),
                    (26., 14., 35., 2),
                    (56., 22., 22., 1),
                    (70., 30., 25., 3),
                ] {
                    self.bar(x, y, w, 6., tone);
                }
            }
            "XY chart" => {
                for (i, height) in [14., 32., 20., 26., 18.].into_iter().enumerate() {
                    self.bar(11. + 18. * i as f32, 40. - height, 11., height, 1);
                }
                self.path(
                    &[[15., 31.], [34., 25.], [52., 28.], [71., 16.], [89., 6.]],
                    3,
                );
            }
            "Timeline" => {
                self.path(&[[6., 22.], [102., 22.]], 0);
                for (x, y, tone) in [(18., 3., 1), (42., 30., 2), (66., 3., 1), (90., 30., 3)] {
                    self.dot(x, 22., 3., tone);
                    self.bar(x - 9., y, 18., 10., tone);
                }
            }
            _ => {
                let steps = [[10., 30.], [31., 10.], [54., 25.], [77., 16.], [98., 9.]];
                self.path(&steps, 0);
                for [x, y] in steps {
                    self.dot(x, y, 4.5, if y > 20. { 3 } else { 2 });
                }
            }
        }
    }

    fn waves(&self, logic: bool) {
        if logic {
            self.path(&[[10., 10.], [35., 10.], [35., 18.], [51., 18.]], 2);
            self.path(&[[10., 34.], [35., 34.], [35., 26.], [51., 26.]], 3);
            self.bar(51., 12., 24., 20., 1);
            self.path(&[[75., 22.], [98., 22.]], 1);
            self.dot(10., 10., 3., 2);
            self.dot(10., 34., 3., 3);
        } else {
            for x in [8., 30., 52., 74.] {
                self.path(
                    &[
                        [x, 16.],
                        [x + 11., 16.],
                        [x + 11., 5.],
                        [x + 22., 5.],
                        [x + 22., 16.],
                    ],
                    1,
                );
            }
            self.path(
                &[
                    [8., 38.],
                    [24., 38.],
                    [24., 25.],
                    [68., 25.],
                    [68., 38.],
                    [96., 38.],
                ],
                2,
            );
        }
    }

    fn blocks(&self, name: &str) {
        match name {
            "Kanban" | "Two racks" | "Server" => {
                for (n, tone) in [1, 3, 2].into_iter().enumerate() {
                    let x = 15. + 27. * n as f32;
                    self.bar(x, 4., 23., 36., 0);
                    for j in 0..=n {
                        self.bar(x + 4., 8. + j as f32 * 10., 15., 6., tone);
                    }
                }
            }
            "Shared fields" => {
                self.path(&[[31., 22.], [78., 22.]], 0);
                for x in [8., 69.] {
                    self.bar(x, 6., 30., 32., 1);
                    self.bar(x, 6., 30., 6., 1);
                    self.bar(x + 4., 16., 22., 4., 2);
                    self.bar(x + 4., 24., 22., 4., 2);
                }
                self.dot(54., 22., 5., 2);
            }
            "Requirements" => {
                for (y, tone) in [(3., 2), (24., 3)] {
                    self.path(&[[39., y + 8.], [54., y + 8.], [54., 22.], [70., 22.]], 0);
                    self.bar(8., y, 31., 16., tone);
                    self.path(&[[18., y + 8.], [22., y + 12.], [29., y + 4.]], tone);
                }
                self.bar(70., 8., 31., 28., 1);
                self.bar(70., 8., 31., 6., 1);
            }
            "Classes" | "Entities" | "Tables" | "People" | "Checkout classes"
            | "Checkout entities" | "Checkout model" => {
                self.path(&[[43., 17.], [54., 17.], [54., 28.], [65., 28.]], 0);
                for (x, y, tone) in [(8., 3., 1), (65., 11., 2)] {
                    self.bar(x, y, 35., 29., tone);
                    self.bar(x, y, 35., 6., tone);
                    for dy in [13., 19.] {
                        self.path(&[[x + 5., y + dy], [x + 24., y + dy]], tone);
                    }
                }
            }
            "Block diagram" | "Control register" | "Header" | "IPv4" => {
                for (x, y, w, tone) in [
                    (11., 6., 18., 1),
                    (31., 6., 44., 2),
                    (77., 6., 20., 1),
                    (11., 23., 47., 3),
                    (60., 23., 37., 1),
                ] {
                    self.bar(x, y, w, 15., tone);
                }
            }
            "Service topology" | "Components" | "Containers" | "Groups" => {
                self.bar(36., 3., 66., 38., 0);
                self.path(
                    &[[22., 22.], [48., 22.], [67., 22.], [76., 13.], [84., 13.]],
                    0,
                );
                self.path(&[[67., 22.], [76., 31.], [84., 31.]], 0);
                self.bar(6., 14., 16., 16., 1);
                self.bar(48., 14., 17., 16., 1);
                self.bar(80., 7., 12., 12., 2);
                self.bar(80., 25., 12., 12., 3);
            }
            _ => {
                for (x, tone) in [(5., 1), (43., 2), (81., 3)] {
                    self.bar(x, 13., 22., 18., tone);
                    if x < 80. {
                        self.paint.arrow(
                            self.point(x + 22., 22.),
                            vec2(15., 0.) * self.scale,
                            (1.6, self.tones[0]),
                        );
                    }
                }
            }
        }
    }
}
