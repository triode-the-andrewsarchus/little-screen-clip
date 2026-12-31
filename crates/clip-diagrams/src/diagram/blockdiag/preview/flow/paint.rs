use super::*;
use std::fmt::Write;

impl Flow<'_> {
    pub(super) fn paint(&self, p: &mut Paper) -> Option<()> {
        let s = &self.settings;
        let groups = self.blocks[1..].iter().filter(|b| b.kind == Kind::Group);
        let nodes = self.blocks[1..].iter().filter(|b| b.kind != Kind::Group);
        for g in groups.clone().filter(|g| !g.border) {
            p.backdrop(g.area.grow(s.gap_x / 8, s.gap_y / 4), g.node.fill)?;
        }
        for b in nodes.clone() {
            b.shadow(p, s.shadow)?;
        }
        if self.activity {
            self.draw_headers(p)?;
        }
        for b in nodes {
            b.paint(p, s)?;
        }
        self.draw_edges(p)?;
        for g in groups {
            if g.border {
                p.svg.push_str(r#"<g stroke-width="3">"#);
                p.rect(g.area.grow(s.gap_x / 8, s.gap_y / 4), "none", g.node.fill)?;
                p.svg.push_str("</g>");
            }
            let h = s.gap_y / 2;
            p.text(
                Box2 {
                    y: g.area.y - h,
                    h,
                    ..g.area
                },
                g.node.label,
            )?;
        }
        Some(())
    }

    fn draw_headers(&self, p: &mut Paper) -> Option<()> {
        let first = self.lanes.first()?.area;
        let last = self.lanes.last()?.area;
        let bottom = self.blocks[0].area.bottom() + self.settings.gap_y / 2;
        for (i, lane) in self.lanes.iter().enumerate() {
            p.rect(lane.area, lane.fill, lane.fill)?;
            if lane.label.is_empty() {
                p.text(lane.area, &format!("Lane {}", i + 1))?;
            } else {
                p.text(lane.area, lane.label)?;
            }
        }
        let frame = Box2 {
            x: first.x,
            y: first.y,
            w: last.right() - first.x,
            h: bottom - first.y,
        };
        p.rect(frame, "none", "gray")?;
        write!(
            p.svg,
            r#"<path fill="none" stroke="gray" d="M{} {}H{}"#,
            first.x,
            first.bottom(),
            last.right()
        )
        .ok()?;
        for lane in &self.lanes[1..] {
            write!(p.svg, "M{} {}V{bottom}", lane.area.x, lane.area.y).ok()?;
        }
        p.svg.push_str("\"/>");
        Some(())
    }
}

