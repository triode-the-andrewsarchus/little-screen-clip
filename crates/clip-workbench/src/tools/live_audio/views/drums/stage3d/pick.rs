//! Surface coordinates are in playing radii. A shell selects the same
//! instrument as its heads and plays at the rim, even from the audience.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub distance: f32,
    pub uv: Vec2,
}

struct LocalRay {
    origin: Point,
    dir: Point,
    radius: f32,
}

impl LocalRay {
    fn plane(&self, z: f32) -> Option<Hit> {
        if self.dir.z.abs() < 1e-6 {
            return None;
        }
        let distance = (z - self.origin.z) / self.dir.z;
        let p = self.origin + self.dir * distance;
        (distance > 0.).then_some(Hit {
            distance,
            uv: vec2(p.x, p.y) / self.radius,
        })
    }

    // Solve x²+y² = r(z)² for a cylinder or a tapered kettle.
    fn shell(&self, half: f32, rear: f32) -> Option<Hit> {
        let slope = (self.radius - rear) / (2. * half);
        let r = rear + (self.origin.z + half) * slope;
        let dr = self.dir.z * slope;
        let o = self.origin.xy();
        let d = self.dir.xy();
        let a = d.norm_squared() - dr * dr;
        let b = d.dot(&o) - r * dr;
        let c = o.norm_squared() - r * r;
        let disc = b * b - a * c;
        if disc < 0. {
            return None;
        }
        // This form also handles rays parallel to one side of the cone.
        let q = -b - disc.sqrt().copysign(b);
        [q / a, c / q]
            .into_iter()
            .filter(|&t| t.is_finite() && t > 0. && (self.origin.z + self.dir.z * t).abs() <= half)
            .min_by(f32::total_cmp)
            .map(|distance| {
                let v = o + d * distance;
                Hit {
                    distance,
                    uv: vec2(v.x, v.y).normalized(),
                }
            })
    }

