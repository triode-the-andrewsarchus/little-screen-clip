//! Coherent 4f processing keeps both polarization amplitudes up to detection.
//! Only the viewing analyzer is allowed to discard their relative phase.
use super::{
    process::{Band, Incident, Plane, ResultSet, cancelled},
    *,
};
use clip_optics::{field::jones::stokes, relay::Front};
use std::borrow::Cow;

impl Assets {
    pub fn imported(&self, grid: Grid) -> Result<&Jones, String> {
        let field = self
            .complex
            .as_deref()
            .ok_or("Open a complex field first.")?;
        if field.grid() != grid {
            return Err(
                "Imported sampling has changed. Restore the field grid to continue.".into(),
            );
        }
        Ok(field)
    }
}

impl Incident {
    /// Adaptive masks on an imported pair need a specified reference
    /// component. The fixed mask still acts on the full vector field.
    pub fn reference(&self, s: &Settings) -> &Front {
        if s.p_component
            && let Some(p) = &self.partner
        {
            p
        } else {
            &self.front
        }
    }

    fn pair(&self, settings: &Settings, plane: fn(&Front) -> &Field) -> Result<Jones, String> {
        let field = plane(&self.front).clone();
        if let Some(p) = &self.partner {
            Jones::new(field, plane(p).clone())
        } else {
            let axis = settings.polarized.launch;
            Ok(Jones::polarized(
                field,
                axis.angle_deg,
                axis.ellipticity_deg,
            ))
        }
    }

    fn amplitude(&self) -> Result<Cow<'_, Field>, String> {
        let obj = &self.front.object;
        let Some(p) = &self.partner else {
            return Ok(Cow::Borrowed(obj));
        };
        let power = obj
            .samples()
            .iter()
            .zip(p.object.samples())
            .map(|(s, p)| s.norm_sqr() + p.norm_sqr());
        emitter::magnitude(obj.grid(), power).map(Cow::Owned)
    }
}

impl Band<'_> {
    pub fn coherent_pair(
        &self,
        r: &mut ResultSet,
        colors: &mut display::ColorPlanes,
        beam: &Incident,
        mask: Field,
    ) -> Result<(), String> {
        let s = self.s;
        let relay = s.relay;
        let spectrum = beam.pair(s, |f| &f.spectrum)?;
        let frame = relay.finish_jones(&spectrum, &mask, s.polarized.pupil, self.cancel)?;
        cancelled(self.cancel)?;
        let states: Vec<_> = frame.out.samples().map(stokes).collect();
        let signal = s.polarized.readings(&states);
        let m = relay.magnification(self.nm);
        let ratio = if relay.model == Model::Ideal {
            relay.magnification(self.reference_nm) / m
        } else {
            1.
        };
        colors.add(
            self.channel,
            beam.amplitude()?.as_ref(),
            frame.out.components()[0],
            &signal,
            m,
            ratio,
        );
        colors
            .stokes
            .add(self.channel, &states, frame.out.grid(), ratio);
        for front in std::iter::once(&beam.front).chain(beam.partner.iter()) {
            r.warnings.extend(front.warnings.iter().cloned());
        }
        r.warnings.extend(frame.warnings);
        if self.reference() {
            r.jones_relay = true;
            r.magnification = m;
            r.central_nm = self.nm;
            r.detected = signal;
            r.jones(Plane::Object, beam.pair(s, |f| &f.object)?);
            r.jones(Plane::Spectrum, spectrum);
            r.scalar(Plane::Mask, mask);
            r.jones(Plane::Filtered, frame.filtered);
            r.jones(Plane::Output, frame.out);
            r.store_response(frame.response)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
