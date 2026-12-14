//! A silicon-centered crossing. The right lobe contains the main groups;
//! transition-metal contours return on the left and two arcs carry the f rows.
use super::*;

const R: f32 = 1.4;
const X: f32 = 6.9;
const WAIST: f32 = 1.25;
const RIGHT: Pos2 = pos2(X, 0.);
const LEFT: Pos2 = pos2(-X, 0.);
pub(super) fn create(m: &mut Map) {
    m.core(RIGHT, R);
    for (j, first) in [3, 11, 19, 37, 55, 87].into_iter().enumerate() {
        let end = [10, 18, 36, 54, 86, 118][j];
        for (i, z) in [first + 1, first, end, end - 1, end - 2]
            .into_iter()
            .enumerate()
        {
            let from = i as f32 * 48. - 120.;
            m.sector(z, RIGHT, R + j as f32, from, from + 48.);
        }
    }
    for (j, v) in [23, 41, 73, 105].into_iter().enumerate() {
        for i in 0..8 {
            let angle = -60. - i as f32 * 30.;
            m.sector(v + i, LEFT, R + 2. + j as f32, angle, angle - 30.);
        }
    }
    for (j, first) in [58, 90].into_iter().enumerate() {
        for i in 0..14 {
            let angle = 76. - i as f32 * (332. / 14.);
            m.sector(
                first + i,
                pos2(0., -9.7),
                2.65 + j as f32,
                angle,
                angle - 332. / 14.,
            );
        }
    }
    join(m);
}
fn shoulder(j: usize, side: f32, sign: f32, t: f32) -> Pos2 {
    let y = 0.73 + (j as f32 - 2.) * 0.99;
    let x = if sign < 0. {
        -WAIST + (j as f32 - 2.).min(2.) * WAIST / 2.
    } else {
        WAIST * side
    };
    let a = pos2(x, sign * y);
    let c = pos2(X * side, 0.);
    let d = c + vec2(-0.5 * side, sign * 0.8660254) * (R + j as f32);
    let b = a + vec2((d.x - a.x) * 0.4, sign * 0.5);
    let h = d + vec2(-side, -sign * 0.58) * ((d.x - a.x).abs() * 0.35);
    a.lerp(b, t)
        .lerp(b.lerp(h, t), t)
        .lerp(b.lerp(h, t).lerp(h.lerp(d, t), t), t)
}
fn inner(j: usize, sign: f32, t: f32) -> Pos2 {
    match j {
        0 => RIGHT + radial(sign * (180. - 60. * t)) * R,
        1 => {
            pos2(WAIST, sign * 0.73).lerp(RIGHT + radial(sign * 120.) * (R + 1.), t)
                - vec2(0., sign * 1.35 * t * (1. - t))
        }
        _ => shoulder(2, 1., sign, t),
    }
}
fn join(m: &mut Map) {
    for (z, sign) in [(5, -1.), (7, 1.)] {
        m.strip(z, 18, |t| [inner(0, sign, t), inner(1, sign, t)]);
        m.strip(z + 8, 18, |t| [inner(1, sign, t), inner(2, sign, t)]);
    }
    m.polygon(
        6,
        vec![pos2(WAIST, -0.73), pos2(X - R, 0.), pos2(WAIST, 0.73)],
        pos2(2.55, 0.),
    );
    m.strip(14, 1, |t| {
        let x = (t * 2. - 1.) * WAIST;
        [pos2(x, -0.73), pos2(x, 0.73)]
    });
    for (i, z) in [21, 39, 57, 89].into_iter().enumerate() {
        let j = i + 2;
        let ga = [31, 49, 81, 113][i];
        for (id, side, sign) in [
            (z, 1., -1.),
            ([22, 40, 72, 104][i], -1., -1.),
            (ga, -1., 1.),
            (ga + 2, 1., 1.),
        ] {
            m.strip(id, 16, |t| {
                [shoulder(j, side, sign, t), shoulder(j + 1, side, sign, t)]
            });
        }
        m.strip(ga + 1, 1, |t| {
            let x = (t * 2. - 1.) * WAIST;
            [
                pos2(x, 0.73 + i as f32 * 0.99),
                pos2(x, 0.73 + (i + 1) as f32 * 0.99),
            ]
        });
    }
}
