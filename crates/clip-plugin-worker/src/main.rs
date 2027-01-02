//! Single-instance native plug-in process. Only the host creates the
//! sandbox. Even discovery can run foreign code, so a successful exit AND
//! validation of the entire reply are required before using any output.
#![deny(unsafe_code)]

mod ara;
mod audio;
mod editor;
mod vst2;

use std::{
    fs::File,
    io::{self, BufRead, BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail, ensure};
use base64::prelude::*;
use manguebyte_host::any::Library;
use serde::{Deserialize, Serialize};

const HEADER_BYTES: usize = 512 * 1024;
const STATE_LIMIT: usize = 4 * 1024 * 1024;
const PARAM_LIMIT: usize = 512;
const BLOCK: usize = 512;
const MOUNT: &str = "/plugin";

// Absolute sample position, channel voice status, and two data bytes.
type Message = (u32, u8, u8, u8);
type Lock = (u32, u32, f64);

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Render,
    Ara,
    Editor,
    Stream,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: PathBuf,
    #[serde(default = "default_rate")]
    rate: u32,
    #[serde(default)]
    frames: usize,
    #[serde(default)]
    parameters: Vec<(u32, f64)>,
    #[serde(default)]
    midi: Vec<Message>,
    #[serde(default)]
    locks: Vec<Lock>,
    #[serde(default)]
    position: i64,
    tempo: Option<f64>,
    #[serde(default, deserialize_with = "decode_state")]
    state: Option<Vec<u8>>,
    #[serde(skip)]
    mode: Mode,
    latency: Option<u32>,
    region: Option<ara::Region>,
}

fn decode_state<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Vec<u8>>, D::Error> {
    use serde::de::Error;
    let Some(raw) = Option::<String>::deserialize(de)? else {
        return Ok(None);
    };
    if raw.len() > STATE_LIMIT.div_ceil(3) * 4 {
        return Err(Error::custom("State too large"));
    }
    let bytes = BASE64_STANDARD.decode(raw).map_err(Error::custom)?;
    if bytes.is_empty() || bytes.len() > STATE_LIMIT {
        return Err(Error::custom("Invalid state size"));
    }
    Ok(Some(bytes))
}

fn default_rate() -> u32 {
    48_000
}

#[derive(Serialize)]
struct Reply {
    name: String,
    inputs: usize,
    outputs: usize,
    midi: bool,
    ara: bool,
    parameters: Vec<Parameter>,
    frames: usize,
    latency: u32,
}

#[derive(Serialize)]
struct Parameter {
    id: u32,
    name: String,
    min: f64,
    max: f64,
    default: f64,
}

fn main() -> ExitCode {
    // Keep the reply on a private descriptor so incidental printf output
    // from libraries cannot interleave with samples. This does not prevent
    // a hostile plug-in from forging output.
    let Ok(fd) = rustix::io::dup(io::stdout()) else {
        return ExitCode::FAILURE;
    };
    let mut out = BufWriter::new(File::from(fd));
    let mode = match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|s| s.to_str())
    {
        Some("--stream") => Mode::Stream,
        Some("--editor") => Mode::Editor,
        Some("--ara") => Mode::Ara,
        _ => Mode::Render,
    };
    // A streaming client accepts only raw sample packets, even on failure.
    let mut started = mode == Mode::Stream;
    match run(mode, &mut io::stdin().lock(), &mut out, &mut started) {
        Ok(()) if out.flush().is_ok() => ExitCode::SUCCESS,
        Err(error) if !started => {
            let error: String = error.to_string().chars().take(512).collect();
            let _ = writeln!(out, "{}", serde_json::json!({ "error": error }));
            ExitCode::FAILURE
        }
        _ => ExitCode::FAILURE,
    }
}

fn run(
    mode: Mode,
    input: &mut impl BufRead,
    out: &mut impl Write,
    started: &mut bool,
) -> Result<()> {
    use rustix::process::{DumpableBehavior, Resource, Rlimit, getrlimit, setrlimit};
    rustix::stdio::dup2_stdout(io::stderr())?;
    rustix::thread::set_no_new_privs(true)?;
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    for (resource, bound) in [(Resource::Core, 0), (Resource::As, 2 << 30)] {
        let limit = Some(getrlimit(resource).current.unwrap_or(bound).min(bound));
        setrlimit(
            resource,
            Rlimit {
                current: limit,
                maximum: limit,
            },
        )?;
    }

    let mut req = request(&mut *input)?;
    req.mode = mode;
    ensure!(
        matches!(mode, Mode::Render | Mode::Ara) || req.frames == 0,
        "Expected initialization without PCM"
    );
    if mode == Mode::Editor {
        ensure!(
            std::env::var("DISPLAY").as_deref() == Ok(":91"),
            "Missing private display"
        );
    }
    ensure!(
        !req.path.symlink_metadata()?.is_symlink(),
        "Expected a plug-in mount"
    );

    ensure!(
        req.region.is_some() == (mode == Mode::Ara),
        "Expected region data only for ARA"
    );
    if mode == Mode::Ara {
        return ara::process(&req, input, out, started);
    }
    let mut stream = audio::Stream {
        req: &req,
        input,
        out,
        started,
    };
    match req.path.extension().and_then(|ext| ext.to_str()) {
        Some("so") if req.path.is_file() => vst2::process(&mut stream),
        Some("clap" | "vst3" | "lv2") => {
            // SAFETY: this is the executable's native code trust boundary.
            // The caller explicitly chooses one native module, mounted
            // read-only at the validated path. As required by manguebyte
            // 0.2.0 Library::load, we assume its constructors, destructors,
            // exports, and all objects reached through them obey the chosen
            // Linux ABI (clap_entry, GetPluginFactory or lv2_descriptor,
            // including callbacks and thread rules) for the full library
            // lifetime. Loading and teardown must both be sound. 'lib'
            // outlives all plug-in instances created by audio::process,
            // including their editors. A path cannot prove this assumption. A
            // violation can compromise this entire sandboxed process,
            // including its reply, which the host treats as untrusted.
            #[allow(unsafe_code)]
            let lib = unsafe { Library::load(&req.path) }?;
            audio::process(&lib, &mut stream)
        }
        _ => bail!("Expected .clap, .vst3, .lv2 or VST2 .so"),
    }
}

