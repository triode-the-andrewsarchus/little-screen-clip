//! Unfolded, paraxial screens. Refractive elements impose the optical path
//! along an axial chord and normal-incidence complex transmission once.
use super::super::super::{
    fresnel::Boundary,
    lens::{Form, Prescription},
};
use super::*;
use clip_optics::{
    field::{PhaseCheck, jones, phasor},
    pupil::disk,
};

struct Glass<'a> {
    part: &'a Part,
    prescription: Prescription,
    index: [f64; 3],
    amplitude: C,
    /// Log field transmission per millimeter for each cemented glass.
    log_gain: [f64; 3],
    gradient: Option<clip_optics::gradient::Medium>,
}

impl<'a> Glass<'a> {
    fn new(part: &'a Part, nm: f64) -> Result<Self, String> {
        let prescription = part.lens.unwrap_or_else(|| Prescription::from_part(part));
        let mut amplitude = C::from(1.);
        let mut index = [1.; 3];
        let film = part.film_at(nm);
        for i in 0..=prescription.layers {
            let (a, b) = prescription.media(part, i, nm);
            amplitude *= Boundary::new([a, b], 1., film, nm).amplitudes().t[0];
            if let Some(n) = index.get_mut(i) {
                *n = b;
            }
        }
        Ok(Self {
            part,
            prescription,
            index,
            amplitude,
            log_gain: std::array::from_fn(|i| part.glass_transmission(nm, i).ln() / 20.),
            gradient: (part.kind == Grin).then(|| part.gradient(nm)).transpose()?,
        })
    }
    fn depth(&self, i: usize, x: f64, y: f64) -> Option<f64> {
        let lens = &self.prescription;
        let face = lens.faces[i];
        let half = self.part.half;
        let sag = match lens.form {
            Form::Anamorphic => face.biconic_profile(y, x, half)?.0,
            Form::HorizontalPower => face.profile(x * x, half)?.0,
            Form::VerticalPower => face.profile(y * y, half)?.0,
            Form::Round => face.profile(x * x + y * y, half)?.0,
        };
        Some(lens.vertex(i, self.part.thick) + sag)
    }

    fn path(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let p = self.part;
        match p.kind {
            Slab => Some((p.thick * self.log_gain[0], p.thick * (self.index[0] - 1.))),
            _ => {
                let mut prev = self.depth(0, x, y)?;
                let mut log_gain = 0.;
                let mut opd = 0.;
                for i in 0..self.prescription.layers {
                    let next = self.depth(i + 1, x, y)?;
                    let width = next - prev;
                    if width <= 0. {
                        return None;
                    }
                    log_gain += self.log_gain[i] * width;
                    opd += (self.index[i] - 1.) * width;
                    prev = next;
                }
                Some((log_gain, opd))
            }
        }
    }

    fn apply_gradient(
        &self,
        profile: &clip_optics::gradient::Medium,
        field: &mut Jones,
        dy: f64,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        let g = field.grid();
        let p = self.part;
        let mut check = PhaseCheck::new(g.side());
        let mut row = None;
        let mut unresolved = false;
        let film = p.film_at(g.nm());
        let mut transmission = C::default();
        let mut phase = 0.;
        field.try_map(|x, y, v| {
            let y = y - dy;
            if x * x + y * y > p.half * p.half {
                check.track(None);
                return Ok::<_, String>([C::default(); 2]);
            }
            if row != Some(y) {
                let error = "Undefined gradient index. Check the formula and block dimensions.";
                let [opd, coarse] = profile.chord(y, p.grin_steps).ok_or(error)?;
                unresolved |= (opd - coarse).abs() > g.wavelength_mm() * 0.125;
                let a = profile.at(-p.thick * 0.5, y).ok_or(error)?;
                let b = profile.at(p.thick * 0.5, y).ok_or(error)?;
                phase = opd / g.wavelength_mm();
                let interface = |media| Boundary::new(media, 1., film, g.nm()).amplitudes().t[0];
                transmission = interface([1., a])
                    * interface([b, 1.])
                    * (self.log_gain[0] * p.thick).exp()
                    * phasor(phase);
                row = Some(y);
            }
            check.track(Some([phase; 2]));
            Ok(v.map(|z| z * transmission))
        })?;
        if unresolved {
            notes.push("GRIN path changes by over ⅛ wave when refining. Increase the block's integration steps.".into());
        }
        if check.alias {
            notes.push("GRIN phase changes by more than half a cycle per sample. Reduce Δn or refine the grid.".into());
        }
        Ok(())
    }

    fn apply(&self, field: &mut Jones, dy: f64, warnings: &mut Vec<String>) -> Result<(), String> {
        let g = field.grid();
        let r = self.part.half;
        if let Some(profile) = &self.gradient {
            warnings.push(
                "GRIN is an axial phase screen. Use the ray views to see bending inside the block."
                    .into(),
            );
            return self.apply_gradient(profile, field, dy, warnings);
        }
        let mut invalid = false;
        let mut sampling = PhaseCheck::new(g.side());
        field.map(|x, y, beam| {
            let y = y - dy;
            if x * x + y * y > r * r {
                sampling.track(None);
                return [C::default(); 2];
            }
            let Some((log_gain, opd)) = self.path(x, y) else {
                invalid = true;
                sampling.track(None);
                return [C::default(); 2];
            };
            sampling.track(Some([opd / g.wavelength_mm(); 2]));
            let t = self.amplitude * log_gain.exp() * phasor(opd / g.wavelength_mm());
            beam.map(|a| a * t)
        });
        if invalid {
            return Err(
                "Glass surfaces cross or leave the usable profile. Check the lens prescription."
                    .into(),
            );
        }
        if sampling.alias {
            warnings.push(format!(
                "{} OPD changes by more than half a wavelength per sample.",
                self.part.name()
            ));
        }
        Ok(())
    }
}

