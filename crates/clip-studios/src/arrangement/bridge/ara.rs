//! Offline region exchange. The selected module is snapshotted anew each
//! time. An archived document cannot name, choose or start a module.
use super::{Channel, Deadline, Module};
use base64::prelude::*;
use clip_timeline::{Audio, Clip, Clock, Id, RegionRender, Session};
use std::{
    io::{self, Error},
    path::Path,
    sync::atomic::AtomicBool,
};

const MAX_ARCHIVE: usize = 4 << 20;
const MAX_SAMPLES: u64 = 1 << 24;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    archive: usize,
    frames: usize,
}

struct Source {
    first: usize,
    length: usize,
    position: i64,
    tempo: f64,
    rate: u32,
    channels: Vec<Vec<f32>>,
}
impl Source {
    fn load(
        audio: &Audio,
        c: &Clip,
        clock: &Clock,
        deadline: &Deadline<'_>,
    ) -> Result<Self, String> {
        if audio.channels() > 2
            || audio.frames() * audio.channels() as u64 > MAX_SAMPLES
            || !(8000..=192000).contains(&audio.rate)
        {
            return Err(
                "ARA requires mono or stereo audio at 8–192 kHz, up to 64 MiB per source.".into(),
            );
        }
        if c.reverse || c.stretch != 1. || c.cents != 0. {
            return Err("Apply ARA before changing pitch, length or direction.".into());
        }
        let rate = audio.rate;
        let frame = |t: f64| (t * rate as f64).round() as usize;
        let first = frame(c.offset);
        let end = frame(c.source_end()).min(audio.frames() as usize);
        let tempo = single_tempo(clock, c)?;
        if first >= end {
            return Err("ARA needs at least one whole sample.".into());
        }
        let mut channels = vec![vec![0.; audio.frames() as usize]; audio.channels()];
        for (i, channel) in channels.iter_mut().enumerate() {
            for (j, part) in channel.chunks_mut(1 << 18).enumerate() {
                deadline.check().map_err(|e| e.to_string())?;
                audio.read(i, (j << 18) as u64, part)?;
            }
        }
        Ok(Self {
            first,
            length: end - first,
            position: (c.start * rate as f64).round() as i64,
            tempo,
            rate,
            channels,
        })
    }
    fn exchange(
        &mut self,
        wire: &mut Channel,
        archive: &[u8],
        deadline: &Deadline<'_>,
    ) -> io::Result<Vec<u8>> {
        wire.write(archive, deadline)?;
        let stride = self.channels.len();
        let mut block = vec![0f32; 8192 * stride];
        for start in (0..self.channels[0].len()).step_by(8192) {
            let n = 8192.min(self.channels[0].len() - start);
            for (i, frame) in block.chunks_exact_mut(stride).take(n).enumerate() {
                for (value, channel) in frame.iter_mut().zip(&self.channels) {
                    *value = channel[start + i];
                }
            }
            wire.write(bytemuck::cast_slice(&block[..n * stride]), deadline)?;
        }
        let reply: Reply = wire.reply(4096, deadline)?;
        if reply.frames != self.length || !(1..=MAX_ARCHIVE).contains(&reply.archive) {
            return Err(Error::other("Invalid ARA document or sample count"));
        }
        let mut saved = vec![0; reply.archive];
        wire.read(&mut saved, deadline)?;
        self.read_region(wire, deadline, &mut block)?;
        Ok(saved)
    }
    fn read_region(
        &mut self,
        wire: &mut Channel,
        deadline: &Deadline<'_>,
        block: &mut [f32],
    ) -> io::Result<()> {
        let stride = self.channels.len();
        let end = self.first + self.length;
        let size = block.len() / stride;
        for start in (self.first..end).step_by(size) {
            let part = &mut block[..(end - start).min(size) * stride];
            wire.read(bytemuck::cast_slice_mut(part), deadline)?;
            if part.iter().any(|s| !s.is_finite()) {
                return Err(Error::other("Non-finite ARA output"));
            }
            for (i, frame) in part.chunks_exact(stride).enumerate() {
                for (value, channel) in frame.iter().zip(&mut self.channels) {
                    channel[start + i] = *value;
                }
            }
        }
        Ok(())
    }
}

fn single_tempo(clock: &Clock, c: &Clip) -> Result<f64, String> {
    let beat = clock.beat(c.start);
    let begin = clock.changes.partition_point(|t| t.beat <= beat);
    let tempo = clock.changes[..begin].last().map_or(clock.bpm, |t| t.bpm);
    if tempo > 1000.
        || clock
            .changes
            .get(begin)
            .is_some_and(|next| next.beat < clock.beat(c.end()))
    {
        return Err("Choose a region at constant tempo up to 1000 BPM.".into());
    }
    Ok(tempo)
}

