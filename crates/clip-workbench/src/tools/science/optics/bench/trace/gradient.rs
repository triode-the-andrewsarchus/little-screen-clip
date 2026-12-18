//! Emit the integrated polyline without losing the final interface record.
use super::*;
use clip_optics::gradient;

impl Path {
    fn step_gradient(&mut self, p: &Part, e: gradient::Segment, t: f64) -> Segment {
        let a = p.world(e.start.x, e.start.y);
        let b = p.world(e.end.x, e.end.y);
        let attenuation = t.powf(e.length_mm / 10.);
        let segment = Segment {
            tangents: [e.direction, e.end_direction].map(|d| p.axis() * d.x + p.tangent() * d.y),
            a,
            b,
            light: self.light,
            medium: e.opl_mm / (b - a).norm().max(1e-15),
            opl: self.opl,
            parent: self.parent,
            hit: None,
            interface: None,
            attenuation,
        };
        self.ray.p = b;
        self.light.scale(attenuation);
        self.opl += e.opl_mm;
        segment
    }

    pub(super) fn through_gradient(
        &mut self,
        p: &Part,
        i: usize,
        nm: f64,
        remaining: &mut usize,
        mut draw: impl FnMut(Segment) -> usize,
    ) -> Option<(Segment, Option<Hit>)> {
        let local = |u: V| Vec3::new(u.dot(&p.axis()), u.dot(&p.tangent()), 0.);
        let world = |u: Vec3| p.axis() * u.x + p.tangent() * u.y;
        let t = p.transmission(nm).clamp(0., 1.);
        let exit = p.gradient(nm).ok()?.traverse(
            local(self.ray.p - p.pos),
            local(self.ray.d),
            p.grin_steps,
            remaining,
            |step| {
                let segment = self.step_gradient(p, step, t);
                self.parent = Some(draw(segment));
            },
        )?;
        let mut segment = self.step_gradient(p, exit.last, t);
        self.ray.d = world(exit.direction);
        self.light.rotate(exit.rotation_deg);
        let hit = Hit {
            distance: exit.last.length_mm,
            normal: world(exit.normal),
            rim: false,
            face: None,
        };
        segment.hit = Some(i);
        segment.interface = Some(Interface::Surface(self.surface_contact(p, i, &hit, nm)?));
        Some((segment, Some(hit)))
    }
}
