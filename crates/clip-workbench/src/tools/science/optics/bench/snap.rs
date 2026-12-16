//! Paraxial focal-point markers and magnetic snapping for the optical bench.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct FocalPoint {
    pub pos: V,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SnapGuide {
    Point(V),
    Axes { x: Option<f64>, y: Option<f64> },
}

pub(super) fn system_focus(scene: &[Part], nm: f64) -> Option<(V, bool)> {
    let optics: Vec<_> = scene.iter().filter(|p| p.kind != Plate).cloned().collect();
    if optics.first().is_none_or(|p| p.kind != Source) {
        return None;
    }
    let out = |t: f64| {
        let input = optics[0].launch(t);
        trace(&optics, input, nm).filter(|r| r.p != input.p)
    };
    crossing(out(-0.01)?, out(0.01)?)
}

pub(super) fn component_focals(p: &Part, nm: f64) -> Vec<FocalPoint> {
    match p.kind {
        Thin | Fresnel => {
            let f = if p.negative { -p.focal } else { p.focal };
            vec![
                FocalPoint {
                    pos: p.world(-f, 0.),
                    label: "F",
                },
                FocalPoint {
                    pos: p.world(f, 0.),
                    label: "F'",
                },
            ]
        }
        Mirror => vec![FocalPoint {
            pos: p.world(-p.curv() / 2., 0.),
            label: "F",
        }],
        Thick => {
            if p.lens.is_some() {
                prescription_focals(p, nm)
            } else {
                symmetric_thick_focals(p, nm)
            }
        }
        _ => Vec::new(),
    }
}

fn symmetric_thick_focals(p: &Part, nm: f64) -> Vec<FocalPoint> {
    let n = p.ior(nm).max(1.0001);
    let r = p.curv();
    let d = p.thick;
    let phi = (n - 1.) * (2. / r - (n - 1.) * d / (n * r * r));
    if phi.abs() <= 1e-8 {
        return Vec::new();
    }
    let f = 1. / phi;
    let bfd = f * (1. - (n - 1.) * d / (n * r));
    let x = d * 0.5 + bfd;
    if !x.is_finite() || x.abs() > 5000. {
        return Vec::new();
    }
    vec![
        FocalPoint {
            pos: p.world(-x, 0.),
            label: "F",
        },
        FocalPoint {
            pos: p.world(x, 0.),
            label: "F'",
        },
    ]
}

fn prescription_focals(p: &Part, nm: f64) -> Vec<FocalPoint> {
    let mut out = Vec::new();
    let h = (0.01 * p.half).max(0.05);
    let offset = p.thick + 50.;
    for (sign, label) in [(-1., "F"), (1., "F'")] {
        let dir = p.axis() * sign;
        let launch = |y: f64| super::trace::Ray {
            p: p.world(-sign * offset, y),
            d: dir,
        };
        if let (Some(a), Some(b)) = (
            trace(std::slice::from_ref(p), launch(-h), nm),
            trace(std::slice::from_ref(p), launch(h), nm),
        ) && let Some((focus, _)) = crossing(a, b)
            && focus.iter().all(|v| v.is_finite())
            && (focus - p.pos).norm() <= 5000.
        {
            out.push(FocalPoint { pos: focus, label });
        }
    }
    out
}

pub(super) fn snap_translation(
    raw: V,
    dragged_index: usize,
    scene: &[Part],
    sys_focus: Option<(V, bool)>,
    scale: f64,
    nm: f64,
    bypass_snap: bool,
) -> (V, Option<SnapGuide>, Option<String>) {
    if dragged_index >= scene.len() {
        return (raw, None, None);
    }
    let dragged = &scene[dragged_index];
    snap_position(
        raw,
        dragged.kind,
        dragged.group,
        Some(dragged_index),
        scene,
        sys_focus,
        scale,
        nm,
        bypass_snap,
    )
}

pub(super) fn snap_new_part(
    raw: V,
    kind: Kind,
    scene: &[Part],
    sys_focus: Option<(V, bool)>,
    scale: f64,
    nm: f64,
    bypass_snap: bool,
) -> (V, Option<SnapGuide>, Option<String>) {
    snap_position(raw, kind, 0, None, scene, sys_focus, scale, nm, bypass_snap)
}

