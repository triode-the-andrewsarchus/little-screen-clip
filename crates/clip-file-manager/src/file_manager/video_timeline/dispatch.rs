//! Divide a bounded decoder budget across visible video jobs after probing.
use super::super::media::VideoMetadata;
use std::sync::LazyLock;

pub(super) const MAX_FILES: usize = 4;
pub(super) static FILE_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    std::thread::available_parallelism()
        .map_or(MAX_FILES, usize::from)
        .clamp(1, MAX_FILES)
});

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub indexed_gpu: bool,
    pub stream: StreamDecoder,
    pub decoder_threads: u8,
    cpu_workers: usize,
    gpu_workers: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StreamDecoder {
    Library,
    Progressive,
    Timelens,
    TimelensGpu,
}

impl StreamDecoder {
    fn choose(
        codec: &str,
        pixels: u64,
        bytes: u64,
        duration: u64,
        interval: u64,
        threads: u8,
    ) -> Self {
        let frames = duration.div_ceil(interval.max(1));
        let total = pixels.saturating_mul(frames);
        // HEVC captures at 24 fps favored CPU through about 60 UHD frames
        // per thread. A busy folder reaches the GPU crossover much sooner.
        if codec == "hevc" && (duration > 600_000 || total >= 512_000_000 * u64::from(threads)) {
            return Self::TimelensGpu;
        }
        // The library samples ordinary frames only through two minutes.
        // Keep the existing codec set for small clips and use the measured
        // H.264/HEVC path for larger sources within the worker pixel limit.
        let small = duration <= 30_000 && pixels <= 1280 * 720;
        if !(1..=120_000).contains(&duration)
            || !(1..=4096 * 2160).contains(&pixels)
            || bytes >= 512 * 1024 * 1024
            || !(small || matches!(codec, "h264" | "hevc"))
        {
            return Self::Timelens;
        }
        if total <= 128_000_000 {
            Self::Library
        } else {
            Self::Progressive
        }
    }
}
impl Policy {
    pub fn for_video(video: &VideoMetadata, peers: usize) -> Self {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        Self::choose(
            &video.codec,
            video.dimensions,
            video.size_bytes,
            video.duration_ms,
            video.frame_interval_ms,
            peers,
            cores,
        )
    }
    fn choose(
        codec: &str,
        dimensions: (u32, u32),
        bytes: u64,
        duration: u64,
        interval: u64,
        peers: usize,
        cores: usize,
    ) -> Self {
        let peers = peers.clamp(1, 4).min(cores.max(1));
        let pixels = u64::from(dimensions.0) * u64::from(dimensions.1);
        let budget = cores.clamp(1, 16);
        let heavy = bytes >= 512 * 1024 * 1024 || duration >= 1_800_000 || pixels >= 2_000_000;
        // A sequential decoder can work on several frames at once. Indexed
        // timelines divide the same share among independent keyframe readers.
        let share = (budget / peers).clamp(1, 8);
        let cpu_workers = if heavy { share } else { share.min(4) };
        let decoder_threads = if duration <= 1_000 && !heavy {
            share.min(2)
        } else {
            share
        };
        // Large HEVC includes cropped/portrait 4K pictures, not just width >=3840.
        let indexed_gpu =
            (codec == "h264" && pixels >= 2_000_000) || (codec == "hevc" && pixels >= 4_000_000);
        let gpu_workers = if peers == 1 { 4 } else { 2 }.min(cpu_workers);
        Self {
            indexed_gpu,
            decoder_threads: decoder_threads as u8,
            stream: StreamDecoder::choose(
                codec,
                pixels,
                bytes,
                duration,
                interval,
                decoder_threads as u8,
            ),
            cpu_workers,
            gpu_workers,
        }
    }
    pub fn workers(self, gpu: bool) -> usize {
        if gpu {
            self.gpu_workers
        } else {
            self.cpu_workers
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_cropped_4k_uses_four_gpu_workers_and_eight_cpu_fallback_workers() {
        let policy = Policy::choose("hevc", (2862, 2158), 4_400_000_000, 5_500_000, 40, 1, 32);
        assert!(policy.indexed_gpu);
        assert_eq!(policy.workers(true), 4);
        assert_eq!(policy.workers(false), 8);
    }
    #[test]
    fn batches_divide_cpu_budget_and_limit_gpu_contexts() {
        for peers in 1..=4 {
            let policy = Policy::choose(
                "hevc",
                (1920, 1080),
                1_600_000_000,
                1_500_000,
                40,
                peers,
                16,
            );
            assert!(!policy.indexed_gpu);
            assert!(policy.workers(false) * peers <= 16);
        }
        let gpu = Policy::choose("h264", (1920, 1080), 2_000_000_000, 3_000_000, 40, 3, 32);
        assert!(gpu.indexed_gpu);
        assert_eq!(gpu.workers(true), 2);
    }
    #[test]
    fn sequential_decoders_share_the_cpu_budget_and_skip_tiny_batches() {
        let clip = |peers, cores, duration| {
            Policy::choose("vp8", (1280, 720), 1_000_000, duration, 40, peers, cores)
        };
        assert_eq!(clip(1, 32, 27_000).decoder_threads, 8);
        assert_eq!(clip(4, 32, 27_000).decoder_threads, 4);
        assert_eq!(clip(3, 8, 27_000).decoder_threads, 2);
        assert_eq!(clip(4, 2, 27_000).decoder_threads, 1);
        assert_eq!(clip(1, 16, 800).decoder_threads, 2);
    }

    #[test]
    fn hevc_streaming_accounts_for_frame_count_and_shared_cpu() {
        use StreamDecoder::*;
        let row = |size, duration, interval, peers| {
            Policy::choose("hevc", size, 1_000_000, duration, interval, peers, 16).stream
        };
        assert_eq!(row((1920, 1080), 6_000, 42, 1), Progressive);
        assert_eq!(row((3840, 2160), 20_000, 42, 1), Progressive);
        assert_eq!(row((2160, 3840), 20_000, 42, 4), TimelensGpu);
        assert_eq!(row((3840, 2160), 20_000, 17, 1), TimelensGpu);
        assert_eq!(row((320, 240), 610_000, 1_000, 1), TimelensGpu);
        assert_eq!(row((u32::MAX, u32::MAX), 2, 0, 1), TimelensGpu);
    }
    #[test]
    fn direct_sampling_stays_bounded_by_duration_size_and_hd_frame_count() {
        use StreamDecoder::*;
        let route = |size, ms, interval| {
            Policy::choose("h264", size, 1_000_000, ms, interval, 1, 16).stream
        };
        assert_eq!(route((720, 1280), 2_000, 40), Library);
        assert_eq!(route((720, 1280), 30_000, 40), Progressive);
        assert_eq!(route((720, 1280), 120_000, 40), Progressive);
        assert_eq!(route((720, 1280), 120_001, 40), Timelens);
        assert_eq!(route((720, 1280), 0, 40), Timelens);
        assert_eq!(route((1080, 1920), 6_000, 34), Progressive);
        assert_eq!(route((3840, 2160), 1_000, 42), Progressive);
        assert_eq!(route((4096, 2161), 1_000, 42), Timelens);
        assert_eq!(
            StreamDecoder::choose("vp8", 1280 * 720, 1_000_000, 27_000, 40, 4),
            Progressive
        );
        assert_eq!(
            StreamDecoder::choose("vp8", 1280 * 720, 1_000_000, 30_001, 40, 4),
            Timelens
        );
        assert_eq!(
            StreamDecoder::choose("vp9", 1920 * 1080, 1_000_000, 1_000, 40, 4),
            Timelens
        );
        assert_eq!(
            StreamDecoder::choose("h264", 1280 * 720, 512 * 1024 * 1024, 1_000, 40, 4),
            Timelens
        );
    }
    #[test]
    fn small_files_and_low_core_machines_have_bounded_dispatch() {
        let light = Policy::choose("av1", (640, 360), 10_000_000, 700_000, 40, 1, 32);
        let long = Policy::choose("av1", (640, 360), 10_000_000, 2_000_000, 40, 1, 32);
        assert_eq!(light.workers(false), 4);
        assert_eq!(long.workers(false), 8);
        let large = Policy::choose("hevc", (1920, 1080), 1_000_000_000, 700_000, 40, 1, 32);
        assert_eq!(large.workers(false), 8);
        let limited = Policy::choose("h264", (1920, 1080), 2_000_000_000, 3_000_000, 40, 4, 2);
        assert_eq!(limited.workers(true), 1);
        assert_eq!(limited.workers(false), 1);
    }
}
