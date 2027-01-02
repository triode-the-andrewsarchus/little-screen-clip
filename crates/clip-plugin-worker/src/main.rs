//! Single-use, headless native plug-in process. Only the host creates the
//! sandbox. Even discovery can run foreign code, so a successful exit AND
//! validation of the entire reply are required before using any output.
#![deny(unsafe_code)]

mod audio;
mod vst2;

use std::{
    fs::File,
    io::{self, BufRead, BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail, ensure};
use manguebyte_host::any::Library;
use serde::{Deserialize, Serialize};

const HEADER_BYTES: usize = 512 * 1024;
const PARAM_LIMIT: usize = 512;
const BLOCK: usize = 512;
const MOUNT: &str = "/plugin";

// Absolute sample position, channel voice status, and two data bytes.
type Message = (u32, u8, u8, u8);
type Lock = (u32, u32, f64);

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
    let mut started = false;
    match run(&mut io::stdin().lock(), &mut out, &mut started) {
        Ok(()) if out.flush().is_ok() => ExitCode::SUCCESS,
        Err(error) if !started => {
            let error: String = error.to_string().chars().take(512).collect();
            let _ = writeln!(out, "{}", serde_json::json!({ "error": error }));
            ExitCode::FAILURE
        }
        _ => ExitCode::FAILURE,
    }
}

fn run(input: &mut impl BufRead, out: &mut impl Write, started: &mut bool) -> Result<()> {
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

    let req = request(&mut *input)?;
    ensure!(
        !req.path.symlink_metadata()?.is_symlink(),
        "Expected a plug-in mount"
    );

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
            // Linux plug-in ABI. A path cannot prove this assumption. A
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
        .take(HEADER_BYTES as u64)
        .read_until(b'\n', &mut line)?;
    ensure!(
        line.pop() == Some(b'\n'),
        "Missing or oversized control line"
    );
    let req: Request = serde_json::from_slice(&line)?;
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
    if let Some(tempo) = req.tempo {
        ensure!((1.0..=999.0).contains(&tempo), "Invalid tempo");
    }
    ensure!(req.locks.len() <= 8192, "Too many parameter changes");
    ensure!(
        req.locks.is_sorted_by_key(|x| x.0)
            && req.locks.last().is_none_or(|x| (x.0 as usize) < req.frames),
        "Automation out of order or range"
    );
    ensure!(req.parameters.len() <= PARAM_LIMIT, "Too many parameters");
    ensure!(req.midi.len() <= 16_384, "Too many MIDI events");
    let mut prev = 0;
    for &(pos, status, a, b) in &req.midi {
        ensure!(
            pos >= prev && (pos as usize) < req.frames,
            "MIDI event out of order or range"
        );
        ensure!(
            (0x80..0xf0).contains(&status) && a < 128 && b < 128,
            "Invalid MIDI message"
        );
        prev = pos;
    }
    Ok(req)
}

fn label(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(96).collect()
}

impl Request {
    fn transport(&self, offset: u32) -> (i64, Option<f64>) {
        let position = self.position + i64::from(offset);
        let beats = self
            .tempo
            .map(|tempo| position as f64 / f64::from(self.rate) * tempo / 60.);
        (position, beats)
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
        let changes = req.locks.iter().map(|&(_, id, value)| (id, value));
        for (id, value) in req.parameters.iter().copied().chain(changes) {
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
        for &(id, value) in &req.parameters {
            set(id, value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