impl Block<'_> {
    fn layers(&self) -> impl Iterator<Item = Box2> {
        let b = self.outline_box();
        let count = if self.stacked { 3 } else { 1 };
        (0..count).rev().map(move |i| Box2 {
            x: b.x + 4 * i,
            y: b.y + 4 * i,
            ..b
        })
    }

    fn shadow(&self, p: &mut Paper, style: Shadow) -> Option<()> {
        if style == Shadow::None || matches!(self.kind, Kind::Text | Kind::Dots | Kind::Hidden) {
            return Some(());
        }
        for b in self.layers() {
            if style == Shadow::Solid {
                self.shape(
                    p,
                    Box2 {
                        x: b.x + 3,
                        y: b.y + 6,
                        ..b
                    },
                    "black",
                    "black",
                )?;
            } else if matches!(
                self.kind,
                Kind::Box | Kind::Square | Kind::Rounded | Kind::Mail | Kind::Note
            ) {
                p.shadow(b, 0.7)?;
            } else {
                // Approximate the soft fringe without a per-node filter.
                for dy in [2, 6, 10] {
                    p.svg.push_str(r#"<g opacity="0.29">"#);
                    self.shape(
                        p,
                        Box2 {
                            x: b.x + 3,
                            y: b.y + dy,
                            ..b
                        },
                        "black",
                        "none",
                    )?;
                    p.svg.push_str("</g>");
                }
            }
        }
        Some(())
    }

    fn paint(&self, p: &mut Paper, s: &Settings<'_>) -> Option<()> {
        if self.dash != "none" {
            write!(p.svg, r#"<g stroke-dasharray="{}">"#, self.dash).ok()?;
        }
        for b in self.layers() {
            self.shape(p, b, self.node.fill, self.outline)?;
        }
        if self.dash != "none" {
            p.svg.push_str("</g>");
        }
        if let Some(number) = self.number {
            let badge = Box2 {
                x: self.area.x - 12,
                y: self.area.y - 12,
                w: 24,
                h: 24,
            };
            p.ellipse(badge, "pink", "black")?;
            p.fitted(badge, number, "")?;
        }
        if matches!(self.kind, Kind::Hidden | Kind::Dots) {
            return Some(());
        }
        self.label(p, s.vertical_text)
    }

    fn label(&self, p: &mut Paper, vertical: bool) -> Option<()> {
        let text = self.node.label;
        let area = self.label_box(p)?;
        if self.text != "black" {
            write!(p.svg, r#"<g fill="{}">"#, self.text).ok()?;
        }
        if self.rotate != 0 {
            p.rotated_text(area, self.rotate, text)?;
        } else if vertical {
            let lines = text
                .chars()
                .map(|ch| ch.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            caption(p, area, &lines)?;
        } else {
            let display = abbreviate(p, text, area)?;
            caption(p, area, &display)?;
        }
        if self.text != "black" {
            p.svg.push_str("</g>");
        }
        Some(())
    }

    fn label_box(&self, p: &Paper) -> Option<Box2> {
        let b = self.outline_box();
        Some(match self.kind {
            Kind::Begin | Kind::End | Kind::Mini => Box2 {
                x: b.right(),
                y: self.area.y,
                w: text_size(p, self.node.label)?.0,
                h: self.area.h / 2,
            },
            Kind::Diamond => self.area,
            Kind::Mail => Box2 {
                y: b.y + 16,
                h: b.h - 16,
                ..b
            },
            Kind::Database => Box2 {
                y: b.y + 12,
                h: b.h - 16,
                ..b
            },
            Kind::Input => b.grow(-24, 0),
            Kind::LoopIn => Box2 {
                y: b.y + b.h / 4,
                h: b.h - b.h / 4,
                ..b
            },
            Kind::LoopOut => Box2 {
                h: b.h - b.h / 4,
                ..b
            },
            Kind::Cloud => Box2 {
                x: b.x + 2 * (b.w / 12),
                y: b.y + b.h / 5,
                w: 9 * (b.w / 12),
                h: 3 * (b.h / 5),
            },
            Kind::Actor => Box2 {
                y: b.cy() + self.actor_radius(p)? * 4,
                h: text_size(p, self.node.label)?.1,
                ..b
            },
            _ => b,
        })
    }
}

// Match single-line ellipses, including the final line of a multiline
// label. Leave word wrapping into additional lines to the full engine.
pub(super) fn abbreviate<'a>(
    p: &Paper,
    text: &'a str,
    b: Box2,
) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    let (width, height) = text_size(p, text)?;
    if width <= b.w {
        return Some(Cow::Borrowed(text));
    }
    if b.h >= height + p.size + 2 {
        return None;
    }
    let last = label_lines(text).last()?;
    let suffix = " ...";
    let limit = b.w - p.measure(suffix)?.0;
    if p.measure(last)?.0 <= b.w {
        return None;
    }
    let (_, rest) = p.split_at_width(last, limit)?;
    let prefix = &text[..text.len() - rest.len()];
    Some(Cow::Owned(format!("{}{suffix}", prefix.trim_end())))
}

pub(super) fn caption(p: &mut Paper, b: Box2, text: &str) -> Option<()> {
    let (_, height) = text_size(p, text)?;
    if height > b.h {
        return None;
    }
    let mut y = b.y + (b.h - height + 1) / 2;
    for line in label_lines(text) {
        let h = p.measure(line)?.1;
        p.text(Box2 { y, h, ..b }, line)?;
        y += h + 2;
    }
    Some(())
}
