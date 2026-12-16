//! Non-blocking mid-beam power, waist, centroid, and RGB balance probe.
use super::{Emission, Kind, Part, V, plate, trace};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub(super) struct ProbeReading {
    pub hits: usize,
    pub flux_pct: f64,
    pub width_mm: f64,
    pub rms_waist_mm: f64,
    pub centroid_y_mm: f64,
    pub rgb_pct: [f64; 3],
}

fn segment_intersect(a: V, b: V, p0: V, p1: V) -> Option<V> {
    let d1 = b - a;
    let d2 = p1 - p0;
    let den = d1.perp(&d2);
    if den.abs() < 1e-10 {
        return None;
    }
    let delta = p0 - a;
    let t = delta.perp(&d2) / den;
    let u = delta.perp(&d1) / den;
    (t > 1e-6 && t <= 1.0 && (0.0..=1.0).contains(&u)).then(|| a + d1 * t)
}

pub(super) fn measure(
    scene: &[Part],
    probe_index: usize,
    nm: f64,
    rgb: bool,
    samples_per_fan: usize,
) -> Option<ProbeReading> {
    let probe = scene.get(probe_index)?;
    if probe.kind != Kind::Probe || probe.muted {
        return None;
    }
    let p0 = probe.world(0., -probe.half);
    let p1 = probe.world(0., probe.half);
    let tangent = probe.tangent();
    let pos = probe.pos;

    let use_spd = rgb && super::spectrum::uses_spectral(scene);
    let wavelengths: Vec<(f64, [f64; 3])> = if use_spd {
        super::spectrum::integration_bands()
            .iter()
            .map(|b| (b.nm, b.rgb.map(f64::from)))
            .collect()
    } else if rgb {
        plate::RGB
            .iter()
            .enumerate()
            .map(|(c, &w)| {
                let mut rgb_w = [0.0; 3];
                rgb_w[c] = 1.0;
                (w, rgb_w)
            })
            .collect()
    } else {
        vec![(nm, [1.0 / 3.0; 3])]
    };
    let count = samples_per_fan.max(2) as i32;

    let mut hits = 0usize;
    let mut emitted_total = 0.0_f64;
    let mut sum_w = 0.0_f64;
    let mut sum_wy = 0.0_f64;
    let mut sum_wy2 = 0.0_f64;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut ch_w = [0.0_f64; 3];

    for (w_nm, rgb_w) in wavelengths {
        for source in scene.iter().filter(|s| s.kind == Kind::Source && !s.muted) {
            if use_spd && source.transmission(w_nm) * source.light.power <= 1e-6 {
                continue;
            }
            let mut rays = Vec::new();
            if source.emission == Emission::SingleRay {
                rays.push((0.0, source.launch(0.)));
            } else if source.emission == Emission::Point && source.half_angle >= 179.5 {
                let n = (2 * count + 1).max(3);
                for k in 0..n {
                    let th = k as f64 * TAU / n as f64;
                    let ray = trace::Ray {
                        p: source.pos,
                        d: source.axis() * th.cos() + source.tangent() * th.sin(),
                    };
                    rays.push((th, ray));
                }
            } else {
                for i in -count..=count {
                    let t = i as f64 / count as f64;
                    rays.push((t, source.launch(t)));
                }
            }
            for (row_or_t, ray) in rays {
                let path = trace::Path::launch(source, ray, row_or_t, w_nm);
                emitted_total += path.light.i;
                trace::propagate(
                    scene,
                    path,
                    w_nm,
                    |a, b, power| {
                        if power <= 1e-10 {
                            return;
                        }
                        if let Some(pt) = segment_intersect(a, b, p0, p1) {
                            let y = (pt - pos).dot(&tangent);
                            hits += 1;
                            sum_w += power;
                            sum_wy += power * y;
                            sum_wy2 += power * y * y;
                            min_y = min_y.min(y);
                            max_y = max_y.max(y);
                            if rgb {
                                for c in 0..3 {
                                    ch_w[c] += power * rgb_w[c];
                                }
                            }
                        }
                    },
                    |_, _| {},
                );
            }
        }
    }

    if hits == 0 || sum_w <= 1e-12 {
        return Some(ProbeReading {
            hits: 0,
            flux_pct: 0.,
            width_mm: 0.,
            rms_waist_mm: 0.,
            centroid_y_mm: 0.,
            rgb_pct: [0.; 3],
        });
    }

    let centroid = sum_wy / sum_w;
    let var = (sum_wy2 / sum_w - centroid * centroid).max(0.);
    let rgb_pct = if rgb {
        let ch = ch_w.map(|v| v.max(0.0));
        let tot = (ch[0] + ch[1] + ch[2]).max(1e-12);
        [ch[0] / tot * 100., ch[1] / tot * 100., ch[2] / tot * 100.]
    } else {
        [100. / 3.; 3]
    };

    Some(ProbeReading {
        hits,
        flux_pct: if emitted_total > 0. {
            (sum_w / emitted_total * 100.).min(1000.)
        } else {
            0.
        },
        width_mm: (max_y - min_y).max(0.),
        rms_waist_mm: var.sqrt(),
        centroid_y_mm: centroid,
        rgb_pct,
    })
}

#[cfg(test)]
mod tests {
    use super::super::Project;
    use super::*;

    #[test]
    fn probe_is_non_blocking_and_reports_tight_waist_at_lens_focus() {
        let mut p = Project::default();
        p.scene[0].emission = Emission::Collimated;
        // Lens at x = 160, f = 70 -> parallel focus at x = 230.
        let final_ray = |scene: &[Part], ray: trace::Ray| {
            let mut out = None;
            trace::propagate(
                scene,
                trace::Path::launch(&scene[0], ray, 0., 550.),
                550.,
                |_, _, _| {},
                |_, path| out = Some(path.ray),
            );
            out.unwrap()
        };
        let before = final_ray(&p.scene, p.scene[0].launch(0.5));

        let probe_focus = Part::new(Kind::Probe, 230.);
        p.scene.push(probe_focus);
        let focus_idx = p.scene.len() - 1;
        let after = final_ray(&p.scene, p.scene[0].launch(0.5));
        assert!((before.d - after.d).norm() < 1e-12);
        assert!((before.p - after.p).norm() < 1e-12);

        let at_focus = measure(&p.scene, focus_idx, 550., false, 5).unwrap();
        assert!(at_focus.hits > 0 && at_focus.flux_pct > 95.);
        assert!(
            at_focus.width_mm < 0.05,
            "width at focus {}",
            at_focus.width_mm
        );

        p.scene[focus_idx].pos.x = 195.;
        let out_of_focus = measure(&p.scene, focus_idx, 550., false, 5).unwrap();
        assert!(out_of_focus.width_mm > 10.0);
    }
}
