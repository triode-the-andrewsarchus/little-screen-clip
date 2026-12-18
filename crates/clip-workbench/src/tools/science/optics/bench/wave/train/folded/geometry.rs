use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    pub id: usize,
    pub ray: Ray,
    pub distance: f64,
    pub reflect: bool,
}

impl Step {
    /// Positive image Y follows S × k. The transverse origin is the
    /// center ray's hit, independent of the part's mechanical centering.
    pub fn across(self) -> V {
        V::new(-self.ray.d.y, self.ray.d.x)
    }

    fn after(self, part: &Part) -> Ray {
        let mut ray = self.ray;
        if self.reflect {
            let n = part.axis();
            ray.d = (ray.d - 2. * ray.d.dot(&n) * n).normalize();
        }
        ray
    }
}

#[derive(Clone, Default)]
pub(super) struct Route(pub Vec<Step>);

impl Route {
    pub fn last(&self) -> Step {
        self.0[self.0.len() - 1]
    }
    pub fn receiver(&self) -> usize {
        self.last().id
    }
    pub fn projection(&self, scene: &[Part]) -> Projection {
        let hit = self.last().ray;
        let plate = &scene[self.receiver()];
        let y = plate.tangent() * hit.d.dot(&plate.axis()).signum();
        Projection {
            length_mm: self.0.iter().map(|s| s.distance).sum(),
            offset_mm: (hit.p - plate.pos).dot(&y),
            slope: hit.d.dot(&y),
        }
    }
    /// In a misaligned cavity the spot can walk across the mirror on
    /// successive hits. Count the return even with a small angle change.
    fn admitted(&self, step: Step, visits: usize) -> Result<bool, String> {
        let hits = self.0.iter().filter(|s| s.id == step.id);
        if visits == 0 {
            if hits.into_iter().any(|s| {
                (s.ray.d - step.ray.d).norm() < 1e-9 && (s.ray.p - step.ray.p).norm() < 1e-6
            }) {
                return Err(format!(
                    "Feedback at part {}. Enable repeated passes and set a visit limit, or open the loop.",
                    step.id + 1
                ));
            }
        } else if hits
            .filter(|s| (s.ray.d - step.ray.d).norm() < 0.02)
            .count()
            >= visits
        {
            return Ok(false);
        }
        if visits == 0 && self.0.len() >= MAX_PARTS {
            return Err("A folded arm exceeds 96 crossings. Check for feedback.".into());
        }
        Ok(true)
    }
}

pub(super) struct Layout {
    pub source: usize,
    pub routes: Vec<Route>,
    pub stopped: Vec<Route>,
    pub warnings: Vec<String>,
}

fn source_index(scene: &[Part]) -> Result<usize, String> {
    let mut source = None;
    for (i, p) in scene.iter().enumerate().filter(|(_, p)| !p.muted) {
        let supported = match p.kind {
            Source => {
                source.replace(i).is_none()
                    && matches!(p.emission, Emission::Collimated | Emission::Photo)
            }
            PolarSplit
                if !p.finish.project_splitter
                    && (p.light.axis / 90. - (p.light.axis / 90.).round()).abs() > 1e-10 =>
            {
                return Err(format!(
                    "Part {} needs a projected physical axis or a 0°/90° PBS to keep both ports orthogonal.",
                    i + 1
                ));
            }
            Flat | Splitter | Dichroic | PolarSplit => p.finish.roughness == 0.,
            Plate | Thin | Stop | Blocker | SlitMask | Probe | Polarizer | Rotator | Retarder
            | Filter => true,
            _ => false,
        };
        if !supported {
            return Err(format!(
                "Part {} · {} is unsupported here. Use one collimated or photo source, smooth plane mirrors, splitters, thin lenses, apertures and Jones elements. Mute other parts.",
                i + 1,
                p.name()
            ));
        }
    }
    source.ok_or_else(|| "Add one collimated or photo source.".into())
}

fn nearest(scene: &[Part], ray: Ray) -> Result<Option<Step>, String> {
    let mut best = None::<Step>;
    let mut tied = false;
    for (id, p) in scene.iter().enumerate().filter(|(_, p)| !p.muted) {
        let Some((distance, h)) = p.plane_crossing(ray) else {
            continue;
        };
        // Folded areas are separate optical stations. A stop on the upper
        // arm should not intercept a parallel arm on the far side of the bench.
        if h.abs() > p.half {
            continue;
        }
        if let Some(old) = best {
            if (old.distance - distance).abs() <= 1e-6 {
                tied = true;
                continue;
            }
            if old.distance < distance {
                continue;
            }
        }
        tied = false;
        best = Some(Step {
            id,
            ray: Ray {
                p: ray.p + distance * ray.d,
                d: ray.d,
            },
            distance,
            reflect: false,
        });
    }
    if tied {
        return Err(
            "Two parts intersect the beam at the same position. Separate their planes.".into(),
        );
    }
    Ok(best)
}

