//! An explicit render owns at most one cuFFT plan. The calling worker
//! reuses it for the same square grid across planes, colors, and modes.
//! Concurrent requests, CPU-only previews, and worker tiles are isolated.
#[cfg(all(feature = "cuda-fft", target_os = "linux", target_arch = "x86_64"))]
mod cuda;

/// Whether this build includes a run-time CUDA loader. The driver and
/// cuFFT are first accessed when a worker explicitly requests a batch.
pub const COMPILED: bool = cfg!(all(
    feature = "cuda-fft",
    target_os = "linux",
    target_arch = "x86_64"
));

#[derive(Debug, Default)]
pub struct Report {
    pub device: Option<String>,
    pub transforms: usize,
    pub fallback: Option<String>,
}

/// Run a synchronous optical calculation on the current worker. Request
/// double-precision GPU transforms of exactly this side. On failure the
/// same unmodified field is transformed on the CPU, once. The report
/// distinguishes mixed execution from a fully accelerated batch.
pub fn batch<T>(side: usize, calculate: impl FnOnce() -> T) -> (T, Report) {
    #[cfg(all(feature = "cuda-fft", target_os = "linux", target_arch = "x86_64"))]
    {
        cuda::run(side, calculate)
    }
    #[cfg(not(all(feature = "cuda-fft", target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = side;
        (
            calculate(),
            Report {
                fallback: Some("CUDA support is unavailable in this build.".into()),
                ..Report::default()
            },
        )
    }
}

#[cfg(all(feature = "cuda-fft", target_os = "linux", target_arch = "x86_64"))]
pub(super) use cuda::transform;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        C,
        field::{Field, Grid},
        relay::photograph::Layout,
    };

    fn fixture(grid: Grid) -> Field {
        Field::generate(grid, |x, y| {
            C::new((31. * x + 7. * y * y).cos(), (5. * y - 2. * x).sin())
        })
    }

    #[test]
    fn invalid_plan_runs_calculation_once_and_preserves_the_cpu_result() {
        verify_fallback(usize::MAX);
    }

    #[test]
    #[ignore = "run in an isolated test process with CUDA_VISIBLE_DEVICES empty"]
    fn unavailable_device_uses_cpu_for_valid_sizes() {
        verify_fallback(32);
    }

    fn verify_fallback(side: usize) {
        let mut result = fixture(Grid::new(32, 0.01, 525.).unwrap());
        let mut reference = result.clone();
        reference.fft(false);
        let mut calls = 0;
        let (value, report) = batch(side, || {
            calls += 1;
            result.fft(false);
            17
        });
        assert_eq!((value, calls, report.transforms), (17, 1, 0));
        assert!(report.fallback.is_some());
        assert_eq!(result.samples(), reference.samples());
        reference.fft(true);
        result.fft(true);
        assert_eq!(result.samples(), reference.samples());
    }

    #[test]
    #[ignore = "requires CUDA and cuFFT on device zero"]
    fn device_matches_cpu_spectrum_round_trip_and_parseval_across_radices() {
        for n in [24, 50, 128, 540, 1080, 2048] {
            let grid = Layout::new([n; 2], 1.).unwrap().grid(3., 532.).unwrap();
            let original = fixture(grid);
            let mut expected = original.clone();
            expected.fft(false);
            let mut field = original.clone();
            let (_, report) = batch(grid.side(), || {
                field.fft(false);
                let error = field
                    .samples()
                    .iter()
                    .zip(expected.samples())
                    .map(|(a, b)| (a - b).norm())
                    .fold(0f64, f64::max);
                assert!(error < 1e-10, "{n}² complex spectrum error {error}");
                let conservation = (field.power() / original.power() - 1.).abs();
                eprintln!("N={n}, Δcomplex={error:e}, Δpower={conservation:e}");
                assert!(conservation < 5e-12, "{n}² Parseval error {conservation}");
                let (_, report) = batch(0, || {
                    let mut other = original.clone();
                    other.fft(false);
                    assert_eq!(other.samples(), expected.samples());
                });
                assert!(report.fallback.is_some());
                field.fft(true);
            });
            assert_eq!(report.transforms, 2, "{report:?}");
            assert!(report.fallback.is_none());
            assert!(
                field
                    .samples()
                    .iter()
                    .zip(original.samples())
                    .all(|(a, b)| (a - b).norm() < 1e-11)
            );
        }
    }
}
