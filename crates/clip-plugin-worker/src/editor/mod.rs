//! Native editors only run inside the same disposable sandbox as DSP.
//! The caller owns an isolated X server with no other clients.
mod display;
mod instance;
mod monitor;
use monitor::Monitor;

use crate::{Parameter, STATE_LIMIT, audio::Stream};
use anyhow::{Result, ensure};
use base64::prelude::*;
use display::{Display, MAX_WIDTH};
pub use instance::Instance;
use manguebyte_host::editor::EditorSize;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Read},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Poll {
    width: u32,
    events: Vec<[u32; 3]>,
    capture: bool,
    snapshot: bool,
    #[serde(default)]
    blocks: Vec<monitor::Block>,
}

#[derive(Serialize)]
struct Frame {
    width: u32,
    height: u32,
    capture: bool,
    parameters: Vec<(u32, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<String>,
}

pub fn run(stream: &mut Stream<'_>, reply: &crate::Reply, mut plugin: Instance<'_>) -> Result<()> {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    fcntl_setfl(io::stdin(), fcntl_getfl(io::stdin())? | OFlags::NONBLOCK)?;
    let mut display = Display::new()?;
    let mut monitor = Monitor::new(&mut plugin, stream.req, reply)?;
    let natural = plugin.open(display.window)?;
    let result = serve(
        stream,
        &reply.parameters,
        &mut plugin,
        &mut display,
        natural,
        &mut monitor,
    );
    plugin.close();
    drop(monitor);
    if let Instance::Native(p) = plugin {
        p.deactivate()?;
    }
    result
}

fn serve(
    stream: &mut Stream<'_>,
    params: &[Parameter],
    plugin: &mut Instance<'_>,
    display: &mut Display,
    natural: EditorSize,
    monitor: &mut Monitor,
) -> Result<()> {
    display.resize(natural)?;
    let mut last_width = 0;
    let mut settle = Instant::now() + Duration::from_millis(48);
    while let Some(poll) = read_poll(stream.input, || {
        monitor.tick(plugin, false)?;
        plugin.pump(display)
    })? {
        if last_width != poll.width {
            let width = if poll.width == 0 {
                natural.width
            } else {
                poll.width.min(MAX_WIDTH)
            };
            let height = (natural.height * width / natural.width).max(1);
            plugin.resize(display, EditorSize::new(width, height))?;
            last_width = poll.width;
        }
        monitor.update(plugin, &poll.blocks)?;
        display.events(&poll.events)?;
        poll.flush(plugin, display, monitor, &mut settle)?;
        plugin.pump(display)?;
        respond(stream, params, display, plugin, &poll)?;
    }
    Ok(())
}

impl Poll {
    /// Native widgets typically commit edits on their next timer tick.
    /// Allow callbacks to finish even if the snapshot and button release
    /// arrive in the same write.
    fn flush(
        &self,
        plugin: &mut Instance<'_>,
        display: &mut Display,
        monitor: &mut Monitor,
        settle: &mut Instant,
    ) -> Result<()> {
        if !self.events.is_empty() {
            *settle = Instant::now() + Duration::from_millis(48);
        }
        if self.snapshot {
            while Instant::now() < *settle {
                plugin.pump(display)?;
                monitor.tick(plugin, false)?;
                thread::sleep(Duration::from_millis(4));
            }
            monitor.tick(plugin, true)?;
        }
        Ok(())
    }
}

fn read_poll(
    input: &mut dyn BufRead,
    mut pump: impl FnMut() -> Result<()>,
) -> Result<Option<Poll>> {
    let mut line = Vec::new();
    loop {
        pump()?;
        let before = line.len();
        match (&mut *input)
            .take((512 << 10) - line.len() as u64)
            .read_until(b'\n', &mut line)
        {
            Ok(0) if line.is_empty() => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if line.len() == before {
                    thread::sleep(Duration::from_millis(4));
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    ensure!(line.pop() == Some(b'\n'), "Bad editor control line");
    let poll: Poll = serde_json::from_slice(&line)?;
    ensure!(poll.events.len() <= 1024, "Too many editor events");
    Ok(Some(poll))
}

fn respond(
    stream: &mut Stream<'_>,
    params: &[Parameter],
    display: &Display,
    plugin: &mut Instance<'_>,
    poll: &Poll,
) -> Result<()> {
    let pixels = poll.capture.then(|| display.pixels()).transpose()?;
    let state = if poll.snapshot {
        plugin
            .snapshot()
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= STATE_LIMIT)
            .map(|bytes| BASE64_STANDARD.encode(bytes))
    } else {
        None
    };
    let parameters = params
        .iter()
        .filter_map(|p| {
            let value = plugin.value(p.id)?;
            (p.min..=p.max).contains(&value).then_some((p.id, value))
        })
        .collect();
    let reply = Frame {
        width: display.size.width,
        height: display.size.height,
        capture: poll.capture,
        parameters,
        state,
    };
    stream.header(&reply, 8 * 1024 * 1024)?;
    if let Some(bytes) = pixels {
        stream.out.write_all(&bytes)?;
    }
    stream.out.flush()?;
    *stream.started = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_obeys_framing_and_event_limits() {
        let line =
            b"{\"capture\":true,\"snapshot\":false,\"width\":360,\"events\":[[0,48,66],[1,1,0]]}\n";
        let mut input = &line[..];
        let poll = read_poll(&mut input, || Ok(())).unwrap().unwrap();
        assert_eq!(poll.width, 360);
        assert_eq!(poll.events, [[0, 48, 66], [1, 1, 0]]);
        assert!(read_poll(&mut input, || Ok(())).unwrap().is_none());
        assert!(read_poll(&mut &line[..line.len() - 1], || Ok(())).is_err());
        let mut too_many=serde_json::json!({"capture":false,"snapshot":true,"width":0,"events":vec![[0,1,1];1025]}).to_string();
        too_many.push('\n');
        assert!(read_poll(&mut too_many.as_bytes(), || Ok(())).is_err());
    }
}
