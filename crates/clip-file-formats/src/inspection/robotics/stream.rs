use super::{AtomicBool, Frame, Ordering, Recording, Sample, Topic, sensors};

const MAX_TOPICS: usize = 256;
const MAX_FIELDS: usize = 128;

struct Channel {
    topic: Topic,
    memory: usize,
    stride: u64,
}

pub(super) struct Collector<'a> {
    pub(super) token: &'a AtomicBool,
    channels: Vec<Channel>,
    count: u64,
    retained: usize,
    limit: usize,
    pub(super) bytes_left: usize,
    pub(super) partial: bool,
    strip: bool,
    records: usize,
}

impl<'a> Collector<'a> {
    pub(super) fn new(strip: bool, token: &'a AtomicBool) -> Self {
        Self {
            token,
            channels: vec![],
            count: 0,
            retained: 0,
            limit: if strip { 6 << 20 } else { 56 << 20 },
            bytes_left: if strip { 48 << 20 } else { 384 << 20 },
            partial: false,
            strip,
            records: 0,
        }
    }

    pub(super) fn counts(token: &'a AtomicBool) -> Self {
        Self {
            limit: 0,
            bytes_left: 8 << 20,
            ..Self::new(true, token)
        }
    }

    // Budget unpacked data as well as input bytes. A highly compressed
    // recording is allowed no more work than its uncompressed counterpart.
    pub(super) fn admit(&mut self, bytes: usize) -> Result<bool, String> {
        if self.token.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        self.records += 1;
        if self.partial || self.records > 400_000 || bytes > self.bytes_left {
            self.partial = true;
            return Ok(false);
        }
        self.bytes_left -= bytes;
        Ok(true)
    }

    pub(super) fn topic(
        &mut self,
        name: &str,
        schema: &str,
        encoding: &str,
    ) -> Result<usize, String> {
        if name.len() > 1024 || schema.len() > 1024 || encoding.len() > 64 {
            return Err("Overlong sensor identifier".into());
        }
        if let Some(i) = self.channels.iter().position(|c| {
            c.topic.name == name && c.topic.schema == schema && c.topic.encoding == encoding
        }) {
            return Ok(i);
        }
        if self.channels.len() >= MAX_TOPICS {
            return Err("Too many recording topics".into());
        }
        let topic = Topic {
            name: name.to_owned(),
            schema: schema.to_owned(),
            encoding: encoding.to_owned(),
            count: 0,
            bytes: 0,
            range: [u64::MAX, 0],
            samples: vec![],
            fields: vec![],
        };
        self.channels.push(Channel {
            topic,
            memory: 0,
            stride: 1,
        });
        Ok(self.channels.len() - 1)
    }

    pub(super) fn message(
        &mut self,
        id: usize,
        time: u64,
        published: Option<u64>,
        data: &[u8],
    ) -> Result<(), String> {
        let channel = self.channels.get_mut(id).ok_or("Unknown topic")?;
        let t = &mut channel.topic;
        t.count += 1;
        t.bytes += data.len() as u64;
        t.range = [t.range[0].min(time), t.range[1].max(time)];
        self.count += 1;
        if self.limit == 0 || !(t.count - 1).is_multiple_of(channel.stride) {
            return Ok(());
        }
        let edge = if self.strip { 240 } else { 640 };
        let packet = sensors::decode(&t.schema, &t.encoding, data, edge);
        let values = fields(&mut t.fields, packet.fields);
        let sample = Sample {
            time,
            source_time: packet.stamp.or(published).filter(|n| *n != 0 && *n != time),
            detail: packet.detail,
            values,
            frame: packet.frame,
        };
        let size = sample.heap_bytes() + size_of::<Sample>();
        channel.memory += size;
        self.retained += size;
        let frames = sample.frame.is_some();
        t.samples.push(sample);
        let max = match (self.strip, frames) {
            (true, true) => 6,
            (false, true) => 48,
            (true, false) => 384,
            _ => 4096,
        };
        if t.samples.len() > max {
            self.retained -= channel.thin();
        }
        self.reduce();
        Ok(())
    }

    fn reduce(&mut self) {
        while self.retained > self.limit {
            let Some(c) = self
                .channels
                .iter_mut()
                .filter(|c| c.topic.samples.len() > 1)
                .max_by_key(|c| c.memory)
            else {
                self.partial = true;
                return;
            };
            self.retained -= c.thin();
        }
    }

    pub(super) fn empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn finish(self) -> Result<Recording, String> {
        if self.token.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        if self.channels.is_empty() && self.partial {
            return Err("No topics in the bounded preview".into());
        }
        let mut interval = [u64::MAX, 0];
        let mut topics = Vec::with_capacity(self.channels.len());
        for mut channel in self.channels {
            let t = &mut channel.topic;
            t.samples.sort_by_key(|p| p.time);
            t.samples.shrink_to_fit();
            if t.count > 0 {
                interval[0] = interval[0].min(t.range[0]);
                interval[1] = interval[1].max(t.range[1]);
            } else {
                t.range = [0; 2];
            }
            topics.push(channel.topic)
        }
        if self.count == 0 {
            interval = [0; 2];
        }
        topics.sort_by(|a, b| a.name.cmp(&b.name));
        let primary = topics
            .iter()
            .enumerate()
            .max_by_key(|(_, topic)| importance(topic))
            .map_or(0, |p| p.0);
        Ok(Recording {
            topics,
            messages: self.count,
            interval,
            primary,
            partial: self.partial,
        })
    }
}

impl Channel {
    // Retain an evenly spaced history rather than thousands of consecutive
    // events at the beginning of the recording. Keep the earliest sample.
    fn thin(&mut self) -> usize {
        let mut index = 0;
        let mut freed = 0;
        self.topic.samples.retain(|s| {
            index += 1;
            let keep = index % 2 == 1;
            if !keep {
                freed += s.heap_bytes() + size_of::<Sample>();
            }
            keep
        });
        self.stride = self.stride.saturating_mul(2);
        self.memory -= freed;
        freed
    }
}

fn fields(names: &mut Vec<String>, fields: Vec<(String, f64)>) -> Vec<f64> {
    let mut values = Vec::with_capacity(fields.len().min(MAX_FIELDS));
    for (name, value) in fields {
        if name.len() > 192 || !value.is_finite() {
            continue;
        }
        let index = match names.iter().position(|s| *s == name) {
            Some(i) => i,
            None if names.len() >= MAX_FIELDS => continue,
            None => {
                names.push(name);
                names.len() - 1
            }
        };
        if values.len() <= index {
            values.resize(index + 1, f64::NAN)
        }
        values[index] = value;
    }
    values
}

fn importance(t: &Topic) -> (u8, u64) {
    let kind = match t.samples.iter().find_map(|s| s.frame.as_ref()) {
        Some(Frame::Image(_)) => 3,
        Some(Frame::Points(_)) => 2,
        None => u8::from(!t.fields.is_empty()),
    };
    (kind, t.count)
}
