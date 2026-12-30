//! TracePacket fields from Perfetto's trace, track_event and ftrace schemas.
use super::{events::Trace, wire::Message, *};
use std::collections::HashMap;

#[derive(Default)]
struct Sequence {
    names: HashMap<u64, Arc<str>>,
    track: u64,
    clock: Option<u64>,
}
#[derive(Default)]
struct Reader {
    trace: Trace,
    tracks: HashMap<u64, Arc<str>>,
    sequences: HashMap<u64, Sequence>,
    switches: HashMap<u64, (u64, Arc<str>)>,
    interned: usize,
    clock: Option<u64>,
    expanded: usize,
    packets: usize,
}
impl Reader {
    fn track(&mut self, data: &[u8]) -> Result<()> {
        let d = Message::parse(data)?;
        let id = d.num(1).unwrap_or_default();
        let mut name = d.text(2).or_else(|| d.text(10)).or_else(|| d.text(13));
        if let Some(raw) = d.one(4) {
            let thread = Message::parse(raw)?;
            name = name
                .or_else(|| thread.text(5))
                .or_else(|| Some(format!("TID {}", thread.num(2).unwrap_or_default()).into()));
        }
        if let Some(name) = name {
            self.tracks.insert(id, name);
        }
        Ok(())
    }
    fn names(&mut self, p: &Message<'_>, seq: u64) -> Result<()> {
        let state = self.sequences.entry(seq).or_default();
        if p.num(13).unwrap_or(0) & 1 != 0 || p.num(41) == Some(1) {
            *state = Sequence::default();
        }
        if let Some(raw) = p.one(59) {
            let defaults = Message::parse(raw)?;
            state.clock = defaults.num(58);
            if let Some(raw) = defaults.one(11) {
                state.track = Message::parse(raw)?.num(11).unwrap_or(0);
            }
        }
        if let Some(raw) = p.one(12) {
            for raw in Message::parse(raw)?.all(2) {
                self.interned += 1;
                if self.interned > EVENTS {
                    return Err("Perfetto name limit".into());
                }
                let item = Message::parse(raw)?;
                if let (Some(key), Some(text)) = (item.num(1), item.text(2)) {
                    state.names.insert(key, text);
                }
            }
        }
        Ok(())
    }
    fn event(&mut self, p: &Message<'_>, seq: u64, raw: &[u8]) -> Result<()> {
        let event = Message::parse(raw)?;
        let state = &self.sequences[&seq];
        let clock = p.num(58).or(state.clock).unwrap_or(6);
        let Some(time) = p.num(8) else {
            self.trace.partial = true;
            return Ok(());
        };
        if *self.clock.get_or_insert(clock) != clock {
            self.trace.partial = true;
            return Ok(());
        }
        let id = event.num(11).unwrap_or(state.track);
        let name = event
            .text(23)
            .or_else(|| state.names.get(&event.num(10)?).cloned())
            .or_else(|| self.tracks.get(&id).cloned())
            .unwrap_or_else(|| "Unnamed event".into());
        let track = match self.tracks.get(&id) {
            Some(s) => format!("{s} · track {id}"),
            None if id == 0 => format!("Sequence {seq}"),
            None => format!("Track {id}"),
        }
        .into();
        let t = time as f64;
        match event.num(9) {
            Some(1) => self.trace.begin(track, name, t),
            Some(2) => self.trace.end(track, t),
            Some(3) => self.trace.push(track, name, t, None, "Instant".into()),
            Some(4) => {
                let v = event
                    .num(30)
                    .map(|n| (n as i64).to_string())
                    .or_else(|| event.num(44).map(|n| f64::from_bits(n).to_string()));
                self.trace.push(
                    track,
                    name,
                    t,
                    None,
                    format!("Counter · {}", v.as_deref().unwrap_or("unknown")),
                );
            }
            _ => self.trace.partial = true,
        }
        Ok(())
    }
    fn switch(&mut self, cpu: u64, t: u64, name: Arc<str>) {
        if let Some((last, previous)) = self.switches.insert(cpu, (t, name)) {
            self.trace.push(
                format!("CPU {cpu}").into(),
                previous,
                last as f64,
                Some(t as f64 - last as f64),
                "Scheduled between switches".into(),
            );
        }
    }
    fn ftrace(&mut self, raw: &[u8]) -> Result<()> {
        let bundle = Message::parse(raw)?;
        let cpu = bundle.num(1).unwrap_or(0);
        if bundle.num(3) == Some(1) {
            self.trace.partial = true;
            self.switches.remove(&cpu);
        }
        for raw in bundle.all(2) {
            let e = Message::parse(raw)?;
            if let (Some(t), Some(s)) = (e.num(1), e.one(4)) {
                let fields = Message::parse(s)?;
                self.switch(cpu, t, task(fields.text(5), fields.num(6)));
            } else {
                self.trace.partial = true;
            }
        }
        if let Some(data) = bundle.one(4) {
            let compact = Message::parse(data)?;
            let names: Vec<_> = compact
                .all(5)
                .map(|v| label(&String::from_utf8_lossy(v)))
                .collect();
            let mut t = 0u64;
            let pids = compact.list(3, EVENTS)?;
            let ids = compact.list(6, EVENTS)?;
            for (i, dt) in compact.list(1, EVENTS)?.into_iter().enumerate() {
                t = t.checked_add(dt).ok_or("Perfetto timestamp overflow")?;
                let name = ids.get(i).and_then(|&n| names.get(n as usize)).cloned();
                self.switch(cpu, t, task(name, pids.get(i).copied()));
            }
        }
        Ok(())
    }
    fn decompress(&mut self, p: &Message<'_>, cancel: &AtomicBool) -> Result<Vec<u8>> {
        let remaining = MAX_BYTES - self.expanded;
        let inner = if let Some(z) = p.one(50) {
            expand(flate2::read::ZlibDecoder::new(z), remaining, cancel)?
        } else {
            let mut z = zstd::stream::read::Decoder::new(p.one(133).unwrap_or_default())
                .map_err(|e| e.to_string())?;
            z.window_log_max(26).map_err(|e| e.to_string())?;
            expand(z, remaining, cancel)?
        };
        self.expanded += inner.len();
        Ok(inner)
    }
    fn packets(&mut self, data: &[u8], nested: bool, cancel: &AtomicBool) -> Result<()> {
        for raw in Message::parse(data)?.all(1) {
            check(cancel)?;
            self.packets += 1;
            if self.trace.full()
                || self.packets > 300_000
                || self.tracks.len() + self.sequences.len() > NAMES
            {
                self.trace.partial = true;
                break;
            }
            let p = Message::parse(raw)?;
            if p.one(50).is_some() || p.one(133).is_some() {
                if nested {
                    return Err("Nested Perfetto compression".into());
                }
                let inner = self.decompress(&p, cancel)?;
                self.packets(&inner, true, cancel)?;
            } else {
                self.packet(&p)?;
            }
        }
        Ok(())
    }
    fn packet(&mut self, p: &Message<'_>) -> Result<()> {
        let seq = p.num(10).unwrap_or(0);
        self.names(p, seq)?;
        if let Some(d) = p.one(60) {
            self.track(d)?;
        }
        if let Some(raw) = p.one(11) {
            self.event(p, seq, raw)?;
        }
        if let Some(raw) = p.one(1) {
            if *self.clock.get_or_insert(6) == 6 {
                self.ftrace(raw)?;
            } else {
                self.trace.partial = true;
            }
        }
        Ok(())
    }
}
fn task(name: Option<Arc<str>>, pid: Option<u64>) -> Arc<str> {
    format!(
        "{} [{}]",
        name.as_deref().unwrap_or("Task"),
        pid.unwrap_or(0)
    )
    .into()
}
pub(super) fn parse(data: &[u8], cancel: &AtomicBool) -> Result<Report> {
    let mut reader = Reader::default();
    reader.packets(data, false, cancel)?;
    let mut report = reader.trace.finish("Perfetto", "ns", cancel)?;
    report.row(
        "Packets",
        reader.packets.to_string(),
        format!(
            "{} named tracks · clock ID {} · TrackEvent and CPU switch records only",
            reader.tracks.len(),
            reader.clock.unwrap_or(6)
        ),
    );
    Ok(report)
}
