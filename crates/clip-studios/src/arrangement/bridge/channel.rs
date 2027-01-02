use super::{
    sandbox::{self, Display, Process},
    snapshot::Module,
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, BufRead, BufReader, Error, ErrorKind, Read, Result, Write},
    os::fd::AsFd,
    process::ChildStdout,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(super) struct Deadline<'a> {
    cancel: &'a AtomicBool,
    end: Instant,
}

impl<'a> Deadline<'a> {
    pub fn new(cancel: &'a AtomicBool, seconds: u64) -> Self {
        Self {
            cancel,
            end: Instant::now() + Duration::from_secs(seconds),
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::other("Plug-in cancelled"))
        } else if Instant::now() >= self.end {
            Err(Error::new(ErrorKind::TimedOut, "Plug-in timed out"))
        } else {
            Ok(())
        }
    }

    pub fn pause(&self) -> Result<()> {
        self.check()?;
        thread::sleep(Duration::from_millis(5));
        Ok(())
    }

    fn ready<T>(&self, result: Result<T>, fd: &impl AsFd, flags: PollFlags) -> Result<Option<T>> {
        match result {
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let timeout = Timespec {
                    tv_sec: 0,
                    tv_nsec: 10_000_000,
                };
                match poll(&mut [PollFd::new(fd, flags)], Some(&timeout)) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => Ok(None),
                    Err(e) => Err(e.into()),
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => Ok(None),
            other => other.map(Some),
        }
    }
}

fn nonblocking(fd: &impl AsFd) -> Result<()> {
    fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
    Ok(())
}

pub(super) struct Channel {
    process: Process,
    reader: BufReader<ChildStdout>,
    line: Vec<u8>,
    response_seconds: u64,
    _display: Option<Display>,
}

impl Channel {
    pub fn open(
        module: &Module,
        mode: &str,
        init: impl Serialize,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let deadline = Deadline::new(cancel, 10);
        deadline.check()?;
        let display = (mode == "--editor" || module.windows)
            .then(|| Display::open(&deadline))
            .transpose()?;
        let process = sandbox::launch(module, mode, display.as_ref())?;
        let timeout = match mode {
            "--ara" => 120,
            _ if module.windows => 20,
            _ => 10,
        };
        let mut channel = Self::from_process(process, display, timeout)?;
        channel.send(init, &deadline)?;
        Ok(channel)
    }

    pub fn audacity() -> Result<Self> {
        Self::from_process(sandbox::audacity()?, None, 10)
    }

    fn from_process(
        mut process: Process,
        display: Option<Display>,
        response_seconds: u64,
    ) -> Result<Self> {
        let child = process.child();
        nonblocking(child.stdin.as_ref().expect("Piped stdin"))?;
        let stdout = child.stdout.take().expect("Piped stdout");
        nonblocking(&stdout)?;
        Ok(Self {
            process,
            reader: BufReader::new(stdout),
            line: Vec::new(),
            response_seconds,
            _display: display,
        })
    }

    // The first response includes plug-in initialization. There is no
    // startup acknowledgement on the stream or editor wire protocol.
    pub fn exchange<T>(
        &mut self,
        cancel: &AtomicBool,
        f: impl FnOnce(&mut Self, &Deadline<'_>) -> Result<T>,
    ) -> std::result::Result<T, String> {
        let timeout = std::mem::replace(&mut self.response_seconds, 2);
        self.exchange_for(cancel, timeout, f)
    }

    pub fn exchange_for<T>(
        &mut self,
        cancel: &AtomicBool,
        seconds: u64,
        f: impl FnOnce(&mut Self, &Deadline<'_>) -> Result<T>,
    ) -> std::result::Result<T, String> {
        if self.process.0.is_none() {
            return Err("Audio worker stopped".into());
        }
        let deadline = Deadline::new(cancel, seconds);
        f(self, &deadline).map_err(|e| {
            self.process.terminate();
            self._display.take();
            e.to_string()
        })
    }

    pub fn send(&mut self, value: impl Serialize, deadline: &Deadline<'_>) -> Result<()> {
        self.line.clear();
        serde_json::to_writer(&mut self.line, &value)?;
        self.line.push(b'\n');
        self.write(&self.line, deadline)
    }

    pub fn write(&self, mut bytes: &[u8], deadline: &Deadline<'_>) -> Result<()> {
        let mut input = self
            .process
            .0
            .as_ref()
            .and_then(|p| p.stdin.as_ref())
            .ok_or_else(|| Error::other("Plug-in input closed"))?;
        while !bytes.is_empty() {
            deadline.check()?;
            match deadline.ready(input.write(bytes), input, PollFlags::OUT)? {
                Some(0) => return Err(Error::other("Plug-in input failed")),
                Some(n) => bytes = &bytes[n..],
                None => (),
            }
        }
        Ok(())
    }

    pub fn reply<T: DeserializeOwned>(
        &mut self,
        limit: usize,
        deadline: &Deadline<'_>,
    ) -> Result<T> {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }
        self.line.clear();
        loop {
            deadline.check()?;
            let mut bounded = (&mut self.reader).take((limit - self.line.len()) as u64);
            let n = bounded.read_until(b'\n', &mut self.line);
            if deadline
                .ready(n, self.reader.get_ref(), PollFlags::IN)?
                .is_some()
            {
                break;
            }
        }
        if self.line.pop() != Some(b'\n') {
            return Err(Error::other("Plug-in stopped or exceeded the reply limit"));
        }
        serde_json::from_slice(&self.line).map_err(|_| {
            let error = serde_json::from_slice::<Failure>(&self.line)
                .map(|e| {
                    e.error
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(512)
                        .collect::<String>()
                })
                .unwrap_or_else(|_| "Invalid plug-in response".into());
            Error::other(error)
        })
    }

    pub fn read(&mut self, mut bytes: &mut [u8], deadline: &Deadline<'_>) -> Result<()> {
        while !bytes.is_empty() {
            match self.read_some(bytes, deadline)? {
                0 => return Err(Error::other("Plug-in stopped before completing the packet")),
                n => bytes = &mut bytes[n..],
            }
        }
        Ok(())
    }

    fn read_some(&mut self, bytes: &mut [u8], deadline: &Deadline<'_>) -> Result<usize> {
        loop {
            deadline.check()?;
            if let Some(n) = deadline.ready(
                self.reader.read(bytes),
                self.reader.get_ref(),
                PollFlags::IN,
            )? {
                return Ok(n);
            }
        }
    }

    pub fn finish(mut self, cancel: &AtomicBool) -> io::Result<()> {
        let deadline = Deadline::new(cancel, 2);
        if self.process.0.is_none() {
            return Err(Error::other("Plug-in worker stopped"));
        }
        self.process.child().stdin.take();
        if self.read_some(&mut [0], &deadline)? != 0 {
            return Err(Error::other("Trailing plug-in output"));
        }
        loop {
            if let Some(status) = self.process.exited()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(Error::other(format!("Plug-in exited with {status}")))
                };
            }
            deadline.pause()?;
        }
    }
}
