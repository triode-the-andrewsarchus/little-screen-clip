//! The same outlines, leads and terminals drive the editing canvas and SVG.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Circuit {
    Resistor,
    IecResistor,
    Battery,
    And,
    Or,
    InverterContact,
}

pub struct Symbol {
    pub body: Vec<(f64, f64)>,
    pub strokes: Vec<Vec<(f64, f64)>>,
}

impl Circuit {
    pub fn name(self) -> &'static str {
        match self {
            Self::Resistor => "mxgraph.electrical.resistors.resistor_2",
            Self::IecResistor => "mxgraph.electrical.resistors.resistor_1",
            Self::Battery => "mxgraph.electrical.miscellaneous.monocell_battery",
            Self::And => "mxgraph.electrical.logic_gates.and",
            Self::Or => "mxgraph.electrical.logic_gates.or",
            Self::InverterContact => "mxgraph.electrical.logic_gates.inverting_contact",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        use Circuit::*;
        [Resistor, IecResistor, Battery, And, Or, InverterContact]
            .into_iter()
            .find(|symbol| symbol.name() == name)
    }

    /// An open stroke (e.g. a resistor) must never pick up a fill color.
    pub(super) fn paths(self, rect: Rect) -> Paths {
        let symbol = self.draw(rect, IDENTITY);
        let outline = if symbol.body.is_empty() {
            String::new()
        } else {
            polygon_path(&symbol.body)
        };
        Paths::with(
            outline,
            symbol
                .strokes
                .iter()
                .map(|points| polyline_path(points))
                .collect(),
        )
    }

    /// Draw in upright coordinates, then rotate or reflect leads with the body.
    pub(super) fn draw(self, rect: Rect, transform: Matrix) -> Symbol {
        let point = |x, y| {
            crate::ir::transform_point(transform, rect.x + rect.width * x, rect.y + rect.height * y)
        };
        let lead = |left, right, y| vec![point(left, y), point(right, y)];
        let plate = |left, right, top, bottom| {
            vec![
                point(left, top),
                point(right, top),
                point(right, bottom),
                point(left, bottom),
            ]
        };
        let mut body = Vec::new();
        let mut strokes = Vec::new();
        match self {
            Self::Resistor => {
                let mut wire = lead(0.0, 0.18, 0.5);
                for i in 0..8 {
                    wire.push(point(0.22 + f64::from(i) * 0.08, f64::from(i % 2)));
                }
                wire.extend(lead(0.82, 1.0, 0.5));
                strokes.push(wire);
            }
            Self::IecResistor => {
                body = plate(0.2, 0.8, 0.0, 1.0);
                strokes.extend([lead(0.0, 0.2, 0.5), lead(0.8, 1.0, 0.5)]);
            }
            Self::Battery => {
                body = plate(0.41, 0.49, 0.25, 0.75);
                strokes.extend([
                    lead(0.0, 0.41, 0.5),
                    vec![point(0.55, 0.0), point(0.55, 1.0)],
                    lead(0.55, 1.0, 0.5),
                ]);
            }
            Self::InverterContact => {
                for i in 0..32 {
                    let (sin, cos) = (PI * f64::from(i) / 16.).sin_cos();
                    body.push(point(0.5 + 0.5 * cos, 0.5 + 0.5 * sin));
                }
            }
            Self::And | Self::Or => {
                let inputs = [(0.165, 0.20), (0.835, 0.20)];
                strokes.extend(inputs.map(|(y, x)| lead(0., x, y)));
                strokes.push(lead(0.8, 1.0, 0.5));
                body = gate(self, point);
            }
        }
        Symbol { body, strokes }
    }
}

fn gate(kind: Circuit, point: impl Fn(f64, f64) -> (f64, f64)) -> Vec<(f64, f64)> {
    let mut points = Vec::new();
    if kind == Circuit::And {
        points.push(point(0.2, 0.0));
        for i in -12..=12 {
            let (sin, cos) = (PI * f64::from(i) / 24.).sin_cos();
            points.push(point(0.5 + 0.3 * cos, 0.5 + 0.5 * sin));
        }
        points.push(point(0.2, 1.0));
    } else {
        // Two symmetric curves meet at the output. The concave back
        // intersects each input lead at one fifth of the width.
        for i in -12..=12 {
            let t = 1.0 - f64::from(i).abs() / 12.0;
            let x = 0.4 + t * (0.52 - 0.12 * t);
            let y = 0.5 * t * t;
            points.push(point(x, if i < 0 { y } else { 1.0 - y }));
        }
        for i in (0..=12).rev() {
            let t = f64::from(i) / 12.0;
            points.push(point(0.15 + 0.36 * t * (1. - t), t));
        }
    }
    points
}
