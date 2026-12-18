//! Real-time 2x2 meridional paraxial ABCD matrix solver.
use super::{Kind, Part, lens::Form, lens::Prescription};

#[derive(Clone, Copy, Debug)]
struct Mat {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
}

impl Mat {
    fn identity() -> Self {
        Self {
            a: 1.,
            b: 0.,
            c: 0.,
            d: 1.,
        }
    }

    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.b * rhs.c,
            b: self.a * rhs.b + self.b * rhs.d,
            c: self.c * rhs.a + self.d * rhs.c,
            d: self.c * rhs.b + self.d * rhs.d,
        }
    }

    fn free_space(dist: f64) -> Self {
        Self {
            a: 1.,
            b: dist,
            c: 0.,
            d: 1.,
        }
    }

    fn thin_lens(f: f64) -> Self {
        Self {
            a: 1.,
            b: 0.,
            c: if f.abs() > 1e-9 { -1. / f } else { 0. },
            d: 1.,
        }
    }

    fn refract(r: f64, n1: f64, n2: f64) -> Self {
        let c = if r.abs() > 1e-9 {
            (n1 - n2) / (n2 * r)
        } else {
            0.
        };
        Self {
            a: 1.,
            b: 0.,
            c,
            d: n1 / n2.max(1e-6),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ParaxialReport {
    pub efl: Option<f64>,
    pub bfl: Option<f64>,
    pub ffl: Option<f64>,
    pub f_number: Option<f64>,
    pub na: Option<f64>,
    pub magnification: Option<f64>,
    pub petzval_sum: f64,
    pub total_track: Option<f64>,
}

struct Vertex {
    x: f64,
    mat: Mat,
    petzval: f64,
}

pub(super) fn analyze(scene: &[Part], nm: f64) -> Option<ParaxialReport> {
    if scene.iter().any(|p| !p.muted && p.crystal.is_some()) {
        return None;
    }
    let mut elements: Vec<&Part> = scene
        .iter()
        .filter(|p| {
            !p.muted
                && p.angle.abs() < 45.
                && matches!(p.kind, Kind::Thin | Kind::Thick | Kind::Slab | Kind::Stop)
        })
        .collect();
    elements.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));

    let has_lens = elements
        .iter()
        .any(|p| matches!(p.kind, Kind::Thin | Kind::Thick | Kind::Slab));
    if !has_lens {
        return None;
    }

    let mut vertices = Vec::new();
    let mut pupil_half: Option<f64> = None;
    for p in &elements {
        match p.kind {
            Kind::Stop => {
                pupil_half = Some(pupil_half.map_or(p.half, |cur| cur.min(p.half)));
            }
            Kind::Thin => {
                pupil_half = Some(pupil_half.unwrap_or(p.half));
                let f = if p.negative { -p.focal } else { p.focal };
                vertices.push(Vertex {
                    x: p.pos.x,
                    mat: Mat::thin_lens(f),
                    petzval: if f.abs() > 1e-9 {
                        1. / (f * 1.5168)
                    } else {
                        0.
                    },
                });
            }
            Kind::Slab => {
                let n = p.ior(nm).max(1.0001);
                vertices.push(Vertex {
                    x: p.pos.x - 0.5 * p.thick,
                    mat: Mat::refract(0., 1., n),
                    petzval: 0.,
                });
                vertices.push(Vertex {
                    x: p.pos.x + 0.5 * p.thick,
                    mat: Mat::refract(0., n, 1.),
                    petzval: 0.,
                });
            }
            Kind::Thick => {
                pupil_half = Some(pupil_half.unwrap_or(p.half));
                let lens = p.lens.unwrap_or_else(|| Prescription::from_part(p));
                for face_idx in 0..=lens.layers {
                    let x = p.pos.x + lens.vertex(face_idx, p.thick);
                    let (n1, n2) = if p.lens.is_some() {
                        lens.media(p, face_idx, nm)
                    } else {
                        let n = p.ior(nm).max(1.0001);
                        if face_idx == 0 { (1., n) } else { (n, 1.) }
                    };
                    let r = if lens.form == Form::HorizontalPower {
                        0.
                    } else if p.lens.is_some() {
                        lens.faces[face_idx].radius
                    } else if face_idx == 0 {
                        p.curv()
                    } else {
                        -p.curv()
                    };
                    let petzval = if r.abs() > 1e-9 {
                        (n2 - n1) / (n1 * n2 * r)
                    } else {
                        0.
                    };
                    vertices.push(Vertex {
                        x,
                        mat: Mat::refract(r, n1, n2),
                        petzval,
                    });
                }
            }
            _ => {}
        }
    }
    vertices.sort_by(|a, b| a.x.total_cmp(&b.x));
    let first_x = vertices.first()?.x;
    let last_x = vertices.last()?.x;

    let mut sys = Mat::identity();
    let mut petzval_sum = 0.0;
    let mut prev_x = first_x;
    for v in &vertices {
        let gap = v.x - prev_x;
        if gap.abs() > 1e-12 {
            sys = Mat::free_space(gap).mul(sys);
        }
        sys = v.mat.mul(sys);
        petzval_sum += v.petzval;
        prev_x = v.x;
    }

    let (efl, bfl, ffl) = if sys.c.abs() > 1e-9 {
        (
            Some(-1. / sys.c),
            Some(-sys.a / sys.c),
            Some(-sys.d / sys.c),
        )
    } else {
        (None, None, None)
    };

    let f_number = efl
        .zip(pupil_half)
        .map(|(f, h)| f.abs() / (2. * h.max(1e-6)));
    let na = f_number.map(|fno| 1. / (2. * fno).hypot(1.));

    let source = scene
        .iter()
        .find(|p| p.kind == Kind::Source && !p.muted && p.pos.x < first_x);
    let plate = scene
        .iter()
        .find(|p| p.kind == Kind::Plate && p.pos.x > last_x);

    let magnification = source.and_then(|s| {
        let s_obj = first_x - s.pos.x;
        let denom = sys.c * s_obj + sys.d;
        (denom.abs() > 1e-8).then(|| {
            let s_img = -(sys.a * s_obj + sys.b) / denom;
            sys.a + sys.c * s_img
        })
    });

    let total_track = match (source, plate) {
        (Some(s), Some(p)) => Some(p.pos.x - s.pos.x),
        _ => Some(last_x - first_x),
    };

    Some(ParaxialReport {
        efl,
        bfl,
        ffl,
        f_number,
        na,
        magnification,
        petzval_sum,
        total_track,
    })
}

