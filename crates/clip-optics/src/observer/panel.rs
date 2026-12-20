//! Analytic emissive masks. Coordinates are continuous logical pixels.
//! A diamond display shares each corner between four adjacent samples.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Panel {
    #[default]
    Stripe,
    Bgr,
    Diamond,
    Quattron,
    Wrgb,
    Shadow,
    Slot,
    Grille,
    Green,
    Amber,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Emitter {
    /// Red, green and blue use indices 0–2. Index 3 drives yellow or white.
    pub channel: usize,
    pub center: [f64; 2],
    pub edge: f64,
}

impl Panel {
    pub fn pitch_um(self) -> f64 {
        match self {
            Self::Diamond => 25400. / 441.,
            Self::Quattron => 600.,
            Self::Wrgb => 315.,
            Self::Shadow => 250. * 3f64.sqrt() / 2.,
            Self::Slot => 280.,
            Self::Grille => 240.,
            Self::Green | Self::Amber => 300.,
            _ => 297.,
        }
    }

    pub fn crt(self) -> bool {
        matches!(
            self,
            Self::Shadow | Self::Slot | Self::Grille | Self::Amber | Self::Green
        )
    }

    /// Split a linear RGB drive among emitters. The fourth primary is
    /// an additive display approximation, not a spectral calibration.
    pub fn light(self, channel: usize, rgb: [f32; 3], mix: f32) -> [f32; 3] {
        let [r, g, b] = rgb;
        if matches!(self, Self::Green | Self::Amber) {
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let tint = if self == Self::Green {
                [0.04, 1., 0.12]
            } else {
                [1., 0.43, 0.025]
            };
            return tint.map(|v| v * luma);
        }
        let amount = mix.clamp(0., 1.);
        let extra = match self {
            Self::Quattron => [r.min(g) * amount, r.min(g) * amount, 0.],
            Self::Wrgb => [r.min(g).min(b) * amount; 3],
            _ => [0.; 3],
        };
        if channel == 3 {
            return extra;
        }
        let mut result = [0.; 3];
        result[channel] = rgb[channel] - extra[channel];
        result
    }

