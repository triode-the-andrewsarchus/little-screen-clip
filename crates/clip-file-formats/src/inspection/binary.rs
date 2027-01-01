//! Streaming, byte-exact statistics. Retain histograms, never the file payload.
mod icon;
mod layout;
use super::{Report, Visual};
pub use layout::{Layout, Section, known, uf2_payload_size};

pub const CLASSES: [&str; 6] = [
    "Zero",
    "FF",
    "Printable ASCII",
    "Whitespace",
    "Controls",
    "Other high",
];
pub struct Window {
    pub start: u64,
    pub end: u64,
    pub entropy: f32,
    /// Entropy at the boundary with the previous window, using the last
    /// half of that window and the first half of this one.
    pub boundary_entropy: Option<f32>,
    pub classes: [u64; 6],
}
impl Window {
    fn new(start: u64, end: u64, bins: &[u64; 256]) -> Self {
        let mut classes = [0; 6];
        let mut entropy = 0.;
        for (value, &n) in bins.iter().enumerate().filter(|(_, n)| **n > 0) {
            let p = n as f64 / (end - start) as f64;
            entropy -= p * p.log2();
            let class = match value {
                0 => 0,
                255 => 1,
                33..=126 => 2,
                9..=13 | 32 => 3,
                1..=31 | 127 => 4,
                _ => 5,
            };
            classes[class] += n;
        }
        Self {
            start,
            end,
            entropy: entropy as f32,
            boundary_entropy: None,
            classes,
        }
    }
    pub fn breakdown(&self) -> String {
        CLASSES
            .into_iter()
            .zip(self.classes)
            .map(|(label, n)| {
                format!(
                    "{label} {n} ({:.1}%)",
                    100. * n as f64 / (self.end - self.start).max(1) as f64
                )
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

pub struct Profile {
    pub windows: Vec<Window>,
    pub total: Window,
    pub histogram: [u64; 256],
}
impl Profile {
    pub fn heap_bytes(&self) -> usize {
        size_of::<Self>() + self.windows.capacity() * size_of::<Window>()
    }
    pub fn report(self, description: String, hash: String, sections: &[Section]) -> Report {
        let mut doc = Report::new("Binary · byte distribution");
        doc.summary = format!(
            "{description} · {:.3} bits/byte · {} distinct bytes",
            self.total.entropy,
            self.histogram.iter().filter(|&&n| n != 0).count()
        );
        doc.row(
            "Whole file",
            format!("{} bytes", self.total.end),
            self.total.breakdown(),
        );
        doc.row("SHA-256", hash, "");
        for section in sections {
            doc.row(
                &section.name,
                format!("{} bytes", section.end - section.start),
                format!(
                    "File offsets 0x{:08X} – 0x{:08X}",
                    section.start,
                    section.end - 1
                ),
            );
        }
        // Keep windows last so the chart can select their rows by index.
        for w in &self.windows {
            doc.row(
                format!("0x{:08X} – 0x{:08X}", w.start, w.end - 1),
                format!("{:.3} bits/byte", w.entropy),
                w.breakdown(),
            );
        }
        doc.visual = Visual::Binary(Box::new(self));
        doc
    }
}

pub struct Builder {
    stride: u64,
    pos: u64,
    start: u64,
    current: [u64; 256],
    previous: [u64; 256],
    boundary_entropy: Option<f32>,
    histogram: [u64; 256],
    windows: Vec<Window>,
}

impl Builder {
    pub fn new(size: u64) -> Self {
        Self {
            stride: size.div_ceil(1024).max(128),
            pos: 0,
            start: 0,
            current: [0; 256],
            previous: [0; 256],
            boundary_entropy: None,
            histogram: [0; 256],
            windows: Vec::new(),
        }
    }
    pub fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = (self.stride - (self.pos - self.start)).min(data.len() as u64) as usize;
            let (head, tail) = data.split_at(n);
            for &v in head {
                self.current[v as usize] += 1;
            }
            self.pos += n as u64;
            data = tail;
            if self.pos - self.start == self.stride {
                self.flush();
            }
        }
    }
    fn flush(&mut self) {
        for (sum, count) in self.histogram.iter_mut().zip(self.current) {
            *sum += count;
        }
        // Adjacent half-window histograms give 50% overlap without
        // buffering payload bytes or counting any byte twice globally.
        if self.start > 0 {
            let merged = std::array::from_fn(|i| self.previous[i] + self.current[i]);
            let mut window = Window::new(self.start - self.stride, self.pos, &merged);
            if (self.start / self.stride).is_multiple_of(2) {
                self.boundary_entropy = Some(window.entropy);
            } else {
                window.boundary_entropy = self.boundary_entropy.take();
                self.windows.push(window);
            }
        }
        self.start = self.pos;
        self.previous = std::mem::replace(&mut self.current, [0; 256]);
    }
    pub fn finish(mut self) -> Profile {
        if self.pos > self.start {
            self.flush();
        }
        let covered = self.windows.last().map_or(0, |w| w.end);
        if covered < self.pos {
            let mut tail = Window::new(covered, self.pos, &self.previous);
            tail.boundary_entropy = self.boundary_entropy;
            self.windows.push(tail);
        }
        Profile {
            total: Window::new(0, self.pos, &self.histogram),
            windows: self.windows,
            histogram: self.histogram,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chunk_boundaries_do_not_split_windows_or_lose_the_tail() {
        let mut b = Builder::new(515);
        b.push(&[0; 180]);
        b.push(&[0; 76]);
        b.push(&(0..=255).collect::<Vec<_>>());
        b.push(b"A \n");
        let p = b.finish();
        assert_eq!(p.windows.len(), 3);
        assert_eq!(p.windows[0].entropy, 0.);
        assert_eq!(p.windows[1].entropy, 8.);
        assert_eq!(p.windows[2].classes, [0, 0, 1, 2, 0, 0]);
        assert_eq!(p.total.classes.iter().sum::<u64>(), 515);
        assert_eq!(p.histogram[0], 257);
        assert_eq!(p.total.end, 515);
    }
    #[test]
    fn entropy_samples_the_boundary_between_uniform_windows() {
        let mut b = Builder::new(512);
        b.push(&[0; 256]);
        b.push(&[255; 256]);
        let p = b.finish();
        assert_eq!(p.total.entropy, 1.);
        assert_eq!(p.windows.len(), 2);
        assert!(p.windows.iter().all(|w| w.entropy == 0.));
        assert_eq!(p.windows[1].boundary_entropy, Some(1.));
    }
    #[test]
    fn empty_and_large_profiles_have_bounded_rows() {
        let p = Builder::new(0).finish();
        assert!(p.windows.is_empty() && p.total.entropy == 0.);
        let mut b = Builder::new(1_000_000);
        for _ in 0..1000 {
            b.push(&[255; 1000]);
        }
        let p = b.finish();
        assert_eq!(p.windows.len(), 512);
        assert_eq!(p.total.classes[1], 1_000_000);
    }
}