#[cfg(test)]
mod tests {
    use super::super::presets;
    use super::*;

    #[test]
    fn thin_lens_and_2f_conjugate_match_exact_abcd_theory() {
        let scene = super::super::Project::default().scene;
        let report = analyze(&scene, 550.).unwrap();
        let efl = report.efl.unwrap();
        let bfl = report.bfl.unwrap();
        let ffl = report.ffl.unwrap();
        assert!((efl - 70.).abs() < 1e-9);
        assert!((bfl - 70.).abs() < 1e-9);
        assert!((ffl - 70.).abs() < 1e-9);
        assert!((report.magnification.unwrap() + 1.).abs() < 1e-9);
        assert!((report.total_track.unwrap() - 280.).abs() < 1e-9);
        assert!(report.f_number.unwrap() > 1.0);
        assert!(report.na.unwrap() > 0.1 && report.na.unwrap() < 0.8);
    }

    #[test]
    fn thick_lens_and_cemented_doublet_match_lensmaker_equation() {
        let thick = Part::new(Kind::Thick, 100.);
        let report = analyze(std::slice::from_ref(&thick), 587.56).unwrap();
        let n = thick.ior(587.56);
        let r = thick.curv();
        let d = thick.thick;
        let phi = (n - 1.) * (2. / r - (n - 1.) * d / (n * r * r));
        let expected_efl = 1. / phi;
        let expected_bfl = expected_efl * (1. - (n - 1.) * d / (n * r));
        assert!((report.efl.unwrap() - expected_efl).abs() < 1e-6);
        assert!((report.bfl.unwrap() - expected_bfl).abs() < 1e-6);

        let doublet = presets::make(5, 4);
        let dbl = analyze(&doublet.scene, 587.56).unwrap();
        assert!(dbl.efl.unwrap().is_finite() && dbl.efl.unwrap() > 10.);
        assert!(dbl.petzval_sum.is_finite());
    }
}