    /// Signed distance in approximate pixel units. Positive inside.
    pub fn emitter(self, x: f64, y: f64, fill: f64) -> Emitter {
        if self.crt() {
            return phosphor(self, x, y, fill);
        }
        let (u, v) = (x.floor(), y.floor());
        let (a, b) = (x - u, y - v);
        if self == Self::Quattron {
            // Approximate Sharp's illustrated wide R/B and narrow G/Y
            // electrodes, with a horizontal division and central seam.
            let (channel, mid, half) = match a {
                a if a < 0.30 => (0, 0.15, 0.15),
                a if a < 0.50 => (1, 0.40, 0.10),
                a if a < 0.80 => (2, 0.65, 0.15),
                _ => (3, 0.90, 0.10),
            };
            let dx = (a - mid).abs();
            let dy = (b - 0.5).abs();
            return Emitter {
                channel,
                center: [u + 0.5, v + 0.5],
                edge: (half * fill - dx)
                    .min(0.5 * fill - dy)
                    .min(dx - 0.008)
                    .min(dy - 0.032),
            };
        }
        if self != Self::Diamond {
            let order: &[usize] = match self {
                Self::Bgr => &[2, 1, 0],
                Self::Wrgb => &[0, 3, 2, 1],
                _ => &[0, 1, 2],
            };
            let n = order.len() as f64;
            let column = ((a * n) as usize).min(order.len() - 1);
            let dx = (a * n - column as f64 - 0.5).abs();
            let dy = (b - 0.5).abs();
            return Emitter {
                channel: order[column],
                center: [u + 0.5, v + 0.5],
                edge: ((0.5 * fill - dx) / n).min(0.5 * fill - dy),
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

// One mask unit is the horizontal repeat of a color. Delta dots are
// spaced 2/3 apart, with alternating rows offset by half a dot spacing.
fn phosphor(panel: Panel, x: f64, y: f64, fill: f64) -> Emitter {
    let center = [x, y.floor() + 0.5];
    if panel == Panel::Shadow {
        let row = (y * 3f64.sqrt()).floor();
        let mut nearest = Emitter {
            channel: 0,
            center,
            edge: f64::NEG_INFINITY,
        };
        for j in [row, row + 1.] {
            let offset = j.rem_euclid(2.);
            let i = 2. * ((3. * x - offset) * 0.5).round() + offset;
            let edge = fill / 3. - (x - i / 3.).hypot(y - j / 3f64.sqrt());
            if edge > nearest.edge {
                nearest.edge = edge;
                nearest.channel = i.rem_euclid(3.) as usize;
            }
        }
        return nearest;
    }
    let column = (3. * x).floor();
    let dx = ((3. * x - column - 0.5).abs() - 0.5 * fill) / 3.;
    let edge = match panel {
        Panel::Grille => -dx,
        Panel::Slot => {
            let phase = x.floor().rem_euclid(2.) * 0.5;
            let dy = ((y + phase).rem_euclid(1.) - 0.5).abs() - 0.5 * fill;
            let radius = 0.09 * fill;
            radius
                - (dx.max(dy) + radius).min(0.)
                - (dx + radius).max(0.).hypot((dy + radius).max(0.))
        }
        _ => 1.,
    };
    Emitter {
        channel: column.rem_euclid(3.) as usize,
        center,
        edge,
    }
}

/// Relative beam intensity at a vertical position in source raster lines.
/// Width is the full width at half maximum in line spacings.
pub fn raster(y: f64, width: f64) -> f32 {
    let d = (y.rem_euclid(1.) - 0.5) / width.max(0.01);
    (-4. * std::f64::consts::LN_2 * d * d).exp() as f32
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

    #[test]
    fn fourth_primary_redistributes_only_the_shared_drive() {
        for panel in [Panel::Quattron, Panel::Wrgb] {
            for rgb in [[0.8, 0.4, 0.1], [1., 1., 0.], [0., 0., 1.]] {
                let mut total = [0.; 3];
                for i in 0..4 {
                    let drive = panel.light(i, rgb, 0.75);
                    for c in 0..3 {
                        total[c] += drive[c];
                    }
                }
                for c in 0..3 {
                    assert!((total[c] - rgb[c]).abs() < 1e-6);
                }
            }
        }
        assert_eq!(Panel::Quattron.light(3, [1., 1., 0.], 1.), [1., 1., 0.]);
        assert_eq!(Panel::Wrgb.light(3, [1., 1., 0.], 1.), [0.; 3]);
        assert_eq!(
            [0.25, 0.35, 0.75, 0.95].map(|x| Panel::Quattron.emitter(x, 0.25, 1.).channel),
            [0, 1, 2, 3]
        );
        assert_eq!(
            [0.1, 0.35, 0.6, 0.85].map(|x| Panel::Wrgb.emitter(x, 0.5, 1.).channel),
            [0, 3, 2, 1]
        );
    }

    #[test]
    fn delta_lattice_slot_stagger_and_raster_half_maximum() {
        let h = 1. / 3f64.sqrt();
        for (x, y, c) in [(0., 0., 0), (1. / 3., h, 1), (2. / 3., 0., 2), (1., h, 0)] {
            let e = Panel::Shadow.emitter(x, y, 0.9);
            assert_eq!(e.channel, c);
            assert!((e.edge - 0.3).abs() < 1e-9);
        }
        assert!((Panel::Shadow.pitch_um() * h.hypot(1.) - 250.).abs() < 1e-9);
        assert!(Panel::Slot.emitter(0.5, 0.5, 0.9).edge > 0.);
        assert!(Panel::Slot.emitter(1.5, 0.5, 0.9).edge < 0.);
        assert!(Panel::Grille.emitter(1.5, 0., 0.9).edge > 0.);
        assert_eq!(raster(0.5, 0.6), 1.);
        assert_eq!(raster(0.8, 0.6), 0.5);
    }
}
