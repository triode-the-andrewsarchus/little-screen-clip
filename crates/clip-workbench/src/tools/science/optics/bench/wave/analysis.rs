//! A virtual analyzer operates after propagation. During a drag reuse all
//! incident planes and Stokes samples, replacing only the two affected views.
use super::{
    display::{ColorPlanes, Tile, View},
    process::{Data, Plane, ResultSet, cancelled},
    *,
};
use std::{sync::atomic::AtomicBool, time::Instant};

impl ColorPlanes {
    /// Reuse the same RGB detector sampling for the first analysis and
    /// later angle changes. The central wavelength keeps f64 precision.
    pub fn compare(
        &mut self,
        r: &ResultSet,
        s: &Settings,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(detector) = &r.output_light {
            let basis = s.polarized.detector.basis();
            self.output.resize(r.detected.len(), [0.; 3]);
            for (i, rgb) in self.output.iter_mut().enumerate() {
                if i % 16384 == 0 {
                    cancelled(cancel)?;
                }
                let reference = r.detected[i] as f32;
                *rgb = [reference; 3];
                if s.rgb {
                    let pixel = &detector.map.pixels[i];
                    for c in [0, 2] {
                        rgb[c] = if s.polarized.analyze {
                            basis.analyze(pixel.state(Some(c))) as f32
                        } else {
                            pixel.i[c]
                        };
                    }
                }
            }
        }
        self.difference = self
            .output
            .iter()
            .zip(r.reference.iter())
            .map(|(rgb, base)| std::array::from_fn(|i| (rgb[i] - base[i]).abs()))
            .collect();
        Ok(())
    }
}

impl ResultSet {
    pub fn reanalyze(
        &self,
        ctx: &egui::Context,
        s: &Settings,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let start = Instant::now();
        let g = self
            .plane(Plane::Output)
            .ok_or("No detector to analyze.")?
            .field()
            .grid();
        if self.output_light.is_none() || self.reference.len() != g.size() {
            return Err("No polarized relay image is available.".into());
        }
        cancelled(cancel)?;
        let mut r = self.clone();
        let basis = s.polarized.detector.basis();
        for (i, value) in r.detected.iter_mut().enumerate() {
            if i % 16384 == 0 {
                cancelled(cancel)?;
            }
            let v = self.observed(Plane::Output, i);
            *value = if s.polarized.analyze {
                basis.analyze(v)
            } else {
                v[0]
            };
        }
        // The incoherent output field holds detected RMS amplitudes for
        // probing. A coherent Jones plane always stays before the analyzer.
        if r.emitter.is_some()
            && let Some((_, out)) = r.planes.iter_mut().find(|(p, _)| *p == Plane::Output)
        {
            let rms = emitter::magnitude(g, r.detected.iter().copied())?;
            *out = Arc::new(Data::Scalar(rms));
        }
        r.replace_views(ctx, s, cancel, g)?;
        r.millis = start.elapsed().as_millis();
        r.reanalyzed = true;
        Ok(r)
    }

    fn replace_views(
        &mut self,
        ctx: &egui::Context,
        s: &Settings,
        cancel: &AtomicBool,
        g: Grid,
    ) -> Result<(), String> {
        let mut colors = ColorPlanes::default();
        colors.compare(self, s, cancel)?;
        for tile in &mut self.tiles {
            let (bands, normalize) = match tile.view {
                View::Output => (&colors.output, s.normalize),
                View::Difference => (&colors.difference, false),
                _ => continue,
            };
            cancelled(cancel)?;
            let pixels = display::rgb(bands, g, normalize, s.exposure);
            *tile = Tile::new(ctx, tile.view, g, pixels);
        }
        self.difference = colors.difference.into_iter().map(|v| v[1]).collect();
        Ok(())
    }
}
