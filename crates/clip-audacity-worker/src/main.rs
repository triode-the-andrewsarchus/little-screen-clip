// SPDX-License-Identifier: GPL-3.0-only

#![deny(unsafe_code)]

mod distortion;
mod dynamics;
mod modulation;
mod parameters;
mod pitch;
mod reverb;

use std::{
    collections::BTreeMap,
    error::Error,
    io::{self, BufRead, BufWriter, Read, Write},
    process::ExitCode,
};

use serde::{Deserialize, Serialize};

use distortion::Distortion;
use dynamics::Dynamics;
use modulation::Phaser;
use parameters::Parameters;
use reverb::Reverb;

const MAX_HEADER: usize = 64 * 1024;
const MAX_BLOCK: usize = 512;
const MAX_PROCESSORS: usize = 4096;
const MAX_STATE_BYTES: usize = 128 * 1024 * 1024;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Create {
        id: u64,
        rate: u32,
        channels: usize,
        effect: Effect,
    },
    Block {
        id: u64,
        frames: usize,
    },
    Pitch(pitch::Request),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    kind: Kind,
    parameters: Parameters,
    active: bool,
    version: u8,
}

#[derive(Deserialize)]
enum Kind {
    Compressor,
    Limiter,
    Reverb,
    Phaser,
    Distortion,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Reply {
    Created { latency: usize },
    Processed {},
    Failed { error: String },
}

enum Processor {
    Bypass { mono: bool },
    Dynamics(Dynamics),
    Reverb(Box<Reverb>),
    Phaser(Box<Phaser>),
    Distortion(Distortion),
}

impl Processor {
    fn new(effect: Effect, rate: u32, channels: usize) -> Result<Self> {
        let Effect {
            kind,
            parameters,
            active,
            version,
        } = effect;
        if !matches!((rate, channels, version), (1000..=768_000, 1 | 2, 3 | 4)) {
            return Err("Unsupported Audacity effect format".into());
        }
        if !active {
            return Ok(Self::Bypass {
                mono: channels == 1,
            });
        }
        let processor = match kind {
            Kind::Compressor | Kind::Limiter => Self::Dynamics(Dynamics::new(
                matches!(kind, Kind::Limiter),
                &parameters,
                rate,
                channels,
                version,
            )?),
            Kind::Reverb => Self::Reverb(Box::new(Reverb::new(&parameters, rate, channels)?)),
            Kind::Phaser => {
                Self::Phaser(Box::new(Phaser::new(&parameters, rate, channels, version)?))
            }
            Kind::Distortion => {
                Self::Distortion(Distortion::new(&parameters, rate, channels, version)?)
            }
        };
        Ok(processor)
    }

    fn latency(&self) -> usize {
        match self {
            Self::Dynamics(processor) => processor.latency(),
            _ => 0,
        }
    }

    fn retained_bytes(&self, rate: u32) -> usize {
        match self {
            Self::Dynamics(processor) => processor.retained_bytes(),
            // Four filter banks and two pre-delay lines at maximum room size.
            Self::Reverb(_) => rate as usize * 7,
            // At most 50 ms of stereo DC filter history and one lookup table.
            Self::Distortion(_) => rate as usize / 20 * 8 + 17 * 1024,
            _ => 0,
        }
    }

    fn process(&mut self, block: &mut [[f32; 2]]) {
        match self {
            Self::Bypass { mono: false } => (),
            Self::Bypass { mono: true } => {
                for frame in block {
                    frame[1] = frame[0];
                }
            }
            Self::Dynamics(processor) => processor.process(block),
            Self::Reverb(processor) => processor.process(block),
            Self::Phaser(processor) => processor.process(block),
            Self::Distortion(processor) => processor.process(block),
        }
    }
}

#[derive(Default)]
struct Session {
    processors: BTreeMap<u64, Processor>,
    retained_bytes: usize,
}

impl Session {
    fn create(&mut self, id: u64, rate: u32, channels: usize, effect: Effect) -> Result<Reply> {
        if self.processors.contains_key(&id) {
            return Err("Duplicate Audacity processor ID".into());
        }
        if self.processors.len() == MAX_PROCESSORS {
            return Err("Too many Audacity processors".into());
        }
        let processor = Processor::new(effect, rate, channels)?;
        let retained_bytes = self.retained_bytes + processor.retained_bytes(rate);
        if retained_bytes > MAX_STATE_BYTES {
            return Err("Audacity processor memory limit exceeded".into());
        }
        let latency = processor.latency();
        self.processors.insert(id, processor);
        self.retained_bytes = retained_bytes;
        Ok(Reply::Created { latency })
    }

    fn block(
        &mut self,
        id: u64,
        frames: usize,
        input: &mut impl BufRead,
        output: &mut impl Write,
    ) -> Result<()> {
        if !(1..=MAX_BLOCK).contains(&frames) {
            return Err("Invalid Audacity block size".into());
        }
        let processor = self
            .processors
            .get_mut(&id)
            .ok_or("Unknown Audacity processor ID")?;
        let mut storage = [[0.0_f32; 2]; MAX_BLOCK];
        let block = &mut storage[..frames];
        read_samples(input, block)?;
        if !block.iter().flatten().all(|sample| sample.is_finite()) {
            return Err("Non-finite Audacity processor input".into());
        }
        processor.process(block);
        if !block.iter().flatten().all(|sample| sample.is_finite()) {
            return Err("Non-finite Audacity processor output".into());
        }
        write_audio(output, block)
    }
}

fn read_samples<T: bytemuck::Pod>(input: &mut impl Read, samples: &mut [T]) -> Result<()> {
    input
        .read_exact(bytemuck::cast_slice_mut(samples))
        .map_err(|error| format!("Incomplete Audacity PCM payload: {error}"))?;
    Ok(())
}

fn write_audio(output: &mut impl Write, samples: &[impl bytemuck::Pod]) -> Result<()> {
    write_reply(output, Reply::Processed {})?;
    output.write_all(bytemuck::cast_slice(samples))?;
    Ok(())
}

fn write_reply(output: &mut impl Write, reply: Reply) -> Result<()> {
    serde_json::to_writer(&mut *output, &reply)?;
    output.write_all(b"\n")?;
    Ok(())
}

fn read_command(input: &mut impl BufRead, header: &mut Vec<u8>) -> Result<Option<Command>> {
    header.clear();
    if input.take(MAX_HEADER as u64).read_until(b'\n', header)? == 0 {
        return Ok(None);
    }
    if header.pop() != Some(b'\n') {
        return Err("Incomplete or oversized Audacity command".into());
    }
    Ok(Some(serde_json::from_slice(header)?))
}

fn run(input: &mut impl BufRead, output: &mut impl Write) -> Result<()> {
    let mut session = Session::default();
    let mut header = Vec::new();
    while let Some(command) = read_command(input, &mut header)? {
        match command {
            Command::Create {
                id,
                rate,
                channels,
                effect,
            } => write_reply(output, session.create(id, rate, channels, effect)?)?,
            Command::Block { id, frames } => session.block(id, frames, input, output)?,
            Command::Pitch(request) => write_audio(output, &request.render(input)?)?,
        }
        output.flush()?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut stdout = BufWriter::new(io::stdout().lock());
    let result = if std::env::args_os().len() == 1 {
        run(&mut io::stdin().lock(), &mut stdout)
    } else {
        Err("The Audacity worker accepts commands on stdin".into())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = write_reply(
                &mut stdout,
                Reply::Failed {
                    error: error.to_string(),
                },
            );
            let _ = stdout.flush();
            ExitCode::FAILURE
        }
    }
}
