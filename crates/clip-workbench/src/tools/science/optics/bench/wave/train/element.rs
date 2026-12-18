//! Unfolded, paraxial screens. Refractive elements impose the optical path
//! along an axial chord and normal-incidence complex transmission once.
use super::super::super::{
    V,
    fresnel::Boundary,
    grin,
    lens::{Form, Prescription},
};
use super::sampling::PhaseCheck;
use super::*;
use clip_optics::{
    field::{jones, phasor},
    pupil::disk,
};

struct Glass<'a> {
    part: &'a Part,
    prescription: Prescription,
    index: [f64; 3],
    amplitude: C,
    attenuation: f64,
}

impl<'a> Glass<'a> {
    fn new(part: &'a Part, nm: f64) -> Self {
        let prescription = part
            .lens
            .clone()
            .unwrap_or_else(|| Prescription::from_part(part));
        let mut amplitude = C::from(1.);
        let mut index = [1.; 3];
        for i in 0..=prescription.layers {
            let (a, b) = prescription.media(part, i, nm);
            amplitude *= Boundary::new([a, b], 1., part.film, nm).amplitudes().t[0];
            if let Some(n) = index.get_mut(i) {
                *n = b;
            }
        }
        Self {
            part,
            prescription,
            index,
            amplitude,
            attenuation: part.transmission(nm).clamp(0., 1.),
        }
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
            Slab => Some((p.thick, p.thick * (self.index[0] - 1.))),
            Grin => {
                let mut n = 0.;
                // Integrate the same index profile used by eikonal rays on
                // an undeflected path through the meridional slice.
                for i in 0..16 {
                    let z = ((i as f64 + 0.5) / 16. - 0.5) * p.thick;
                    n += grin::index_and_grad(
                        p.grin_profile,
                        self.index[0],
                        p.grin_delta,
                        p.thick * 0.5,
                        p.half,
                        V::new(z, y),
                    )
                    .0;
                }
                Some((p.thick, p.thick * (n / 16. - 1.)))
            }
            _ => {
                let mut prev = self.depth(0, x, y)?;
                let mut length = 0.;
                let mut opd = 0.;
                for i in 0..self.prescription.layers {
                    let next = self.depth(i + 1, x, y)?;
                    let width = next - prev;
                    if width <= 0. {
                        return None;
                    }
                    length += width;
                    opd += (self.index[i] - 1.) * width;
                    prev = next;
                }
                Some((length, opd))
            }
        }
    }

    fn apply(&self, field: &mut Jones, dy: f64, warnings: &mut Vec<String>) -> Result<(), String> {
        let g = field.grid();
        let r = self.part.half;
        let mut invalid = false;
        let mut sampling = PhaseCheck::new(g.side());
        field.map(|x, y, beam| {
            let y = y - dy;
            if x * x + y * y > r * r {
                sampling.track(None);
                return [C::default(); 2];
            }
            let Some((length, opd)) = self.path(x, y) else {
                invalid = true;
                sampling.track(None);
                return [C::default(); 2];
            };
            sampling.track(Some([opd / g.wavelength_mm(); 2]));
            let t = self.amplitude
                * self.attenuation.powf(length / 20.)
                * phasor(opd / g.wavelength_mm());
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

fn transmit(part: &Part, beam: [C; 2], h: f64, nm: f64) -> [C; 2] {
    let l = part.light;
    match part.kind {
        Filter => attenuate(beam, part.filter_transmission(h, nm).sqrt()),
        Polarizer => jones::element(
            beam,
            l.axis + l.gradient * h,
            [C::from(1.), C::from(l.leakage.sqrt())],
        ),
        Rotator => {
            let (s, c) = (l.axis + l.gradient * h).to_radians().sin_cos();
            [beam[0] * c - beam[1] * s, beam[0] * s + beam[1] * c]
        }
        _ => beam,
    }
}

fn retarder(field: &mut Jones, p: &Part, dy: f64, notes: &mut Vec<String>) {
    let g = field.grid();
    let mut sampling = PhaseCheck::new(g.side());
    field.map(|x, y, v| {
        let y = y - dy;
        if x * x + y * y > p.half * p.half {
            sampling.track(None);
            return v;
        }
        let (axis, paths) = p.light.retarder([x / p.half, y / p.half], 1.);
        let cycles = paths.map(|d| d / g.nm());
        sampling.track(Some(cycles));
        jones::element(v, axis, cycles.map(phasor))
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
    c.propagate(field, p.thick, cancel)?;
    field.map(stop);
    notes.push("Crystal includes coherent internal reflections and stops at both faces. Internal clipping and optical activity are omitted.".into());
    Ok(())
}

pub(super) fn apply(
    field: &mut Jones,
    p: &Part,
    origin: f64,
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let g = field.grid();
    let dy = p.pos.y - origin;
    let r = p.half;
    let pitch = g.pitch_mm();
    match p.kind {
        Thin => {
            let f = if p.negative { -p.focal } else { p.focal };
            if r.min(g.span_mm() / 2f64.sqrt() + dy.abs()) * pitch
                > g.wavelength_mm() * f.abs() * 0.5
            {
                warnings.push("Thin lens phase may alias. Narrow the input window or increase the grid resolution.".into());
            }
            field.lens(f, [0., dy], Some(r))?;
        }
        Slab if p.crystal.is_some() => {
            crystal(field, p, dy, warnings, cancel)?;
        }
        Thick | Slab | Grin => Glass::new(p, g.nm()).apply(field, dy, warnings)?,
        Stop | Blocker => field.map(|x, y, v| {
            let a = disk(x, y - dy, r, pitch);
            attenuate(v, if p.kind == Stop { a } else { 1. - a })
        }),
        Plate => field.map(|_, y, v| {
            if (y - dy).abs() <= r {
                v
            } else {
                [C::default(); 2]
            }
        }),
        SlitMask => field.map(|_, y, v| {
            let open = (0..8)
                .filter(|i| !p.slit_mask_blocks(y - dy + (*i as f64 - 3.5) * pitch / 8.))
                .count();
            attenuate(v, open as f64 / 8.)
        }),
        Retarder => retarder(field, p, dy, warnings),
        Filter | Polarizer | Rotator => field.map(|x, y, v| {
            let y = y - dy;
            if x * x + y * y <= r * r {
                transmit(p, v, y / r, g.nm())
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
