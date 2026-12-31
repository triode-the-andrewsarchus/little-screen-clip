use super::*;
use std::fmt::Write;

impl Sequence<'_> {
    pub(super) fn paint(&self, paper: &mut Paper, page: &Layout<'_>) -> Option<()> {
        self.background(paper, page)?;
        self.lifelines(paper, page)?;
        for p in &self.people {
            let size = p.size.unwrap_or(self.size);
            paper.size = size;
            write!(paper.svg, r#"<g font-size="{size}">"#).ok()?;
            p.node.paint(paper, p.header)?;
            paper.svg.push_str("</g>");
        }
        self.messages_and_dividers(paper, page)?;
        for g in &self.groups {
            let (x, w) = self.span(&g.members, 8)?;
            paper.text(Box2 { x, y: 20, w, h: 20 }, g.label)?;
        }
        Some(())
    }

    fn background(&self, paper: &mut Paper, page: &Layout<'_>) -> Option<()> {
        if !page.bars.is_empty() {
            paper.svg.push_str(r#"<defs><linearGradient id="activity"><stop stop-opacity="0"/><stop offset=".25" stop-opacity=".23"/><stop offset=".5" stop-opacity=".46"/><stop offset=".75" stop-opacity=".23"/><stop offset="1" stop-opacity="0"/></linearGradient></defs>"#);
            for bar in &page.bars {
                paper.rect(
                    Box2 {
                        x: bar.x - 5,
                        y: bar.y + 6,
                        w: 24,
                        h: bar.h,
                    },
                    "url(#activity)",
                    "none",
                )?;
            }
        }
        for g in &self.groups {
            let (x, w) = self.span(&g.members, 8)?;
            paper.backdrop(
                Box2 {
                    x,
                    y: 30,
                    w,
                    h: page.height - 84,
                },
                g.fill,
            )?;
        }
        for p in &self.people {
            p.node.shadow(paper, p.header)?;
        }
        for (i, f) in self.fragments.iter().enumerate() {
            let nested = &self.fragments[i + 1..];
            self.frame(paper, page, f, nested)?;
        }
        Some(())
    }

    fn span(&self, members: &Range<usize>, margin: i32) -> Option<(i32, i32)> {
        let left = self.people.get(members.start)?.header;
        let right = self.people.get(members.end.checked_sub(1)?)?.header;
        Some((left.x - margin, right.x + right.w - left.x + margin * 2))
    }

    fn frame(
        &self,
        paper: &mut Paper,
        page: &Layout<'_>,
        f: &Fragment<'_>,
        later: &[Fragment<'_>],
    ) -> Option<()> {
        let above = later
            .iter()
            .filter(|g| g.events.start == f.events.start)
            .count() as i32;
        let below = later
            .iter()
            .filter(|g| g.events.end == f.events.end)
            .count() as i32;
        let (x, w) = self.span(&(f.left..f.right + 1), 32 - 8 * f.depth)?;
        let y = page.rows[f.events.start].top - 24 - 20 * above;
        let last = &page.rows[f.events.end - 1];
        let h = last.top + last.height + 8 + 8 * below - y;
        paper.rect(Box2 { x, y, w, h }, "none", f.color)?;
        let (tw, th) = paper.measure(f.kind)?;
        let (w, h) = (tw + 16, th + 4);
        write!(
            paper.svg,
            r#"<path d="M{x} {}h{w}l16 -{h}" fill="none" stroke="{}"/><g fill="{}">"#,
            y + h,
            f.color,
            f.color
        )
        .ok()?;
        paper.text(Box2 { x, y, w, h }, f.kind)?;
        paper.svg.push_str("</g>");
        Some(())
    }

    fn lifelines(&self, paper: &mut Paper, page: &Layout<'_>) -> Option<()> {
        for p in &self.people {
            let x = p.center();
            let mut y = 80;
            for (e, r) in self.events.iter().zip(&page.rows) {
                if matches!(e, Event::Separator { delay: true, .. }) {
                    paper.line((x, y), (x, r.top), "8 4")?;
                    paper.line((x, r.top + 8), (x, r.top + 32), "2 8")?;
                    y = r.top + 40;
                }
            }
            paper.line((x, y), (x, page.lifeline_end), "8 4")?;
        }
        for &b in &page.bars {
            paper.rect(b, "moccasin", "black")?;
        }
        Some(())
    }

    fn messages_and_dividers(&self, paper: &mut Paper, page: &Layout<'_>) -> Option<()> {
        for (e, r) in self.events.iter().zip(&page.rows) {
            match e {
                Event::Message(m) => {
                    paper.size = m.size.unwrap_or(self.size);
                    self.arrow(paper, r, *m)?;
                    self.labels(paper, r, *m)?;
                    paper.size = self.size;
                }
                Event::Separator { label, delay } => self.divider(paper, r, label, *delay)?,
            }
        }
        Some(())
    }

    fn divider(&self, paper: &mut Paper, r: &Row<'_>, label: &str, delay: bool) -> Option<()> {
        let (x, w) = self.span(&(0..self.people.len()), 24)?;
        let (tw, th) = paper.measure(label)?;
        if tw + 20 > w {
            return None;
        }
        let l = x + (w - tw - 16) / 2 - 2;
        let b = Box2 {
            x: l,
            y: r.top + (40 - th - 4) / 2 - 2,
            w: tw + 20,
            h: th + 8,
        };
        if delay {
            paper.rect(b, "white", "white")?;
        } else {
            for y in [r.top + 18, r.top + 22] {
                paper.line((x, y), (l, y), "none")?;
                paper.line((l + b.w, y), (x + w, y), "none")?;
            }
            paper.rect(b, "#d0d0d0", "black")?;
        }
        paper.text(b, label)
    }
}