fn check_angle(part: &Part, step: Step) -> Result<(), String> {
    if matches!(part.kind, Flat | Splitter | Dichroic | PolarSplit) {
        if part.axis().dot(&step.ray.d).abs() < 0.05 {
            return Err(format!(
                "Part {} is too close to grazing incidence.",
                step.id + 1
            ));
        }
    } else if step.ray.d.dot(&part.tangent()).abs() > 0.01 {
        return Err(format!(
            "Align part {} · {} within 10 mrad of the beam normal.",
            step.id + 1,
            part.name()
        ));
    }
    Ok(())
}

impl Layout {
    pub fn new(scene: &[Part], visits: usize) -> Result<Self, String> {
        if visits > MAX_VISITS {
            return Err(format!("Use no more than {MAX_VISITS} passes."));
        }
        let source = source_index(scene)?;
        let mut layout = Self {
            source,
            routes: Vec::new(),
            stopped: Vec::new(),
            warnings: Vec::new(),
        };
        let start = Ray {
            p: scene[source].pos,
            d: scene[source].axis(),
        };
        let mut pending = vec![(start, Route::default())];
        let mut visited = vec![false; scene.len()];
        visited[source] = true;
        let mut events = 0;
        while let Some((ray, route)) = pending.pop() {
            let Some(step) = nearest(scene, ray)? else {
                if !route.0.last().is_some_and(|s| scene[s.id].kind == Probe) {
                    layout
                        .warnings
                        .push("A beam escapes the bench without reaching a receiver.".into());
                }
                continue;
            };
            events += 1;
            if events > MAX_EVENTS {
                return Err("Folded paths exceed 256 crossings. Check for feedback.".into());
            }
            if !route.admitted(step, visits)? {
                layout.stopped.push(route);
                continue;
            }
            let p = &scene[step.id];
            check_angle(p, step)?;
            visited[step.id] = true;
            layout.advance(p, step, route, &mut pending)?;
        }
        layout.finish(scene, &visited, visits)?;
        Ok(layout)
    }

    fn finish(&mut self, scene: &[Part], visited: &[bool], visits: usize) -> Result<(), String> {
        if self.routes.is_empty() {
            return Err("No center ray reaches a plate, probe or returns to the source. Check alignment in Section.".into());
        }
        for (i, p) in scene.iter().enumerate() {
            if !p.muted && !visited[i] {
                self.warnings.push(format!(
                    "No center ray hits part {} · {}. That plane has no effect.",
                    i + 1,
                    p.name()
                ));
            }
        }
        if visits > 0 {
            // Keep the direct reflection first. Shorter arrivals prime the
            // prefix cache with the incident field for the next return.
            self.routes.sort_by(|a, b| {
                a.projection(scene)
                    .length_mm
                    .total_cmp(&b.projection(scene).length_mm)
            });
        } else if self.routes.len() > 16 {
            return Err("Folded paths exceed 16 detector arrivals.".into());
        }
        Ok(())
    }

    fn advance(
        &mut self,
        p: &Part,
        mut step: Step,
        mut route: Route,
        pending: &mut Vec<(Ray, Route)>,
    ) -> Result<(), String> {
        if matches!(p.kind, Source | Plate | Probe) {
            if self.routes.len() >= MAX_ROUTES {
                return Err(format!(
                    "Folded paths exceed {MAX_ROUTES} detector arrivals. Reduce the visit limit."
                ));
            }
            route.0.push(step);
            if p.kind == Probe {
                pending.push((step.ray, route.clone()));
            }
            self.routes.push(route);
            return Ok(());
        }
        if matches!(p.kind, Splitter | Dichroic | PolarSplit) {
            let mut side = route.clone();
            let reflection = Step {
                reflect: true,
                ..step
            };
            side.0.push(reflection);
            pending.push((reflection.after(p), side));
        }
        step.reflect = p.kind == Flat;
        route.0.push(step);
        pending.push((step.after(p), route));
        Ok(())
    }

    pub fn receiver(&self, id: Option<usize>) -> Result<usize, String> {
        if let Some(id) = id {
            if self.routes.iter().any(|r| r.receiver() == id) {
                return Ok(id);
            }
            return Err(
                "The selected detector has no arriving ray. Choose a connected port.".into(),
            );
        }
        Ok(self
            .routes
            .iter()
            .map(Route::receiver)
            .filter(|&i| i != self.source)
            .min()
            .unwrap_or(self.source))
    }
}
