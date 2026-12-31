//! Connect the actual node outlines. Use the unpadded grid cells for
//! bends, so a small node in a wide column cannot move a shared channel.
use super::*;
use std::fmt::Write;

type Point = (i32, i32);

struct Route {
    from: Box2,
    to: Box2,
    start: Box2,
    end: Box2,
    gx: i32,
    gy: i32,
    portrait: bool,
    flowchart: bool,
    skip: bool,
}

impl Flow<'_> {
    pub(super) fn draw_edges(&self, p: &mut Paper) -> Option<()> {
        let mut labels = Vec::new();
        for e in self.edges.iter().filter(|e| !e.hidden) {
            let route = self.route(e);
            let mut points = route.points();
            points.dedup();
            e.stroke(p, &mut points)?;
            if !e.label.is_empty() {
                labels.push((route.label_box(), e.label));
            }
        }
        for (area, text) in labels {
            let text = paint::abbreviate(p, text, area)?;
            let (w, h) = text_size(p, &text)?;
            if w > area.w || h > area.h {
                return None;
            }
            let bg = Box2 {
                x: area.cx() - w / 2 - 8,
                y: area.cy() - h / 2 - 2,
                w: w + 16,
                h: h + 4,
            };
            p.rect(bg, "white", "black")?;
            paint::caption(p, bg, &text)?;
        }
        Some(())
    }

    fn route(&self, e: &Edge<'_>) -> Route {
        let a = &self.blocks[e.a];
        let b = &self.blocks[e.b];
        let portrait = self.blocks[a.parent].portrait;
        let mut path = Route {
            from: a.cell,
            to: b.cell,
            start: a.outline_box(),
            end: b.outline_box(),
            gx: self.settings.gap_x,
            gy: self.settings.gap_y,
            portrait,
            flowchart: self.settings.flowchart,
            skip: false,
        };
        path.skip = self
            .blocks
            .iter()
            .any(|n| n.kind != Kind::Group && path.obstructed(n.cell));
        path
    }
}

impl Route {
    fn obstructed(&self, other: Box2) -> bool {
        let (a, b) = (self.from, self.to);
        let (x, y) = (other.x, other.y);
        if self.portrait && b.y > a.y {
            return x == b.x && (a.y + 1..b.y).contains(&y)
                || self.flowchart && y == a.y && (a.x + 1..=b.x).contains(&x);
        }
        if b.x > a.x {
            return (a.x + 1..b.x).contains(&x) && y == a.y.max(b.y)
                || self.flowchart && x == a.x && (a.y + 1..=b.y).contains(&y);
        }
        x == a.x && (a.y.min(b.y) + 1..a.y.max(b.y)).contains(&y)
    }

    fn points(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        if self.flowchart && b.x > a.x && b.y > a.y {
            return self.decision();
        }
        if self.portrait && (b.y > a.y || b.x >= a.x && (b.y != a.y || b.x == a.x || self.skip)) {
            return self.portrait_path();
        }
        if b.x > a.x {
            return self.forward();
        }
        if a.x == b.x && a.y != b.y && !self.skip {
            if b.y > a.y {
                return vec![(a.cx(), self.start.bottom()), (b.cx(), self.end.y)];
            }
            return vec![(a.cx(), self.start.y), (b.cx(), self.end.bottom())];
        }
        self.return_path()
    }

    fn forward(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        let left = a.right() + self.gx / 2;
        let right = b.x - self.gx / 4;
        let mut v = vec![(self.start.right(), a.cy())];
        if self.skip {
            let mid = if b.y > a.y {
                b.y - self.gy / 2
            } else {
                b.bottom() + self.gy / 2
            };
            v.extend([(left, a.cy()), (left, mid), (right, mid), (right, b.cy())]);
        } else if b.y != a.y {
            let x = if a.y < b.y { left } else { right };
            v.extend([(x, a.cy()), (x, b.cy())]);
        }
        v.push((self.end.x, b.cy()));
        v
    }

    fn portrait_path(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        let mut v = vec![(a.cx(), self.start.bottom())];
        let top = a.bottom() + self.gy / 2;
        let bot = b.y - self.gy / 2;
        if b.y <= a.y || self.skip {
            let (x, y) = if b.y <= a.y {
                (b.right() + self.gx / 4, bot + self.gy / 8)
            } else if b.x > a.x {
                (b.x - self.gx / 2, bot)
            } else {
                (b.right() + self.gx / 2, bot)
            };
            v.extend([(a.cx(), top), (x, top), (x, y), (b.cx(), y)]);
        } else if a.x != b.x {
            let y = if b.x > a.x { top } else { bot };
            v.extend([(a.cx(), y), (b.cx(), y)]);
        }
        v.push((b.cx(), self.end.y));
        v
    }

