//! Analytic emissive masks. Coordinates are continuous logical pixels.
//! A diamond display shares each corner between four adjacent samples.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Panel {
    #[default]
    Stripe,
    Bgr,
    Diamond,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Emitter {
    pub channel: usize,
    pub center: [f64; 2],
    pub edge: f64,
}

impl Panel {
    pub fn pitch_um(self) -> f64 {
        match self {
            Self::Diamond => 25400. / 441.,
            _ => 297.,
        }
    }

    /// Signed distance in approximate pixel units. Positive inside.
    pub fn emitter(self, x: f64, y: f64, fill: f64) -> Emitter {
        let (u, v) = (x.floor(), y.floor());
        let (a, b) = (x - u, y - v);
        if self != Self::Diamond {
            let column = (a * 3.).floor().min(2.) as usize;
            let dx = (a * 3. - column as f64 - 0.5).abs();
            let dy = (b - 0.5).abs();
            return Emitter {
                channel: if self == Self::Bgr {
                    2 - column
                } else {
                    column
                },
                center: [u + 0.5, v + 0.5],
                edge: ((0.5 * fill - dx) / 3.).min(0.5 * fill - dy),
            };
        }
        let (cx, cy) = (x.round(), y.round());
        let blue = (cx as i64 + cy as i64).rem_euclid(2) == 1;
        let d = if blue { 0.49 } else { 0.40 };
        let diamond =
            (d * fill - (x - cx).abs() - (y - cy).abs()) * std::f64::consts::FRAC_1_SQRT_2;
        let green = (fill - ((a - 0.5) / 0.21).hypot((b - 0.5) / 0.31)) * 0.21;
        if green > diamond {
            Emitter {
                channel: 1,
                center: [u + 0.5, v + 0.5],
                edge: green,
            }
        } else {
            Emitter {
                channel: if blue { 2 } else { 0 },
                center: [cx, cy],
                edge: diamond,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_pixel_stripes_and_two_by_two_diamond_cell() {
        for i in 0..3 {
            let x = (i as f64 + 0.5) / 3.;
            assert_eq!(Panel::Stripe.emitter(x, 0.5, 0.9).channel, i);
            assert_eq!(Panel::Bgr.emitter(x, 0.5, 0.9).channel, 2 - i);
        }
        let mut counts = [0; 3];
        for y in [0., 1.] {
            for x in [0., 1.] {
                for offset in [0., 0.5] {
                    let e = Panel::Diamond.emitter(x + offset, y + offset, 1.);
                    assert!(e.edge > 0.);
                    counts[e.channel] += 1;
                }
            }
        }
        assert_eq!(counts, [2, 4, 2]);
        assert!(Panel::Stripe.emitter(1. / 3., 0.5, 0.9).edge < 0.);
    }
}
