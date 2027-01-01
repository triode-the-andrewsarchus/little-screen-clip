//! Passive, bounded sensor recordings. All topics share the recorded log clock.
//! Decoding never loads ROS type support, runs a node or publishes messages.
mod bag;
mod capture;
mod package;
mod preview;
pub use preview::project;
mod sensors;
mod stream;
#[cfg(test)]
mod tests;
mod wire;

use super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, Visual};
use little_clip_core::kernel_interface::DocumentResources;
use std::sync::Arc;
use stream::Collector;

/// Declared indexes, or exact counts from a complete bounded scan of a
/// small unindexed recording. Never decode a sensor payload for sorting.
#[derive(Debug, Default)]
pub struct Inventory {
    pub topics: Option<usize>,
    pub messages: Option<u64>,
    pub start_ns: Option<u64>,
    pub duration_ns: Option<u64>,
}

impl Inventory {
    fn from_times(topics: usize, messages: u64, [start, end]: [u64; 2]) -> Self {
        Self {
            topics: Some(topics),
            messages: Some(messages),
            start_ns: (messages > 0).then_some(start),
            duration_ns: end.checked_sub(start).filter(|_| messages > 0),
        }
    }
}

pub fn inventory(file: &mut File, tag: &str, token: &AtomicBool) -> Result<Inventory, String> {
    use std::io::Seek;
    if token.load(Ordering::Relaxed) {
        return Err("Cancelled sensor inventory".into());
    }
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let indexed = match tag {
        "ros2-directory" => return package::inventory(file),
        "mcap" => capture::inventory(file, size, token)?,
        "bag" => bag::inventory(file, size, token)?,
        _ => return Err("Unknown recording format".into()),
    };
    if let Some(tags) = indexed {
        return Ok(tags);
    }
    if size > 4 << 20 {
        return Ok(Inventory::default());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let mut c = Collector::counts(token);
    if tag == "mcap" {
        capture::read(file, &mut c)?
    } else {
        bag::read(file, &mut c)?
    }
    let r = c.finish()?;
    if r.partial {
        return Ok(Inventory::default());
    }
    Ok(Inventory::from_times(
        r.topics.len(),
        r.messages,
        r.interval,
    ))
}

pub struct Recording {
    pub topics: Vec<Topic>,
    pub interval: [u64; 2],
    pub messages: u64,
    pub primary: usize,
    pub partial: bool,
}

pub struct Topic {
    pub name: String,
    pub schema: String,
    pub encoding: String,
    pub count: u64,
    pub bytes: u64,
    pub range: [u64; 2],
    pub samples: Vec<Sample>,
    pub fields: Vec<String>,
}

pub struct Sample {
    pub time: u64,
    pub source_time: Option<u64>,
    pub detail: String,
    pub values: Vec<f64>,
    pub frame: Option<Frame>,
}

pub enum Frame {
    Image(ImageThumbnail),
    Points(Vec<Point>),
}

#[derive(Clone, Copy)]
pub struct Point {
    pub xyz: [f32; 3],
    pub color: [u8; 3],
}

impl Topic {
    /// Use the last recorded event at or before the cursor. Do not silently
    /// borrow a future frame from a topic which has not started yet.
    pub fn at(&self, nanos: u64) -> Option<usize> {
        self.samples
            .partition_point(|m| m.time <= nanos)
            .checked_sub(1)
    }

    pub fn frequency(&self) -> f64 {
        let dt = self.range[1].saturating_sub(self.range[0]);
        if dt == 0 {
            0.
        } else {
            (self.count.saturating_sub(1)) as f64 * 1e9 / dt as f64
        }
    }
    fn heap_bytes(&self) -> usize {
        self.name.capacity()
            + self.schema.capacity()
            + self.encoding.capacity()
            + self.fields.capacity() * size_of::<String>()
            + self.fields.iter().map(String::capacity).sum::<usize>()
            + self.samples.capacity() * size_of::<Sample>()
            + self.samples.iter().map(Sample::heap_bytes).sum::<usize>()
    }
}

impl Sample {
    pub fn value(&self, index: usize) -> Option<f64> {
        self.values.get(index).copied().filter(|v| v.is_finite())
    }
    fn heap_bytes(&self) -> usize {
        self.detail.capacity()
            + self.values.capacity() * 8
            + match &self.frame {
                Some(Frame::Image(image)) => image.premultiplied_rgba.capacity(),
                Some(Frame::Points(points)) => points.capacity() * size_of::<Point>(),
                None => 0,
            }
    }
}

impl Recording {
    pub(super) fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.topics.capacity() * size_of::<Topic>()
            + self.topics.iter().map(Topic::heap_bytes).sum::<usize>()
    }
    pub fn seconds(&self, time: u64) -> f64 {
        time.saturating_sub(self.interval[0]) as f64 / 1e9
    }

    fn inspect(self, title: &str) -> Inspection {
        let mut doc = Report::new(title);
        doc.limited = self.partial;
        doc.summary = format!(
            "{} · {} · {:.3} s{}",
            super::counted(self.topics.len() as u64, "topic"),
            super::counted(self.messages, "message"),
            self.seconds(self.interval[1]),
            if self.partial { " · partial scan" } else { "" }
        );
        for topic in &self.topics {
            doc.row(
                &topic.name,
                format!("{} · {:.2} Hz", topic.count, topic.frequency()),
                format!("{} · {}", topic.schema, topic.encoding),
            );
        }
        let image = preview::poster(&self);
        doc.visual = Visual::Recording(Arc::new(self));
        Inspection { report: doc, image }
    }
}

/// Inspect the manifest and its named siblings inside one retained directory.
/// Returning None leaves the ordinary folder preview available.
pub fn directory(
    root: &DocumentResources,
    strip: bool,
    token: &AtomicBool,
) -> Option<Result<Inspection, String>> {
    let mut marker = little_clip_core::file_format::ros2_metadata(root)?;
    Some((|| {
        let source = little_clip_core::file_source::FileSource::capture_file(&marker)?;
        let doc = super::read_scoped(&mut marker, "ros2-directory", token, Some(root), strip)?;
        source.check_file(
            &root
                .open_reference_no_links("metadata.yaml")
                .map_err(|e| e.to_string())?,
        )?;
        Ok(doc)
    })())
}

pub(super) fn read(
    file: &mut File,
    tag: &str,
    root: Option<&DocumentResources>,
    strip: bool,
    token: &AtomicBool,
) -> Result<Inspection, String> {
    let mut collector = Collector::new(strip, token);
    let title = match tag {
        "mcap" => {
            capture::read(file, &mut collector)?;
            "MCAP"
        }
        "bag" => {
            bag::read(file, &mut collector)?;
            "ROS bag"
        }
        "ros2-directory" => {
            if let Some(manifest) = package::read(file, root, &mut collector)? {
                return Ok(manifest);
            }
            "ROS 2 bag"
        }
        _ => return Err("Unsupported recording".into()),
    };
    Ok(collector.finish()?.inspect(title))
}
