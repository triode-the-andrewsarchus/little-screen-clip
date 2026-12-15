//! PipeWire control loop, non-RT metering and streaming WAV ownership.
use super::{
    Setup,
    backend::{Graph, Ports},
    calibration::{Measurement, ResultDb},
    effects::Chain,
    engine::{Controls, Engine, Frame},
    meter::{Analysis, Analyzer, Meter},
};
use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
pub enum Command {
    Take(PathBuf),
    Finish,
    Reset,
    Analysis(Analysis),
    Measure(Option<Instant>),
}
pub enum Event {
    Ports(Ports),
    Started,
    Measured(Instant, ResultDb),
    Take(Option<String>),
    Error(String),
    Saved(PathBuf),
}
pub struct Session {
    pub cmd: Sender<Command>,
    pub events: Receiver<Event>,
    pub levels: Receiver<Meter>,
    pub handle: JoinHandle<Result<(), String>>,
}
impl Session {
    pub fn spawn(setup: Option<Setup>, c: Arc<Controls>) -> Result<Self, String> {
        let (cmd, commands) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let (tx, levels) = mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .name("live-pipewire".into())
            .spawn(move || {
                let Some(setup) = setup else {
                    let _ = events_tx.send(Event::Ports(Graph::new()?.ports()));
                    return Ok(());
                };
                let rate = setup.rate;
                let targets = setup.targets_for(c.fx_bypass())?;
                let effects = if setup.route.instrument() {
                    Chain::new(&setup.amp, &setup.cab, rate)?
                } else {
                    Chain::default()
                };
                if c.stop.load(Relaxed) {
                    return Ok(());
                }
                let (producer, mut data) = rtrb::RingBuffer::new(rate as usize * 2);
                let mut meter = Analyzer::new(rate)?;
                let mut graph = Graph::new()?;
                graph.start(
                    Engine::new(setup.route, &targets, rate, effects, c.clone(), producer),
                    &targets,
                )?;
                let mut recorder = Recorder {
                    rate,
                    events: events_tx,
                    take: None,
                };
                let result = run(
                    &graph,
                    &c,
                    &commands,
                    &mut data,
                    &mut meter,
                    &tx,
                    &mut recorder,
                );
                drop(graph);
                while let Ok(frame) = data.pop() {
                    recorder.write(frame.audio);
                }
                recorder.finish();
                result
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            cmd,
            events,
            levels,
            handle,
        })
    }
}

fn check_stream(c: &Controls, rate: u32, last: Instant) -> Result<(), String> {
    let actual = c.actual_rate.load(Relaxed);
    if actual != 0 && actual != rate {
        return Err(format!(
            "PipeWire is running at {actual} Hz. Select this rate on Live rig."
        ));
    }
    if c.failed.load(Relaxed) {
        return Err("The effect processor stopped unexpectedly".into());
    }
    if last.elapsed() > Duration::from_secs(3) {
        return Err("No audio frames. Check the selected PipeWire connections.".into());
    }
    Ok(())
}

fn run(
    graph: &Graph,
    c: &Controls,
    commands: &Receiver<Command>,
    data: &mut rtrb::Consumer<Frame>,
    meter: &mut Analyzer,
    tx: &mpsc::SyncSender<Meter>,
    recorder: &mut Recorder,
) -> Result<(), String> {
    let mut last = Instant::now();
    let mut started = false;
    let mut measurement = None;
    while !c.stop.load(Relaxed) {
        graph.poll()?;
        check_stream(c, recorder.rate, last)?;
        if !data.is_empty() {
            last = Instant::now();
            if !started {
                let _ = recorder.events.send(Event::Started);
                started = true;
            }
        }
        for command in commands.try_iter() {
            match command {
                Command::Take(path) => recorder.start(path),
                Command::Finish => recorder.finish(),
                Command::Reset => meter.reset(),
                Command::Analysis(settings) => meter.configure(settings),
                Command::Measure(token) => {
                    measurement = token.map(|start| {
                        Measurement::new(start, recorder.rate, c.dropped.load(Relaxed))
                    })
                }
            }
        }
        for _ in 0..data.slots() {
            let Ok(frame) = data.pop() else { break };
            recorder.write(frame.audio);
            if let Some(pass) = &mut measurement
                && let Some(result) = pass.push(frame.stages.mic, c.dropped.load(Relaxed))
            {
                let _ = recorder.events.send(Event::Measured(pass.start, result));
                measurement = None;
            }
            meter.push(frame);
            if meter.ready() {
                let _ = tx.try_send(meter.read()?);
            }
        }
    }
    Ok(())
}

type Wav = hound::WavWriter<BufWriter<File>>;
fn open(path: &Path, rate: u32) -> Result<Wav, String> {
    use little_clip_core::{
        file_source::create_file_in, kernel_interface::create_content_directory,
    };
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("wav"))
    {
        return Err("Choose an absolute WAV filename".into());
    }
    let dir = create_content_directory(path.parent().ok_or("Missing directory")?)
        .map_err(|e| e.to_string())?;
    let file = create_file_in(path, &[], &dir)?;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    Wav::new(BufWriter::new(file), spec).map_err(|e| e.to_string())
}
struct Recorder {
    rate: u32,
    events: Sender<Event>,
    take: Option<(PathBuf, Wav)>,
}
impl Recorder {
    fn start(&mut self, path: PathBuf) {
        if self.take.is_some() {
            return;
        }
        match open(&path, self.rate) {
            Ok(writer) => {
                let _ = self
                    .events
                    .send(Event::Take(Some(path.display().to_string())));
                self.take = Some((path, writer));
            }
            Err(err) => {
                let _ = self.events.send(Event::Error(err));
            }
        }
    }
    fn write(&mut self, [l, r]: [f32; 2]) {
        let Some((_, writer)) = &mut self.take else {
            return;
        };
        let result = writer
            .write_sample(l)
            .and_then(|_| writer.write_sample(r))
            .and_then(|_| {
                if writer.duration().is_multiple_of(self.rate) {
                    writer.flush()
                } else {
                    Ok(())
                }
            });
        if let Err(e) = result {
            self.take.take();
            let _ = self.events.send(Event::Take(None));
            let _ = self
                .events
                .send(Event::Error(format!("Recording interrupted · {e}")));
        } else if writer.duration() >= 536_000_000 {
            self.finish();
            let _ = self
                .events
                .send(Event::Error("Reached the WAV file size limit".into()));
        }
    }
    fn finish(&mut self) {
        if let Some((path, w)) = self.take.take() {
            let _ = self.events.send(Event::Take(None));
            let _ = self.events.send(match w.finalize() {
                Ok(()) => Event::Saved(path),
                Err(e) => Event::Error(e.to_string()),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_wav_is_finalized_without_overwriting() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("demo.wav");
        let (events, _) = mpsc::channel();
        let mut recorder = Recorder {
            rate: 48000,
            events,
            take: None,
        };
        recorder.start(path.clone());
        recorder.write([-0.5, 1.3]);
        recorder.finish();
        assert!(open(&path, 48000).is_err());
        let mut reader = hound::WavReader::open(path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(
            reader
                .samples::<f32>()
                .map(Result::unwrap)
                .collect::<Vec<_>>(),
            [-0.5, 1.3]
        );
    }
}
