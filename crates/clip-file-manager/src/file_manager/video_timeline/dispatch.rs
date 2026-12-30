//! Divide a bounded decoder budget across visible video jobs after probing.
use super::super::media::VideoMetadata;
use std::sync::LazyLock;

pub(super) static FILE_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    std::thread::available_parallelism()
        .map_or(4, usize::from)
        .clamp(1, 4)
});

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub prefer_gpu: bool,
    pub sequential: bool,
    pub decoder_threads: u8,
    cpu_workers: usize,
    gpu_workers: usize,
}
impl Policy {
    pub fn for_video(video: &VideoMetadata, peers: usize) -> Self {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        Self::choose(
            &video.codec,
            video.dimensions,
            video.size_bytes,
            video.duration_ms,
            peers,
            cores,
        )
    }
    fn choose(
        codec: &str,
        dimensions: (u32, u32),
        bytes: u64,
        duration: u64,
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
        let prefer_gpu =
            (codec == "h264" && pixels >= 2_000_000) || (codec == "hevc" && pixels >= 4_000_000);
        let gpu_workers = if peers == 1 { 4 } else { 2 }.min(cpu_workers);
        Self {
            prefer_gpu,
            decoder_threads: decoder_threads as u8,
            sequential: !heavy
                && (1..=30_000).contains(&duration)
                && (1..=1280 * 720).contains(&pixels),
            cpu_workers,
            gpu_workers,
        }
    }
    pub fn hevc_timeline_gpu(
        self,
        (width, height): (u32, u32),
        duration_ms: u64,
        interval_ms: u64,
    ) -> bool {
        // Timelens samples ordinary frames up to ten minutes. In local 24 fps
        // captures GPU startup broke even at about 48 UHD frames per CPU
        // thread. Preserve the separate keyframe path for longer sources.
        const PIXELS_PER_THREAD: u64 = 384_000_000;
        let frames = duration_ms.div_ceil(interval_ms.max(1));
        let pixels = u64::from(width) * u64::from(height);
        duration_ms > 600_000
            || pixels.saturating_mul(frames) >= PIXELS_PER_THREAD * u64::from(self.decoder_threads)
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
        let policy = Policy::choose("hevc", (2862, 2158), 4_400_000_000, 5_500_000, 1, 32);
        assert!(policy.prefer_gpu);
        assert_eq!(policy.workers(true), 4);
        assert_eq!(policy.workers(false), 8);
    }
    #[test]
    fn batches_divide_cpu_budget_and_limit_gpu_contexts() {
        for peers in 1..=4 {
            let policy = Policy::choose("hevc", (1920, 1080), 1_600_000_000, 1_500_000, peers, 16);
            assert!(!policy.prefer_gpu);
            assert!(policy.workers(false) * peers <= 16);
        }
        let gpu = Policy::choose("h264", (1920, 1080), 2_000_000_000, 3_000_000, 3, 32);
        assert!(gpu.prefer_gpu);
        assert_eq!(gpu.workers(true), 2);
    }
    #[test]
    fn sequential_decoders_share_the_cpu_budget_and_skip_tiny_batches() {
        let clip = |peers, cores, duration| {
            Policy::choose("vp8", (1280, 720), 1_000_000, duration, peers, cores)
        };
        assert_eq!(clip(1, 32, 27_000).decoder_threads, 8);
        assert_eq!(clip(4, 32, 27_000).decoder_threads, 4);
        assert_eq!(clip(3, 8, 27_000).decoder_threads, 2);
        assert_eq!(clip(4, 2, 27_000).decoder_threads, 1);
        assert_eq!(clip(1, 16, 800).decoder_threads, 2);
    }

    #[test]
    fn hevc_streaming_accounts_for_frame_count_and_shared_cpu() {
        let row = |peers| Policy::choose("hevc", (3840, 2160), 1_000_000, 6_000, peers, 16);
        assert!(!row(1).hevc_timeline_gpu((1920, 1080), 6_000, 42));
        assert!(!row(1).hevc_timeline_gpu((3840, 2160), 8_000, 42));
        assert!(row(4).hevc_timeline_gpu((2160, 3840), 8_000, 42));
        assert!(row(1).hevc_timeline_gpu((3840, 2160), 8_000, 17));
        assert!(row(1).hevc_timeline_gpu((320, 240), 610_000, 1_000));
        assert!(row(1).hevc_timeline_gpu((u32::MAX, u32::MAX), 2, 0));
    }
    #[test]
    fn sequential_sampling_is_limited_to_short_small_clips() {
        let policy = |size, ms| Policy::choose("h264", size, 1_000_000, ms, 1, 16);
        assert!(policy((720, 1280), 30_000).sequential);
        assert!(!policy((720, 1280), 30_001).sequential);
        assert!(!policy((720, 1280), 0).sequential);
        assert!(!policy((1920, 1080), 1_000).sequential);
        assert!(policy((1920, 1080), 1_000).prefer_gpu);
    }
    #[test]
    fn small_files_and_low_core_machines_have_bounded_dispatch() {
        let light = Policy::choose("av1", (640, 360), 10_000_000, 700_000, 1, 32);
        let long = Policy::choose("av1", (640, 360), 10_000_000, 2_000_000, 1, 32);
        assert_eq!(light.workers(false), 4);
        assert_eq!(long.workers(false), 8);
        let large = Policy::choose("hevc", (1920, 1080), 1_000_000_000, 700_000, 1, 32);
        assert_eq!(large.workers(false), 8);
        let limited = Policy::choose("h264", (1920, 1080), 2_000_000_000, 3_000_000, 4, 2);
        assert_eq!(limited.workers(true), 1);
        assert_eq!(limited.workers(false), 1);
    }
}
