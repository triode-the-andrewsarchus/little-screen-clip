//! Each turn adds one radial unit. Two folded extensions keep successive
//! transition and f-block rows next to their lighter homologues.
use super::*;
fn ring(j: usize, a: f32) -> Pos2 {
    let r = if j == 0 {
        1.3
    } else {
        0.95 + j as f32 + (a + 95.) / 360.
    };
    Pos2::ZERO + radial(a) * r
}
// t counts positions across a ten-element row. The shared junction
// at (4, 1) joins Y to the two longer periods and the folded f block.
fn transition(j: usize, t: f32) -> Pos2 {
    let c = pos2(9.45, 4.95);
    let r = 0.85 + (j - 2) as f32;
    let arc = |u: f32| c + radial(-43. + 78. * (u - 4.)) * r;
    if j > 4 && t < 4. {
        (transition(4, 1.) + vec2(1.40, 0.08) * (j - 4) as f32).lerp(arc(4.), (t - 1.) / 3.)
    } else if t < 4. {
        let a = ring(j, -21.);
        let b = a.lerp(arc(4.), 0.29);
        if t < 1. {
            a.lerp(b, t)
        } else {
            b.lerp(arc(4.), (t - 1.) / 3.)
        }
    } else if t > 6. {
        let u = (10. - t) / 4.;
        ring(j, 63.).lerp(arc(6.), u) - vec2(0., u * (1. - u) * 2.6)
    } else {
        arc(t)
    }
}
// The inner and outer series share one contour. The first and last
// corners on the innermost contour coincide at the Y junction.
fn rare(j: usize, t: f32) -> Pos2 {
    let c = pos2(14.5, -4.65);
    let r = 1.12 + j as f32;
    let arc = |u: f32| c + radial(-101. + 60. * (u - 6.)) * r;
    let a = [transition(4, 1.), pos2(7.33, -1.82), pos2(8.05, -3.74)][j];
    if t <= 1. {
        let bend = [Vec2::ZERO, vec2(0., 1.), vec2(0.4, 0.87)][j];
        ring(j + 4, -21.).lerp(a, t) + bend * t * (1. - t)
    } else if t < 6. {
        a.lerp(arc(6.), (t - 1.) / 5.) - vec2(0., ((t - 1.) * (6. - t)) * 0.01 * j as f32)
    } else if t > 9. {
        let u = (15. - t) / 6.;
        let d = transition(4 + j, 1.);
        d.lerp(arc(9.), u) - vec2(0., u * (1. - u) * 1.8)
    } else {
        arc(t)
    }
}
pub(super) fn create(m: &mut Map) {
    m.core(Pos2::ZERO, 1.3);
    for (j, first) in [3, 11, 19, 37, 55, 87].into_iter().enumerate() {
        let end = [10, 18, 36, 54, 86, 118][j];
        let angles = if j < 2 {
            [-95., -58., 4., 54., 98., 139., 180., 222., 265.]
        } else {
            [-95., -58., -21., 98., 139., 173., 205., 235., 265.]
        };
        for (i, pair) in angles.windows(2).enumerate() {
            let z = if i < 2 { first + i } else { end + i - 7 };
            let from = if i == 2 && j >= 2 { 63. } else { pair[0] };
            m.strip(z, 22, |t| {
                let a = egui::lerp(from..=pair[1], t);
                [ring(j, a), ring(j + 1, a)]
            });
        }
    }
    for (i, first) in [21, 39, 72, 104].into_iter().enumerate() {
        let j = i + 2;
        let skip = usize::from(j >= 4);
        for k in skip..10 {
            m.strip(first + k - skip, 16, |t| {
                [transition(j, k as f32 + t), transition(j + 1, k as f32 + t)]
            });
        }
    }
    for (j, first) in [57, 89].into_iter().enumerate() {
        for k in 0..15 {
            m.strip(first + k, 14, |t| {
                [rare(j, k as f32 + t), rare(j + 1, k as f32 + t)]
            });
        }
    }
}