fn attenuate(beam: [C; 2], gain: f64) -> [C; 2] {
    beam.map(|v| v * gain)
}

// The physical positive plate axis projects with the signed cosine
// onto P. A return pass reverses both the plate height and apparent roll.
fn apparent_axis(axis: f64, cos: f64) -> f64 {
    if cos == 1. {
        return axis;
    }
    let (s, c) = axis.to_radians().sin_cos();
    (s * cos).atan2(c).to_degrees()
}
fn transmit(part: &Part, beam: [C; 2], h: f64, nm: f64, cos: f64) -> [C; 2] {
    let l = part.light;
    match part.kind {
        Filter => attenuate(beam, part.filter_transmission(h, nm).sqrt()),
        Polarizer => jones::element(
            beam,
            apparent_axis(l.axis + l.gradient * h, cos),
            [C::from(1.), C::from(l.leakage.sqrt())],
        ),
        Rotator => {
            let (s, c) = ((l.axis + l.gradient * h) * cos.signum())
                .to_radians()
                .sin_cos();
            [beam[0] * c - beam[1] * s, beam[0] * s + beam[1] * c]
        }
        _ => beam,
    }
}

fn retarder(field: &mut Jones, p: &Part, dy: f64, cos: f64, notes: &mut Vec<String>) {
    let g = field.grid();
    let mut sampling = PhaseCheck::new(g.side());
    field.map(|x, y, v| {
        let y = (y - dy) / cos;
        if x * x + y * y > p.half * p.half {
            sampling.track(None);
            return v;
        }
        let (axis, paths) = p.light.retarder([x / p.half, y / p.half], cos);
        let cycles = paths.map(|d| d / g.nm());
        sampling.track(Some(cycles));
        jones::element(v, apparent_axis(axis, cos), cycles.map(phasor))
    });
    if sampling.alias {
        notes.push("Retarder phase changes by over half a cycle per sample. Check discontinuities and increase sampling.".into());
    }
}

fn crystal(
    field: &mut Jones,
    p: &Part,
    dy: f64,
    notes: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let g = field.grid();
    let c = p
        .crystal
        .and_then(|plate| plate.medium(p, g.nm()))
        .ok_or("Wavelength outside the crystal dispersion range.")?;
    let stop = |x: f64, y: f64, beam: [C; 2]| {
        if x.hypot(y - dy) <= p.half {
            beam
        } else {
            [C::default(); 2]
        }
    };
    field.map(stop);
    if let Some(msg) = g.sampling_warning(p.thick, Propagation::Angular) {
        notes.push(format!("Crystal, conservative air bound · {msg}"));
    }
    let axis = nalgebra::Vector3::x();
    if let Some(f) = c.face(axis, nalgebra::Vector3::zeros()) {
        let e = f.separate(None, [1., 0., 0., 0.])[2].direction;
        let shift = p.thick * e.y / e.x;
        if shift.abs() > 0.25 * g.span_mm() {
            notes.push(format!("Crystal shifts the extraordinary beam by {shift:.3} mm. Enlarge the padded window to avoid periodic copies."));
        }
    }
    let layers = p.film_at(g.nm()).to_layers();
    c.propagate_coated(field, p.thick, &layers, cancel)?;
    field.map(stop);
    notes.push("Crystal includes coherent internal reflections and stops at both faces. Internal clipping and optical activity are omitted.".into());
    Ok(())
}

pub(super) fn plate(field: &mut Jones, dy: f64, r: f64) {
    field.map(|_, y, v| {
        if (y - dy).abs() <= r {
            v
        } else {
            [C::default(); 2]
        }
    });
}

pub(super) fn apply(
    field: &mut Jones,
    p: &Part,
    origin: f64,
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    apply_at(field, p, p.pos.y - origin, 1., warnings, cancel)
}

pub(super) fn apply_at(
    field: &mut Jones,
    p: &Part,
    dy: f64,
    cos: f64,
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let g = field.grid();
    let r = p.half;
    let pitch = g.pitch_mm();
    match p.kind {
        Thin => {
            if field.lens(p.signed_focal(), [0., dy], Some(r))? {
                warnings.push("Thin lens phase changes by more than π per sample. Narrow the input window or increase the grid resolution.".into());
            }
        }
        Slab if p.crystal.is_some() => {
            crystal(field, p, dy, warnings, cancel)?;
        }
        Thick | Slab | Grin => Glass::new(p, g.nm())?.apply(field, dy, warnings)?,
        Stop | Blocker => field.map(|x, y, v| {
            let a = disk(x, y - dy, r, pitch);
            attenuate(v, if p.kind == Stop { a } else { 1. - a })
        }),
        Plate => plate(field, dy, r),
        SlitMask => field.map(|_, y, v| {
            let open = (0..8)
                .filter(|i| !p.slit_mask_blocks(y - dy + (*i as f64 - 3.5) * pitch / 8.))
                .count();
            attenuate(v, open as f64 / 8.)
        }),
        Retarder => retarder(field, p, dy, cos, warnings),
        Filter | Polarizer | Rotator => field.map(|x, y, v| {
            let y = (y - dy) / cos;
            if x * x + y * y <= r * r {
                transmit(p, v, y / r, g.nm(), cos)
            } else {
                v
            }
        }),
        Probe => {}
        _ => {
            return Err(format!(
                "{} is unsupported in a forward wave train.",
                p.name()
            ));
        }
    }
    Ok(())
}
