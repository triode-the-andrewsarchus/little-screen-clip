//! NwDiag network trunks and hosts. A host occupies its column all the
//! way to its last network, even though the box is drawn only once.
mod layout;
mod reader;

use super::*;
use std::fmt::Write;

const PITCH: i32 = 152;
const ROW: i32 = 144;
const FIRST_TRUNK: i32 = 104;

struct Network<'a> {
    label: &'a str,
    address: &'a str,
    fill: &'a str,
    members: Vec<usize>,
    hidden: bool,
    left: i32,
    right: i32,
    y: i32,
}

struct Host<'a> {
    node: Node<'a>,
    addresses: Vec<(usize, &'a str)>,
    group: Option<usize>,
    column: Option<usize>,
}

struct Diagram<'a> {
    hosts: Vec<Host<'a>>,
    nets: Vec<Network<'a>>,
    groups: Vec<Group<'a>>,
    size: i32,
    fill: &'a str,
    external: bool,
}

struct Group<'a> {
    fill: &'a str,
    area: Option<Box2>,
}

impl Host<'_> {
    fn paint(&self, paper: &mut Paper, area: Box2, nets: &[Network<'_>]) -> Option<()> {
        let first = self.addresses.first()?.0;
        for (i, &(network, address)) in self.addresses.iter().enumerate() {
            let y = nets[network].y;
            let gap = if nets[network].hidden { 0 } else { 4 };
            let (dx, top, bottom) = if i == 0 {
                (0, y + gap, area.y)
            } else {
                let offset = (self.addresses.len() as i32 - 2 * i as i32) * 8;
                (offset, area.y + area.h, y - gap)
            };
            let x = area.x + area.w / 2 + dx;
            let crossed = if i > 0 {
                &nets[first + 1..network]
            } else {
                &[]
            };
            connector(paper, x, top, bottom, crossed)?;
            if !address.is_empty() {
                let lines = address.split(',').map(str::trim).collect::<Vec<_>>();
                side_labels(paper, x + 12, bottom - 26, &lines, false)?;
            }
        }
        self.node.paint(paper, area)
    }
}

fn connector(
    paper: &mut Paper,
    x: i32,
    mut from: i32,
    to: i32,
    crossed: &[Network<'_>],
) -> Option<()> {
    for n in crossed {
        if !n.hidden && n.left < x && x < n.right {
            paper.line((x, from), (x, n.y - 8), "none")?;
            write!(
                paper.svg,
                r#"<path d="M{x} {}a8 8 0 0 1 0 16" stroke="black" fill="none"/>"#,
                n.y - 8
            )
            .ok()?;
            from = n.y + 8;
        }
    }
    paper.line((x, from), (x, to), "none")
}

fn side_labels(paper: &mut Paper, x: i32, center: i32, lines: &[&str], right: bool) -> Option<()> {
    let mut offsets = Vec::new();
    let mut height = 0;
    for &line in lines {
        let mut remaining = line;
        while !remaining.is_empty() {
            let (label, tail) = paper.prefix(remaining, 144)?;
            let (w, h) = paper.measure(label)?;
            if height + h > 40 {
                return None;
            }
            offsets.push((label, w, h, height));
            height += h + 2;
            remaining = tail;
        }
    }
    for (label, w, h, offset) in offsets {
        let y = center - (height - 2) / 2 + offset;
        paper.text(
            Box2 {
                x: if right { x - w } else { x },
                y,
                w,
                h,
            },
            label,
        )?;
    }
    Some(())
}

impl Network<'_> {
    fn paint(&self, paper: &mut Paper, external: bool) -> Option<()> {
        if self.hidden {
            return Some(());
        }
        let (l, r, t, b) = (self.left, self.right, self.y - 4, self.y + 4);
        let width = r - l;
        write!(paper.svg,r#"<rect x="{}" y="{}" width="{width}" height="8" rx="3" opacity=".25"/><path d="M{l} {t}H{r}a2 4 0 0 1 0 8H{l}a2 4 0 0 1 0 -8" fill="{}" stroke="black"/><path d="M{r} {b}a2 4 0 0 1 0 -8" stroke="black" fill="none"/>"#,l+3,t+5,self.fill).ok()?;
        if external {
            let center = (l + r) / 2;
            paper.line((center, self.y - 69), (center, t), "none")?;
        }
        side_labels(paper, l - 8, self.y, &[self.label, self.address], true)
    }
}

pub(super) fn draw(s: &str, doc: &Document) -> Option<String> {
    let mut diagram = Diagram::read(s, doc)?;
    let (width, height, areas) = diagram.layout()?;
    let mut paper = Paper::new(diagram.size)?;
    for group in &diagram.groups {
        paper.backdrop(group.area?, group.fill)?;
    }
    for (h, &area) in diagram.hosts.iter().zip(&areas) {
        h.node.shadow(&mut paper, area)?;
    }
    for (i, net) in diagram.nets.iter().enumerate() {
        net.paint(&mut paper, diagram.external && i == 0)?;
    }
    for (h, area) in diagram.hosts.iter().zip(areas) {
        h.paint(&mut paper, area, &diagram.nets)?;
    }
    paper.finish(width, height)
}
