//! Space-invariant vector imaging with a nonuniform Jones pupil.
//! Fourier transform its four complex entries *before* forming the
//! Mueller point-spread matrix. Each real input Stokes channel feeds
//! two complex convolutions producing I+iQ and U+iV.
//!
//! See [McGuire and Chipman, JOSA A 7, 1614](https://doi.org/10.1364/JOSAA.7.001614).
use super::*;
use crate::field::jones::Matrix;

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

pub(super) struct Impulse<'a> {
    entries: [Field; 4],
    output: Grid,
    ideal_peak: f64,
    cancel: &'a AtomicBool,
}

pub(super) struct Signal([Field; 2]);

impl Signal {
    pub fn at(&self, i: usize) -> Stokes {
        let [a, b] = self.0.each_ref().map(|f| f.data[i]);
        [a.re.max(0.), a.im, b.re, b.im]
    }

    pub fn states(&self) -> Vec<Stokes> {
        (0..self.0[0].grid.size()).map(|i| self.at(i)).collect()
    }
}

impl<'a> Impulse<'a> {
    pub fn new(
        mut a: Field,
        element: PolarMask,
        output: Grid,
        selector: impl Fn(usize) -> C,
        cancel: &'a AtomicBool,
    ) -> Result<Self, String> {
        check(cancel)?;
        let g = a.grid();
        let plate = Plate::new(element, g.nm());
        let [mut b, mut c, mut d] = std::array::from_fn(|_| Field {
            grid: g,
            data: vec![C::default(); g.size()],
        });
        let mut ideal = 0.;
        for i in 0..g.size() {
            if i % 16384 == 0 {
                check(cancel)?;
            }
            let h = plate.matrix(g.xy(i), a.data[i]);
            let factor = selector(i);
            let entries = h.0.map(|z| z * factor);
            // Flat phase and aligned polarizations, keeping the total
            // local unpolarized throughput (Frobenius Cauchy bound).
            ideal += (0.5 * entries.iter().map(C::norm_sqr).sum::<f64>()).sqrt();
            [a.data[i], b.data[i], c.data[i], d.data[i]] = entries;
        }
        let mut entries = [a, b, c, d];
        for f in &mut entries {
            check(cancel)?;
            f.fft(false);
        }
        Ok(Self {
            entries,
            output,
            ideal_peak: (ideal / g.side() as f64).powi(2),
            cancel,
        })
    }

    pub fn response(self) -> Response {
        let [mut h, b, c, d] = self.entries;
        for (i, z) in h.data.iter_mut().enumerate() {
            *z = C::from(
                0.5 * (z.norm_sqr()
                    + b.data[i].norm_sqr()
                    + c.data[i].norm_sqr()
                    + d.data[i].norm_sqr()),
            );
        }
        h.grid = self.output;
        Response::from_intensity(h, self.ideal_peak)
    }

    fn project(&self, kernel: &mut Field, basis: Stokes, pair: usize) -> Result<(), String> {
        let components = self.entries.each_ref().map(Field::samples);
        crate::try_tiles(kernel.data.chunks_mut(8192).enumerate(), |(block, row)| {
            check(self.cancel)?;
            for (i, z) in row.iter_mut().enumerate() {
                let h = Matrix(components.map(|data| data[block * 8192 + i]));
                let v = h.transfer(basis);
                *z = C::new(v[pair * 2], v[pair * 2 + 1]);
            }
            Ok::<_, String>(())
        })?;
        kernel.fft(false);
        Ok(())
    }

    /// Leave dark Stokes columns out of the transform entirely. This
    /// avoids three source and six kernel FFTs for unpolarized photos.
    fn transform_column(
        &self,
        input: &mut Field,
        object: &impl Fn(usize) -> Stokes,
        column: usize,
    ) -> Result<bool, String> {
        let mut active = false;
        for (i, row) in input.data.chunks_mut(16384).enumerate() {
            check(self.cancel)?;
            for (j, z) in row.iter_mut().enumerate() {
                *z = C::from(object(i * 16384 + j)[column]);
                active |= z.re != 0.;
            }
        }
        if active {
            input.fft(true);
        }
        Ok(active)
    }

    /// Reuse the source transform across output pairs. The inverse
    /// transform on the input includes the ordinary 4f inversion.
    pub fn integrate(
        &self,
        source: Grid,
        object: impl Fn(usize) -> Stokes,
    ) -> Result<Signal, String> {
        let gain = (source.pitch_mm() / self.output.pitch_mm()).powi(2) / source.side() as f64;
        let blank = || Field {
            grid: self.output,
            data: vec![C::default(); source.size()],
        };
        let mut result = [blank(), blank()];
        let mut kernel = blank();
        let mut input = blank();
        for column in 0..4 {
            let mut channel = [0.; 4];
            channel[column] = 1.;
            if !self.transform_column(&mut input, &object, column)? {
                continue;
            }
            for (pair, signal) in result.iter_mut().enumerate() {
                self.project(&mut kernel, channel, pair)?;
                for ((v, k), p) in signal.data.iter_mut().zip(&kernel.data).zip(&input.data) {
                    *v += *k * p * gain;
                }
            }
        }
        for field in &mut result {
            check(self.cancel)?;
            field.fft(true);
        }
        Ok(Signal(result))
    }
}

pub(super) fn image(
    source: &Emitter,
    mask: &Field,
    element: PolarMask,
    output: Grid,
    mean: Stokes,
    cancel: &AtomicBool,
) -> Result<Image, String> {
    let g = mask.grid();
    let plate = Plate::new(element, g.nm());
    let mut masked = Vec::with_capacity(g.size());
    for (i, &sample) in mask.data.iter().enumerate() {
        if i % 16384 == 0 {
            check(cancel)?;
        }
        masked.push(plate.matrix(g.xy(i), sample).transfer(mean)[0].max(0.));
    }
    let h = Impulse::new(mask.clone(), element, output, |_| C::from(1.), cancel)?;
    let detector = h.integrate(source.grid, |i| source.states[i])?.states();
    Ok(Image {
        detector,
        masked,
        response: h.response(),
    })
}