#[expect(clippy::too_many_arguments)]
fn snap_position(
    raw: V,
    kind: Kind,
    group: u8,
    dragged_index: Option<usize>,
    scene: &[Part],
    sys_focus: Option<(V, bool)>,
    scale: f64,
    nm: f64,
    bypass_snap: bool,
) -> (V, Option<SnapGuide>, Option<String>) {
    if bypass_snap {
        return (raw, None, None);
    }
    let scale = scale.max(1e-4);
    let point_tol = 11. / scale;
    let axis_tol = 8. / scale;
    let is_grouped =
        |i: usize, p: &Part| Some(i) == dragged_index || (group != 0 && p.group == group);

    let mut best_point: Option<(f64, V, String)> = None;
    let mut consider_point = |candidate: V, label: String| {
        let d = (raw - candidate).norm();
        if d <= point_tol && best_point.as_ref().is_none_or(|b| d < b.0) {
            best_point = Some((d, candidate, label));
        }
    };

    // Only non-focusing/detector components snap to system focus to avoid moving the target itself.
    if matches!(
        kind,
        Plate
            | Probe
            | Stop
            | Blocker
            | SlitMask
            | Grating
            | Diffuser
            | Filter
            | Slide
            | Polarizer
            | Retarder
            | Rotator
            | Depolarizer
            | Flat
            | Retroreflector
            | Splitter
            | PolarSplit
            | Dichroic
            | CopyBeam
    ) && let Some((focus, is_virtual)) = sys_focus
    {
        let label = if is_virtual {
            "System virtual focus"
        } else {
            "System focus"
        };
        consider_point(focus, label.to_owned());
    }

    for (i, other) in scene.iter().enumerate() {
        if is_grouped(i, other) {
            continue;
        }
        for fp in component_focals(other, nm) {
            consider_point(fp.pos, format!("{} {} {}", i + 1, other.name(), fp.label));
        }
    }

    if let Some((_, target, label)) = best_point {
        return (target, Some(SnapGuide::Point(target)), Some(label));
    }

    // Fall back to independent optical-axis / neighbor-coordinate alignment snaps.
    let mut best_y: Option<(f64, f64, String)> = if raw.y.abs() <= axis_tol {
        Some((raw.y.abs(), 0., "Y = 0".to_owned()))
    } else {
        None
    };
    let mut best_x: Option<(f64, f64, String)> = None;

    for (i, other) in scene.iter().enumerate() {
        if is_grouped(i, other) {
            continue;
        }
        let dy = (raw.y - other.pos.y).abs();
        if dy <= axis_tol && best_y.as_ref().is_none_or(|b| dy < b.0) {
            best_y = Some((dy, other.pos.y, format!("Y = #{}", i + 1)));
        }
        let dx = (raw.x - other.pos.x).abs();
        if dx <= axis_tol && best_x.as_ref().is_none_or(|b| dx < b.0) {
            best_x = Some((dx, other.pos.x, format!("X = #{}", i + 1)));
        }
    }

    if best_x.is_none() && best_y.is_none() {
        return (raw, None, None);
    }
    let x = best_x.as_ref().map(|b| b.1);
    let y = best_y.as_ref().map(|b| b.1);
    let out = V::new(x.unwrap_or(raw.x), y.unwrap_or(raw.y));
    let label = match (best_x, best_y) {
        (Some((_, _, lx)), Some((_, _, ly))) => format!("{lx}, {ly}"),
        (Some((_, _, lx)), None) => lx,
        (None, Some((_, _, ly))) => ly,
        (None, None) => unreachable!(),
    };
    (out, Some(SnapGuide::Axes { x, y }), Some(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_mirror_and_thick_focal_points_match_optical_tracing() {
        let thin = Part::new(Thin, 100.);
        let focals = component_focals(&thin, 550.);
        assert_eq!(focals.len(), 2);
        assert!((focals[0].pos.x - 5.).abs() < 1e-6);
        assert!((focals[1].pos.x - 195.).abs() < 1e-6);

        let mut div = Part::new(Thin, 100.);
        div.negative = true;
        let div_focals = component_focals(&div, 550.);
        assert!((div_focals[1].pos.x - 5.).abs() < 1e-6);

        let mirror = Part::new(Mirror, 100.);
        let mf = component_focals(&mirror, 550.);
        assert_eq!(mf.len(), 1);
        assert!((mf[0].pos.x - 55.).abs() < 1e-6);

        let thick = Part::new(Thick, 120.);
        let tf = component_focals(&thick, 550.);
        assert_eq!(tf.len(), 2);
        let src = Part::new(Source, 0.);
        let pair = [src.clone(), thick];
        let ray = |t| trace(&pair, src.launch(t), 550.).unwrap();
        let (traced_f, _) = crossing(ray(-0.01), ray(0.01)).unwrap();
        assert!((tf[1].pos.x - traced_f.x).abs() < 0.05);

        let mut presc = Part::new(Thick, 120.);
        presc.lens = Some(super::super::lens::Prescription::from_part(&presc));
        let pf = component_focals(&presc, 550.);
        assert_eq!(pf.len(), 2);
    }

    #[test]
    fn magnetic_snap_targets_focus_and_axis_and_respects_ctrl_bypass() {
        let scene = Project::default().scene;
        let focus = system_focus(&scene, 550.);
        let f_pos = focus.unwrap().0;

        // Moving Plate (index 2) near system focus snaps cleanly onto it.
        let (snapped, guide, label) =
            snap_translation(f_pos + V::new(2., 1.), 2, &scene, focus, 2.0, 550., false);
        assert!((snapped - f_pos).norm() < 1e-9);
        assert!(matches!(guide, Some(SnapGuide::Point(_))));
        assert!(label.unwrap().contains("focus"));

        // Bypassing with Ctrl returns raw position untouched.
        let raw = f_pos + V::new(2., 1.);
        let (free, guide_free, _) = snap_translation(raw, 2, &scene, focus, 2.0, 550., true);
        assert_eq!(free, raw);
        assert!(guide_free.is_none());

        // Moving near component F' snaps onto Thin lens F'.
        let (comp_snap, comp_guide, comp_label) =
            snap_translation(V::new(231., 2.0), 2, &scene, focus, 2.0, 550., false);
        assert!((comp_snap.x - 230.).abs() < 1e-9);
        assert!(matches!(comp_guide, Some(SnapGuide::Point(_))));
        assert!(comp_label.unwrap().contains("F'"));

        // Moving away from points snaps onto Y = 0 optical axis.
        let (axis_snap, axis_guide, axis_label) =
            snap_translation(V::new(250., 2.5), 2, &scene, focus, 2.0, 550., false);
        assert!((axis_snap.y - 0.).abs() < 1e-9);
        assert!(matches!(
            axis_guide,
            Some(SnapGuide::Axes {
                x: None,
                y: Some(0.)
            })
        ));
        assert_eq!(axis_label.as_deref(), Some("Y = 0"));
    }
}