    fn drum(&self, inst: &Instrument) -> Option<Hit> {
        let half = inst.depth * 0.5;
        let rear = rear_radius(inst);
        let front = self.plane(half).filter(|h| h.uv.length_sq() <= 1.);
        let back = self
            .plane(-half)
            .filter(|h| h.uv.length() * self.radius <= rear);
        [front, back, self.shell(half, rear)]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    fn percussion(&self, inst: &Instrument, b: Build) -> Option<Hit> {
        if b.family == Family::Gong {
            return self.plane(0.).filter(|h| h.uv.length_sq() <= 1.);
        }
        let half = inst.depth * 0.5;
        [half, -half]
            .into_iter()
            .filter_map(|z| {
                self.plane(z).filter(|h| {
                    let uv = h.uv;
                    match b.family {
                        Family::Bongos => {
                            let side = usize::from(uv.x > 0.);
                            let r = 0.48 * b.body[side] / b.body[0].max(b.body[1]).max(1.);
                            vec2(uv.x.abs() - 0.52, uv.y).length()
                                <= r * if z > 0. { 1. } else { 0.85 }
                        }
                        Family::Handpan
                        | Family::SteelTongue
                        | Family::WoodTongue
                        | Family::Djembe => uv.length() <= if z > 0. { 1. } else { 0.68 },
                        f if f.keys() => uv.x.abs() <= 0.92 && uv.y.abs() <= 0.28,
                        _ => uv.x.abs() <= 0.65 && uv.y.abs() <= 0.58,
                    }
                })
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }
}

pub(super) fn rear_radius(inst: &Instrument) -> f32 {
    if inst.role == TIMP {
        inst.radius * 0.48
    } else {
        inst.radius
    }
}

pub(super) fn instrument(
    ray: (Point, Point),
    inst: &Instrument,
    piece: &Piece,
    outline: metalwork::Outline,
) -> Option<Hit> {
    let local = LocalRay {
        origin: inst.axes.local(ray.0 - inst.center),
        dir: inst.axes.local(ray.1),
        radius: inst.radius,
    };
    if let Some(build) = piece.build {
        return local.percussion(inst, build);
    }
    if !metal(inst.role) {
        return local.drum(inst);
    }
    // Like the acoustic contact map, use the projected plate footprint.
    let plate = |z| {
        local
            .plane(z)
            .filter(|h| h.uv.length() <= outline.radius(h.uv.angle()))
    };
    let top = plate(0.);
    if inst.role != HAT {
        return top;
    }
    top.into_iter()
        .chain(plate(-hat_gap(piece)))
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
}

pub(super) fn hat_gap(piece: &Piece) -> f32 {
    0.008 + piece.open.clamp(0., 1.) * 0.032
}

impl Drums {
    pub(super) fn pick_stage(
        &self,
        g: &Geometry,
        proj: &Perspective,
        pt: Pos2,
    ) -> Option<(usize, Hit)> {
        let ray = proj.screen_ray(pt);
        self.kit
            .bank(self.play.percussion)
            .filter_map(|id| {
                let hit = instrument(
                    ray,
                    &g.instruments[id],
                    &self.kit.pieces[id],
                    self.outline(id),
                )?;
                (proj.depth_of(ray.0 + ray.1 * hit.distance) > NEAR).then_some((id, hit))
            })
            .min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance))
    }
}

impl Perspective {
    pub(super) fn stroke_delta(
        &self,
        inst: &Instrument,
        point: Pos2,
        movement: Vec2,
        hit: Hit,
    ) -> Vec2 {
        if movement == Vec2::ZERO {
            return Vec2::ZERO;
        }
        let (eye, dir) = self.screen_ray(point);
        let current = eye + dir * hit.distance;
        let Some(previous) = self.intersect_plane(point - movement, current, inst.axes.normal)
        else {
            return Vec2::ZERO;
        };
        let v = inst.axes.local(current - previous);
        vec2(v.x, v.y) / inst.radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audience_and_edge_on_rays_stop_at_the_nearest_head_or_shell() {
        let k = Kit::default();
        let inst = Geometry::new(&k).instruments[KICK];
        let hit = |from, dir| {
            instrument((from, dir), &inst, &k.pieces[KICK], Default::default()).unwrap()
        };
        let back = hit(inst.faces[1] - inst.axes.normal, inst.axes.normal);
        assert!((back.distance - 1.).abs() < 1e-5 && back.uv.length() < 1e-5);
        let side = hit(inst.center + inst.axes.right, -inst.axes.right);
        assert!((side.distance - (1. - inst.radius)).abs() < 1e-5);
        assert!((side.uv - Vec2::X).length() < 1e-5);
    }

    #[test]
    fn nearer_surface_beats_nearer_center() {
        let mut d = Drums::default();
        d.kit.present = (1 << KICK) | (1 << SNARE);
        let mut g = Geometry::new(&d.kit);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        let p = Perspective::new(rect, &d.camera3d, g.bounds.origin);
        for (id, distance, depth) in [(KICK, 2.1, 0.5), (SNARE, 2., 0.1)] {
            let inst = &mut g.instruments[id];
            inst.center = p.eye + p.forward * distance;
            inst.axes = placement::Frame {
                right: p.right,
                normal: -p.forward,
                toward: -p.up,
            };
            inst.depth = depth;
            inst.faces = [
                inst.center - p.forward * depth * 0.5,
                inst.center + p.forward * depth * 0.5,
            ];
        }
        assert_eq!(d.pick_stage(&g, &p, rect.center()).unwrap().0, KICK);
    }

    #[test]
    fn the_same_brush_stroke_has_the_same_speed_from_different_views() {
        let k = Kit::default();
        let g = Geometry::new(&k);
        let inst = &g.instruments[SNARE];
        for (preset, zoom) in [(CameraPreset::Drummer, 1.6), (CameraPreset::Top, 4.0)] {
            let mut cam = Camera3D::from_preset(preset);
            cam.distance = zoom;
            let p = Perspective::new(
                Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.)),
                &cam,
                g.bounds.origin,
            );
            let a = p.project_point(inst.faces[0]).unwrap().0;
            let b = p
                .project_point(inst.faces[0] + inst.axes.right * inst.radius * 0.25)
                .unwrap()
                .0;
            let hit =
                instrument(p.screen_ray(b), inst, &k.pieces[SNARE], Default::default()).unwrap();
            let stroke = p.stroke_delta(inst, b, b - a, hit);
            assert!((stroke - vec2(0.25, 0.)).length() < 1e-4, "{stroke:?}");
        }
    }
}