fn restore(prior: Option<&RegionRender>, module: &Module) -> Result<Vec<u8>, String> {
    let Some(prior) = prior else {
        return Ok(vec![]);
    };
    if module.fingerprint != prior.fingerprint {
        return Err(format!(
            "Choose the original {} module to restore the ARA document, or use the dry audio first.",
            prior.name
        ));
    }
    BASE64_STANDARD
        .decode(prior.archive.as_bytes())
        .ok()
        .filter(|v| !v.is_empty() && v.len() <= MAX_ARCHIVE)
        .ok_or_else(|| "Invalid saved ARA document".into())
}

pub(in crate::arrangement) fn render(
    session: &Session,
    clip: Id,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Session, String> {
    if !path.extension().is_some_and(|e| e == "clap") {
        return Err("Choose a Linux ARA2 .clap module.".into());
    }
    let p = &session.project;
    let c = p
        .clip(clip)
        .ok_or("The selected region is no longer available.")?;
    let prior = p.render_for(c.source);
    let original = prior.map_or(c.source, |r| r.original);
    let deadline = Deadline::new(cancel, 30);
    let audio = session.media.get(&original).ok_or("Missing ARA source")?;
    let mut source = Source::load(audio, c, &p.clock, &deadline)?;
    let module = Module::capture(path, &deadline).map_err(|e| e.to_string())?;
    let archive = restore(prior, &module)?;
    let init = serde_json::json!({
        "path":module.path,"rate":source.rate,"frames":audio.frames(),
        "tempo":source.tempo,"position":source.position,
        "region":{"channels":audio.channels(),"trim":source.first,"length":source.length,"archive":archive.len()},
    });
    let mut wire = Channel::open(&module, "--ara", init, cancel).map_err(|e| e.to_string())?;
    let saved = wire.exchange(cancel, |io, t| source.exchange(io, &archive, t))?;
    wire.finish(cancel).map_err(|e| e.to_string())?;
    let info = RegionRender {
        original,
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        fingerprint: module.fingerprint,
        archive: BASE64_STANDARD.encode(saved).into(),
        first: source.first as u32,
        frames: source.length as u32,
        position: source.position,
        tempo: source.tempo,
    };
    let mut result = session.clone();
    result.apply_render(clip, info, Audio::planar(audio.rate, source.channels)?)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_tempo_and_source_before_opening_a_module() {
        let mut clock = Clock::default();
        clock
            .changes
            .push(clip_timeline::Tempo { beat: 1., bpm: 80. });
        let mut c = Clip::new(3, 2, "trim", 0., 1.);
        assert!(single_tempo(&clock, &c).is_err());
        c.start = 0.5;
        assert_eq!(single_tempo(&clock, &c).unwrap(), 80.);
        c.reverse = true;
        let audio = Audio::planar(48000, vec![vec![0.; 48000]]).unwrap();
        let d = AtomicBool::new(false);
        assert!(Source::load(&audio, &c, &clock, &Deadline::new(&d, 5)).is_err());
    }

    #[test]
    #[ignore = "set LITTLE_CLIP_TEST_ARA to the official ARA SDK ARATestPlugIn.clap, requires bwrap"]
    fn sandboxed_region_and_document_restore() -> Result<(), String> {
        let path = std::env::var_os("LITTLE_CLIP_TEST_ARA").ok_or("Missing ARA test fixture")?;
        for channels in 1..=2 {
            let samples: Vec<_> = (0..channels)
                .map(|ch| {
                    let mut pcm = vec![0.; 48000];
                    pcm[37] = -0.3;
                    pcm[10217 + ch] = 0.25;
                    pcm[45817] = 0.08;
                    pcm
                })
                .collect();
            let mut s = Session::new("Region", 44100);
            let id = s.append(Audio::planar(48000, samples.clone())?, "Take", 0., None);
            let c = s.project.clip_mut(id).unwrap();
            c.offset = 0.125;
            c.duration = 0.75;
            for start in [1.25, -0.25] {
                s.project.clip_mut(id).unwrap().start = start;
                s = render(&s, id, Path::new(&path), &AtomicBool::new(false))?;
                let source = s.project.clip(id).unwrap().source;
                let info = s.project.render_for(source).unwrap();
                assert_eq!(info.position, (start * 48000.) as i64);
                assert_eq!((info.first, info.frames), (6000, 36000));
                assert_eq!(s.media.len(), 2);
                for (i, channel) in samples.iter().enumerate() {
                    let mut data = vec![0.; 48000];
                    s.media[&source].read(i, 0, &mut data)?;
                    assert_eq!(channel, &data);
                }
            }
        }
        Ok(())
    }
}
