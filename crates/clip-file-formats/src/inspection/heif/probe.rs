//! Bounded FFprobe stream selection and presentation timing.
use super::{AtomicBool, File, MOV, sandbox};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Probe {
    streams: Vec<Stream>,
    packets: Vec<Packet>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Stream {
    pub index: u32,
    pub codec_name: String,
    pub pix_fmt: String,
    id: String,
    width: usize,
    height: usize,
    nb_frames: String,
    time_base: String,
    duration_ts: i64,
    side_data_list: Vec<SideData>,
}

#[derive(Deserialize)]
struct SideData {
    #[serde(default)]
    rotation: i32,
}

#[derive(Deserialize)]
struct Packet {
    stream_index: u32,
    pts: Option<i64>,
    #[serde(default)]
    duration: i64,
}

impl Stream {
    fn track_id(&self) -> Option<u32> {
        if let Some(hex) = self.id.strip_prefix("0x") {
            u32::from_str_radix(hex, 16).ok()
        } else {
            self.id.parse().ok()
        }
    }

    pub(super) fn dimensions(&self) -> Result<(usize, usize), String> {
        if !(1..=32_000_000).contains(&self.width.saturating_mul(self.height)) {
            return Err("HEIF frame exceeds the pixel budget".into());
        }
        let rotated = self
            .side_data_list
            .iter()
            .any(|s| s.rotation.rem_euclid(180) == 90);
        Ok(if rotated {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        })
    }

    fn seconds(&self) -> Result<impl Fn(i128) -> f64, String> {
        let ticks = self
            .time_base
            .split_once('/')
            .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)));
        let Some((n @ 1.., d @ 1..)) = ticks else {
            return Err("Invalid HEIF time base".into());
        };
        // Keep the numerator exact before rounding to seconds. Two signed
        // timestamps may differ by more than i64::MAX.
        Ok(move |t| (t * i128::from(n)) as f64 / f64::from(d))
    }
}

impl Probe {
    pub(super) fn read(file: &File, token: &AtomicBool) -> Result<Self, String> {
        let request = sandbox::input(file)?
            .arg("/usr/bin/ffprobe")
            .args(MOV)
            .args(["-read_intervals", "%+#16385", "-show_entries",
                concat!("stream=index,id,codec_name,width,height,pix_fmt,nb_frames,duration_ts,time_base:",
                    "stream_side_data=rotation:packet=stream_index,pts,duration"),
                "-of", "json", "-i", "/input"])
            .max_output_bytes(5 << 20);
        serde_json::from_slice(&sandbox::output(request, token)?)
            .map_err(|e| format!("Invalid HEIF index: {e}"))
    }

    pub(super) fn stream(&self, id: u32) -> Result<&Stream, String> {
        self.streams
            .iter()
            .rev()
            .find(|s| s.duration_ts > 0 && s.track_id() == Some(id))
            .ok_or_else(|| format!("Missing timed HEIF stream for track {id}"))
    }

    pub(super) fn timeline(&self, stream: &Stream) -> Result<Vec<f64>, String> {
        let mut frames = Vec::new();
        for packet in self
            .packets
            .iter()
            .filter(|p| p.stream_index == stream.index)
        {
            frames.push((packet.pts.ok_or("Missing HEIF timestamp")?, packet.duration));
        }
        if !(1..=8192).contains(&frames.len())
            || stream.nb_frames.parse().ok() != Some(frames.len())
        {
            return Err("Incomplete HEIF timeline or more than 8192 frames".into());
        }
        frames.sort_unstable();
        let base = i128::from(frames[0].0);
        let seconds = stream.seconds()?;
        let mut times: Vec<_> = frames
            .iter()
            .map(|&(pts, _)| seconds(i128::from(pts) - base))
            .collect();
        let last = frames.len() - 1;
        let duration = frames[last].1;
        times.push(if duration != 0 {
            times[last] + seconds(duration.into())
        } else {
            seconds(stream.duration_ts.into())
        });
        if times.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err("Invalid HEIF frame timing".into());
        }
        Ok(times)
    }
}
