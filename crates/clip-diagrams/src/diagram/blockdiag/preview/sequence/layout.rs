use super::*;

impl<'a> Sequence<'a> {
    /// Reserve room at both boundaries while a fragment is open. Consecutive
    /// blocks share a margin, but nested blocks need separate caption tabs.
    fn margins(&self) -> (Vec<i32>, Vec<i32>) {
        let mut depths = vec![vec![0; self.events.len()]; self.people.len() + 1];
        let mut starts = vec![0; self.events.len()];
        let mut ends = starts.clone();
        for f in &self.fragments {
            for i in [f.left, f.right + 1] {
                for d in &mut depths[i][f.events.clone()] {
                    *d += 1;
                }
            }
            starts[f.events.start] += 1;
            ends[f.events.end - 1] += 1;
        }
        let mut vertical = vec![40; self.events.len() + 1];
        for (i, count) in starts.iter().enumerate() {
            if *count > 0 {
                vertical[i] += 8 + 20 * (count - 1);
            }
            vertical[i + 1] += 4 * (ends[i] - 1).max(0);
        }
        let gaps = depths
            .into_iter()
            .map(|v| 8 * v.into_iter().max().unwrap_or(0))
            .collect();
        (gaps, vertical)
    }

    fn headers(&mut self, gaps: &[i32]) -> i32 {
        let mut x = 0;
        for (i, p) in self.people.iter_mut().enumerate() {
            x += if i == 0 { 64 } else { self.spacing - 128 };
            x += gaps[i];
            p.header.x = x;
            x += p.header.w;
        }
        x + 64 + gaps[self.people.len()]
    }

    fn columns(&mut self, paper: &mut Paper, gaps: &mut [i32]) -> Option<i32> {
        let n = self.people.len();
        let mut width = self.headers(gaps);
        for i in 0..self.events.len() {
            let Event::Message(m) = self.events[i] else {
                continue;
            };
            paper.size = m.size.unwrap_or(self.size);
            let extra = self.extra_width(paper, m)?;

            if extra > 0 {
                let column = if m.a == m.b && m.a + 1 == n {
                    n
                } else {
                    m.right()
                };
                gaps[column] += extra;
                width = self.headers(gaps);
            }
            if !m.notes[0].is_empty() {
                let short = text_size(paper, m.notes[0])?.0 + 64 - self.people[m.left()].center();
                if short > 0 {
                    gaps[0] += short;
                    width = self.headers(gaps);
                }
            }
            if !m.notes[1].is_empty() {
                let x =
                    self.people[m.right()].center() + if m.a == m.b { self.fold(m.a) } else { 0 };
                let short = x
                    + text_size(paper, m.notes[1])?.0
                    + 40
                    + if m.right() + 1 == n { 16 } else { 0 }
                    - width;
                if short > 0 {
                    gaps[n] += short;
                    width += short;
                }
            }
        }
        (width <= 8192).then_some(width)
    }

    // A single word cannot break across rows. Self messages have only
    // half the inter-column space available on the right of the lifeline.
    fn extra_width(&self, paper: &Paper, m: Message<'_>) -> Option<i32> {
        if m.a == m.b {
            let target = (text_size(paper, m.label)?.0 + 16).min(256);
            return Some(2 * (target - self.fold(m.a)));
        }
        let available = self.people[m.right()].center() - self.people[m.left()].center() - 52;
        let mut extra = 0;
        for word in label_lines(m.label).flat_map(str::split_ascii_whitespace) {
            extra = extra.max(paper.measure(word)?.0 - available);
        }
        Some(extra)
    }

    pub(super) fn fold(&self, i: usize) -> i32 {
        let h = self.people[i].header;
        let space = if i + 1 == self.people.len() {
            24
        } else if i == 0 {
            h.x / 2
        } else {
            self.spacing / 2 - 64
        };
        h.w / 2 + space
    }