    fn return_path(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        let upper = b.y - self.gy / 2;
        if b.y > a.y && !self.skip {
            return vec![
                (a.cx(), self.start.bottom()),
                (a.cx(), upper),
                (b.cx(), upper),
                (b.cx(), self.end.y),
            ];
        }
        let x = a.right() + if b.y > a.y { self.gx / 2 } else { self.gx / 4 };
        let (y, end_y) = if a.x == b.x && b.y < a.y {
            (b.bottom() + self.gy / 2, self.end.bottom())
        } else if b.y > a.y && b.x < a.x {
            (upper, self.end.y)
        } else {
            (upper + self.gy / 8, self.end.y)
        };
        vec![
            (self.start.right(), a.cy()),
            (x, a.cy()),
            (x, y),
            (b.cx(), y),
            (b.cx(), end_y),
        ]
    }

    fn decision(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        if self.portrait {
            let mut v = vec![(self.start.right(), a.cy())];
            if self.skip {
                let x = a.right() + self.gx * 3 / 4;
                let y = b.y - self.gy / 2;
                v.extend([(x, a.cy()), (x, y), (b.cx(), y)]);
            } else {
                v.push((b.cx(), a.cy()));
            }
            v.push((b.cx(), self.end.y));
            v
        } else {
            let mut v = vec![(a.cx(), self.start.bottom())];
            if self.skip {
                let x = b.x - self.gx / 4;
                let y = a.bottom() + self.gy / 2;
                v.extend([(a.cx(), y), (x, y), (x, b.cy())]);
            } else {
                v.push((a.cx(), b.cy()));
            }
            v.push((self.end.x, b.cy()));
            v
        }
    }

    fn label_box(&self) -> Box2 {
        let (a, b) = (self.from, self.to);
        let gx = self.gx;
        let gy = self.gy;
        let box_ = if b.x > a.x && b.y == a.y && self.skip {
            Box2 {
                x: a.right() + gx,
                y: a.bottom(),
                w: b.x - a.right() - 2 * gx,
                h: gy / 2,
            }
        } else if self.portrait && b.y > a.y {
            if b.x < a.x {
                Box2 {
                    x: a.x,
                    y: a.bottom(),
                    w: a.w / 2,
                    h: gy / 2,
                }
            } else {
                Box2 {
                    x: if b.x == a.x { b.cx() + gx / 4 } else { b.x },
                    y: b.y - gy / 2,
                    w: b.w / 2,
                    h: gy / 2,
                }
            }
        } else if b.x > a.x && b.y < a.y {
            Box2 {
                x: b.x - gx,
                y: a.y - a.h / 2,
                w: gx,
                h: a.h / 2,
            }
        } else if b.x > a.x {
            Box2 {
                x: a.right(),
                y: b.y - gy / 8,
                w: if b.y == a.y { b.x - a.right() } else { gx },
                h: b.h / 2,
            }
        } else if b.y < a.y {
            Box2 {
                x: a.right() - gx / 4,
                y: a.y - gy / 2,
                w: gx,
                h: gy / 2,
            }
        } else {
            Box2 {
                x: b.cx() + gx / 4,
                y: b.y - gy,
                w: b.w / 2,
                h: gy / 2,
            }
        };
        box_.grow(-gx / 8, 0)
    }
}

impl Edge<'_> {
    fn stroke(&self, p: &mut Paper, v: &mut [Point]) -> Option<()> {
        let end = v.len().checked_sub(1)?;
        if end == 0 {
            return None;
        }
        if self.heads.0 {
            v[0] = self.arrow(p, v[0], v[1])?;
        }
        if self.heads.1 {
            v[end] = self.arrow(p, v[end], v[end - 1])?;
        }
        let width = if self.thick { 3 } else { 1 };
        let dash = match (self.thick, self.dash) {
            (true, "4") => "12",
            (true, "2") => "6",
            _ => self.dash,
        };
        write!(
            p.svg,
            r#"<path fill="none" stroke="{}" stroke-width="{width}" stroke-dasharray="{dash}" d=""#,
            self.color
        )
        .ok()?;
        for (i, &(x, y)) in v.iter().enumerate() {
            let cmd = if i == 0 { 'M' } else { 'L' };
            write!(p.svg, "{cmd}{x} {y}").ok()?;
        }
        p.svg.push_str("\"/>");
        Some(())
    }

    fn arrow(&self, p: &mut Paper, (x, y): Point, (next_x, next_y): Point) -> Option<Point> {
        let dx = (next_x - x).signum();
        let dy = (next_y - y).signum();
        if dx.abs() + dy.abs() != 1 {
            return None;
        }
        let (bx, by) = (x + 8 * dx, y + 8 * dy);
        let fill = if matches!(self.tip, Tip::Aggregation | Tip::Generalization) {
            "white"
        } else {
            self.color
        };
        let (tip, base, half) = if self.tip == Tip::Many {
            (8, 1, 8)
        } else {
            (1, 8, 4)
        };
        let mut vertices = vec![(tip, 0), (base, half)];
        if matches!(self.tip, Tip::Aggregation | Tip::Composition) {
            vertices.push((16, 0));
        }
        vertices.push((base, -half));
        write!(p.svg, r#"<path fill="{fill}" stroke="{}" d="M"#, self.color).ok()?;
        for (u, v) in vertices {
            write!(p.svg, "{} {} ", x + dx * u + dy * v, y + dy * u + dx * v).ok()?;
        }
        p.svg.push_str("Z\"/>");
        Some((bx, by))
    }
}
