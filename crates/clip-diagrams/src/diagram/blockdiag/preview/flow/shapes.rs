//! Shape coordinates use the reference engine's eight-pixel unit. All
//! geometry comes from the sheet, never from a user-provided SVG path.
use super::*;
use std::fmt::Write;

impl Block<'_> {
    pub(super) fn shape(&self, p: &mut Paper, b: Box2, fill: &str, line: &str) -> Option<()> {
        let Box2 { x, y, w, h } = b;
        let (r, bottom, cx, cy) = (b.right(), b.bottom(), b.cx(), b.cy());
        let d = match self.kind {
            Kind::Group => return None,
            Kind::Text | Kind::Hidden => return Some(()),
            Kind::Box | Kind::Square => return p.rect(b, fill, line),
            Kind::Ellipse | Kind::Circle => return p.ellipse(b, fill, line),
            Kind::Rounded | Kind::Terminator => {
                let (rx, ry) = if self.kind == Kind::Rounded {
                    (8, 8)
                } else {
                    (16, h / 2)
                };
                return write!(p.svg,r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" ry="{ry}" fill="{fill}" stroke="{line}"/>"#).ok();
            }
            Kind::Diamond | Kind::Mini => format!("M{cx} {y}L{r} {cy}L{cx} {bottom}L{x} {cy}Z"),
            Kind::Dots => return self.dots(p, b, line),
            Kind::Begin | Kind::End => return self.point(p, b, fill, line),
            Kind::Actor => return self.actor(p, b, fill, line),
            Kind::Mail => {
                p.rect(b, fill, line)?;
                format!("M{x} {y}L{cx} {}L{r} {y}", y + 16)
            }
            Kind::Note => format!(
                "M{x} {y}H{}l16 16V{bottom}H{x}ZM{} {y}v16h16",
                r - 16,
                r - 16
            ),
            Kind::Cloud => cloud(b)?,
            _ => flowchart(self.kind, b)?,
        };
        write!(p.svg, r#"<path d="{d}" fill="{fill}" stroke="{line}"/>"#).ok()
    }

    fn point(&self, p: &mut Paper, b: Box2, fill: &str, line: &str) -> Option<()> {
        let ink = if fill == "white" { line } else { fill };
        if self.kind == Kind::End {
            p.ellipse(b, "white", line)?;
            p.ellipse(b.square(4), ink, line)
        } else {
            p.ellipse(b, ink, line)
        }
    }

    fn dots(&self, p: &mut Paper, b: Box2, line: &str) -> Option<()> {
        for i in -1..=1 {
            let (x, y) = if self.portrait {
                (b.cx() as f32 + (i * b.w) as f32 / 3., b.cy())
            } else {
                (b.cx() as f32, b.cy() + i * b.h / 2)
            };
            write!(
                p.svg,
                r#"<circle cx="{x}" cy="{y}" r="4" fill="{line}" stroke="{line}"/>"#
            )
            .ok()?;
        }
        Some(())
    }

    fn actor(&self, p: &mut Paper, b: Box2, fill: &str, line: &str) -> Option<()> {
        let r = self.actor_radius(p)?;
        let (cx, cy) = (b.cx(), b.cy());
        let scale = r as f32 / 3.;
        write!(p.svg,r#"<g transform="translate({cx} {cy}) scale({scale})" fill="{fill}" stroke="{line}"><path d="M2 -6v3h10v3H2v3l8 9H6l-6 -6l-6 6h-4l8 -9V0h-10v-3h10v-3Z"/><circle cx="0" cy="-9" r="4"/></g>"#).ok()
    }

    pub(super) fn actor_radius(&self, p: &Paper) -> Option<i32> {
        let r = self
            .area
            .w
            .min(self.area.h - text_size(p, self.node.label)?.1)
            / 8;
        (r >= 2).then_some(r)
    }
}

fn flowchart(kind: Kind, b: Box2) -> Option<String> {
    let Box2 { x, y, w, h } = b;
    let (r, bottom) = (b.right(), b.bottom());
    let (dx, dy) = (w / 4, h / 4);
    Some(match kind {
        Kind::Input if w > 48 => format!("M{} {y}H{r}L{} {bottom}H{x}Z", x + 24, r - 24),
        Kind::LoopIn => format!(
            "M{} {y}H{}L{r} {}V{bottom}H{x}V{}Z",
            x + dx,
            r - dx,
            y + dy,
            y + dy
        ),
        Kind::LoopOut => format!(
            "M{x} {y}H{r}V{}L{} {bottom}H{}L{x} {}Z",
            bottom - dy,
            r - dx,
            x + dx,
            bottom - dy
        ),
        Kind::Database => {
            let top = y + 8;
            let rx = w / 2;
            format!(
                "M{x} {top}a{rx} 8 0 0 1 {w} 0V{}a{rx} 8 0 0 1 -{w} 0ZM{r} {top}a{rx} 8 0 0 1 -{w} 0",
                bottom - 8
            )
        }
        _ => return None,
    })
}

fn cloud(b: Box2) -> Option<String> {
    let (dx, dy) = (b.w / 12, b.h / 5);
    let mut d = format!("M{} {}", b.x + 2 * dx, b.y + 2 * dy);
    let base = dy * 5 / 2;
    for (x, y, r) in [
        (4, 1, dy),
        (9, 1, dy * 3 / 4),
        (11, 2, dy),
        (11, 4, dy),
        (8, 4, base),
        (5, 4, base),
        (2, 4, base),
        (2, 2, dy),
    ] {
        write!(d, "A{} {r} 0 0 1 {} {}", dx * 2, b.x + x * dx, b.y + y * dy).ok()?;
    }
    Some(d)
}
