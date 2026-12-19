use super::Report;
use crate::{C, relay::photograph::MAX_SIDE};
use cudarc::{
    cufft::{
        CudaFft, FftDirection,
        sys::{cufftType, double2},
    },
    driver::{CudaContext, CudaSlice, CudaStream},
};
use rayon::prelude::*;
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

struct Plan {
    stream: Arc<CudaStream>,
    fft: CudaFft,
    input: CudaSlice<double2>,
    output: CudaSlice<double2>,
    host: Vec<double2>,
}

fn driver_error(error: impl std::fmt::Debug) -> String {
    format!("CUDA reported {error:?}.")
}

// Dynamic symbol loading in cudarc can panic when a library or symbol is
// missing. Keep the boundary around the optional backend only. An error
// never causes the surrounding optical calculation to be run twice.
fn attempt<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f))
        .map_err(|_| "Could not use the NVIDIA driver or cuFFT library.".to_owned())?
}

impl Plan {
    fn create(n: usize) -> Result<(Self, String), String> {
        if !(8..=MAX_SIDE).contains(&n) || !n.is_multiple_of(2) {
            return Err("Unsupported FFT dimensions.".into());
        }
        let context = CudaContext::new(0).map_err(driver_error)?;
        let name = context.name().map_err(driver_error)?;
        let stream = context.new_stream().map_err(driver_error)?;
        let bytes = n * n * size_of::<double2>();
        // Keep headroom for the desktop and other compute jobs. The
        // reported free memory may change at any time, so all actual
        // allocations, including the plan's own workspace, are fallible.
        let reserve = 512 * 1024 * 1024;
        if context.mem_get_info().map_err(driver_error)?.0 < reserve + 4 * bytes {
            return Err("Insufficient free GPU memory for this grid.".into());
        }
        let fft = CudaFft::plan_2d(n as i32, n as i32, cufftType::CUFFT_Z2Z, stream.clone())
            .map_err(driver_error)?;
        if context.mem_get_info().map_err(driver_error)?.0 < reserve + 2 * bytes {
            return Err("Insufficient free GPU memory after creating the plan.".into());
        }
        let input = stream.alloc_zeros(n * n).map_err(driver_error)?;
        let output = stream.alloc_zeros(n * n).map_err(driver_error)?;
        let mut host = Vec::new();
        host.try_reserve_exact(n * n)
            .map_err(|_| "Cannot allocate FFT staging memory.")?;
        host.resize(n * n, double2 { x: 0., y: 0. });
        Ok((
            Self {
                stream,
                fft,
                input,
                output,
                host,
            },
            name,
        ))
    }

    fn execute(&mut self, inverse: bool) -> Result<(), String> {
        let direction = if inverse {
            FftDirection::Inverse
        } else {
            FftDirection::Forward
        };
        self.stream
            .memcpy_htod(&self.host, &mut self.input)
            .map_err(driver_error)?;
        self.fft
            .exec_z2z(&mut self.input, &mut self.output, direction)
            .map_err(driver_error)?;
        self.stream
            .memcpy_dtoh(&self.output, &mut self.host)
            .map_err(driver_error)?;
        self.stream.synchronize().map_err(driver_error)
    }
}

// Convert explicitly between differently aligned complex types, folding
// the centering phase and unitary gain into the transfer at each end.
fn convert<S: Sync, D: Send>(n: usize, src: &[S], dst: &mut [D], f: impl Fn(&S, f64) -> D + Sync) {
    let row = |(j, (out, input)): (usize, (&mut [D], &[S]))| {
        let mut sign = if j.is_multiple_of(2) { 1. } else { -1. };
        for (dest, value) in out.iter_mut().zip(input) {
            *dest = f(value, sign);
            sign = -sign;
        }
    };
    if let Some(pool) = crate::workers() {
        pool.install(|| {
            dst.par_chunks_exact_mut(n)
                .zip(src.par_chunks_exact(n))
                .enumerate()
                .for_each(row)
        });
    } else {
        dst.chunks_exact_mut(n)
            .zip(src.chunks_exact(n))
            .enumerate()
            .for_each(row);
    }
}

struct Batch {
    side: usize,
    plan: Option<Plan>,
    report: Report,
}

impl Batch {
    fn finish(&mut self) {
        if let Some(plan) = self.plan.take()
            && let Err(error) = attempt(|| {
                drop(plan);
                Ok(())
            })
        {
            self.report.fallback.get_or_insert(error);
        }
    }

    fn apply(&mut self, data: &mut [C], n: usize, inverse: bool) -> bool {
        let Some(plan) = self.plan.as_mut() else {
            return false;
        };
        if self.side != n || data.len() != plan.host.len() {
            return false;
        }
        convert(n, data, &mut plan.host, |z, s| double2 {
            x: z.re * s,
            y: z.im * s,
        });
        if let Err(error) = attempt(|| plan.execute(inverse)) {
            self.report.fallback = Some(error);
            self.finish();
            return false;
        }
        let gain = 1. / n as f64;
        convert(n, &plan.host, data, |z, s| C::new(z.x, z.y) * (s * gain));
        self.report.transforms += 1;
        true
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Batch>> = const { RefCell::new(None) };
}

// Restore a surrounding scope even when the user's calculation unwinds.
// All plans are retired on the same worker which created them.
struct Restore(Option<Batch>);
impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(mut batch) = ACTIVE.replace(self.0.take()) {
            batch.finish();
        }
    }
}

pub(super) fn run<T>(side: usize, calculate: impl FnOnce() -> T) -> (T, Report) {
    let mut report = Report::default();
    let plan = match attempt(|| Plan::create(side)) {
        Ok((plan, name)) => {
            report.device = Some(name);
            Some(plan)
        }
        Err(error) => {
            report.fallback = Some(error);
            None
        }
    };
    let _restore = Restore(ACTIVE.replace(Some(Batch { side, plan, report })));
    let output = calculate();
    let mut batch = ACTIVE.take().expect("scoped FFT batch");
    batch.finish();
    (output, batch.report)
}

pub(in crate::field) fn transform(data: &mut [C], n: usize, inverse: bool) -> bool {
    ACTIVE.with_borrow_mut(|batch| batch.as_mut().is_some_and(|b| b.apply(data, n, inverse)))
}