    pub(super) fn layout(&mut self, paper: &mut Paper) -> Option<Layout<'a>> {
        let (mut gaps, vertical) = self.margins();
        let width = self.columns(paper, &mut gaps)?;
        let mut rows = Vec::new();
        let mut cursor = 80;
        let mut reserved = false;
        let mut messages = 0;
        for (i, e) in self.events.iter().enumerate() {
            cursor += vertical[i];
            let row = match e {
                Event::Separator { .. } => Row {
                    y: cursor,
                    top: cursor,
                    height: 40,
                    ..Default::default()
                },
                Event::Message(m) => {
                    messages += 1;
                    let width = if m.a == m.b {
                        self.fold(m.a) - 16
                    } else {
                        self.people[m.right()].center() - self.people[m.left()].center() - 52
                    };
                    paper.size = m.size.unwrap_or(self.size);
                    let row = m.measure(paper, cursor, width, reserved)?;
                    // Sizing a right note queries the reference page size.
                    // This fixes the minimum height of rows below it.
                    reserved |= !m.notes[1].is_empty();
                    row
                }
            };
            cursor += row.height;
            if cursor > 8192 {
                return None;
            }
            rows.push(row);
        }
        let height = cursor + vertical[rows.len()] + 24;
        let lifeline_end = cursor + vertical[messages] / 2 + 32;
        let bars = if self.activation {
            self.activities(&mut rows, lifeline_end - 16)?
        } else {
            vec![]
        };
        paper.size = self.size;
        Some(Layout {
            width,
            height,
            rows,
            bars,
            lifeline_end,
        })
    }

    /// Each outstanding call owns one rectangle. Close it at the row of its
    /// return, without rescanning previous messages or earlier activity spans.
    fn activities(&self, rows: &mut [Row<'_>], end: i32) -> Option<Vec<Box2>> {
        let Some(first) = self.events.iter().find_map(|e| {
            if let Event::Message(m) = e {
                Some(m.a)
            } else {
                None
            }
        }) else {
            return Some(vec![]);
        };
        let mut depths = self
            .people
            .iter()
            .enumerate()
            .map(|(i, p)| (p.active || i == first).then_some(1_i32))
            .collect::<Vec<_>>();
        let mut open = vec![Vec::<usize>::new(); self.people.len()];
        let mut bars: Vec<Box2> = Vec::new();
        for (i, (event, row)) in self.events.iter().zip(rows).enumerate() {
            let mut touched = 0..depths.len();
            let mut delayed = None;
            if let Event::Message(m) = event {
                if m.activate {
                    m.update_depth(&mut depths[m.b]);
                }
                row.indent = (depths[m.left()].unwrap_or(0) - 1).max(0) * 4;
                delayed = m.diagonal.then_some(m.b);
                if i > 0 {
                    touched = m.b..m.b + 1;
                }
            } else if i > 0 {
                continue;
            }
            for j in touched {
                let stack = &mut open[j];
                let level = depths[j].unwrap_or(0).max(0) as usize;
                if level > 12 {
                    return None;
                }
                while stack.len() > level {
                    let bar = &mut bars[stack.pop()?];
                    bar.h = row.y - bar.y;
                }
                while stack.len() < level {
                    let x = self.people[j].center() - 4 + 4 * stack.len() as i32;
                    let y = row.y + if delayed == Some(j) { 7 } else { 0 };
                    stack.push(bars.len());
                    bars.push(Box2 {
                        x,
                        y,
                        w: 8,
                        h: end - y,
                    });
                }
            }
        }
        Some(bars)
    }
}

impl<'a> Message<'a> {
    fn update_depth(self, depth: &mut Option<i32>) {
        // A return from an as-yet unseen participant starts it at depth zero.
        *depth = Some(if self.back {
            depth.unwrap_or(1) - 1
        } else {
            depth.unwrap_or(0) + 1
        });
    }

    fn measure(self, paper: &Paper, top: i32, width: i32, reserved: bool) -> Option<Row<'a>> {
        let mut lines = Vec::new();
        let mut text_height = 0;
        for paragraph in label_lines(self.label) {
            for line in wrapped(paper, paragraph, width)? {
                text_height += paper.measure(line)?.1 + 2;
                lines.push(line);
            }
        }
        if text_height > 0 {
            text_height += 2;
        }
        let extra = if self.diagonal {
            30
        } else if self.a == self.b {
            16
        } else {
            0
        };
        let mut height = (text_height + 10 + extra).max(if reserved { 40 } else { 0 });
        let mut y = top + text_height;
        for note in self.notes.iter().filter(|n| !n.is_empty()) {
            let h = text_size(paper, note)?.1 + 4;
            if h >= height {
                height = h;
                y = top + h / 2;
            }
        }
        Some(Row {
            top,
            y,
            lines,
            height,
            indent: 0,
        })
    }
}

fn wrapped<'a>(paper: &Paper, s: &'a str, width: i32) -> Option<Vec<&'a str>> {
    let mut lines = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let mut end = 0;
        for word in rest.split_inclusive(' ') {
            let n = end + word.len();
            if end != 0 && paper.measure(rest[..n].trim_end())?.0 > width {
                break;
            }
            end = n;
        }
        let (line, tail) = rest.split_at(end);
        lines.push(line.trim_end());
        rest = tail.trim_start();
    }
    Some(lines)
}