fn request(input: impl BufRead) -> Result<Request> {
    let mut line = Vec::new();
    input
        .take((HEADER_BYTES + STATE_LIMIT.div_ceil(3) * 4) as u64)
        .read_until(b'\n', &mut line)?;
    ensure!(
        line.pop() == Some(b'\n'),
        "Missing or oversized control line"
    );
    let req: Request = serde_json::from_slice(&line)?;
    let state_len = req.state.as_ref().map_or(0, |v| v.len().div_ceil(3) * 4);
    ensure!(
        line.len() < HEADER_BYTES + state_len,
        "Oversized control line"
    );
    ensure!(
        req.path.parent() == Some(Path::new(MOUNT)),
        "Expected a mounted plug-in"
    );
    ensure!((8_000..=192_000).contains(&req.rate), "Invalid sample rate");
    ensure!(req.frames <= 1 << 24, "Too many frames");
    ensure!(
        req.position.checked_add(req.frames as i64).is_some(),
        "Transport position overflow"
    );
    ensure!(req.parameters.len() <= PARAM_LIMIT, "Too many parameters");
    validate_events(req.frames, req.tempo, &req.midi, &req.locks)?;
    Ok(req)
}

fn validate_events(
    frames: usize,
    tempo: Option<f64>,
    midi: &[Message],
    locks: &[Lock],
) -> Result<()> {
    if let Some(tempo) = tempo {
        ensure!((1.0..=2000.0).contains(&tempo), "Invalid tempo");
    }
    ensure!(locks.len() <= 8192, "Too many parameter changes");
    ensure!(
        locks.is_sorted_by_key(|x| x.0) && locks.last().is_none_or(|x| (x.0 as usize) < frames),
        "Automation out of order or range"
    );
    ensure!(midi.len() <= 16_384, "Too many MIDI events");
    let mut prev = 0;
    for &(pos, status, a, b) in midi {
        ensure!(
            pos >= prev && (pos as usize) < frames,
            "MIDI event out of order or range"
        );
        ensure!(
            (0x80..0xf0).contains(&status) && a < 128 && b < 128,
            "Invalid MIDI message"
        );
        prev = pos;
    }
    Ok(())
}

fn label(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(96).collect()
}

impl Request {
    fn transport(&self) -> manguebyte_dsp::Transport {
        manguebyte_dsp::Transport {
            playing: self.frames != 0 || self.mode == Mode::Stream,
            position_samples: Some(self.position),
            position_beats: self
                .tempo
                .map(|bpm| self.position as f64 / f64::from(self.rate) * bpm / 60.),
            tempo_bpm: self.tempo,
            ..Default::default()
        }
    }
}

impl Reply {
    fn configure(
        &mut self,
        req: &Request,
        mut set: impl FnMut(u32, f64) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.inputs <= 2 && (1..=2).contains(&self.outputs),
            "Expected mono or stereo main buses"
        );
        ensure!(
            self.midi || req.midi.is_empty(),
            "Plug-in has no MIDI input"
        );
        self.parameters
            .retain(|p| [p.min, p.max, p.default].into_iter().all(f64::is_finite) && p.min < p.max);
        for p in &mut self.parameters {
            p.default = p.default.clamp(p.min, p.max);
        }
        self.check_changes(&req.parameters, &req.locks)?;
        for &(id, value) in &req.parameters {
            set(id, value)?;
        }
        Ok(())
    }

    fn check_changes(&self, parameters: &[(u32, f64)], locks: &[Lock]) -> Result<()> {
        let changes = locks.iter().map(|&(_, id, value)| (id, value));
        for (id, value) in parameters.iter().copied().chain(changes) {
            let p = self
                .parameters
                .iter()
                .find(|p| p.id == id)
                .context("Unknown parameter")?;
            ensure!(
                (p.min..=p.max).contains(&value),
                "Parameter outside its range"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
