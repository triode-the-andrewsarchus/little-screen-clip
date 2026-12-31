use super::*;
use std::fmt::Write;

impl Sequence<'_> {
    pub(super) fn arrow(&self, paper: &mut Paper, row: &Row<'_>, m: Message<'_>) -> Option<()> {
        let x = self.people[m.left()].center() + 8 + row.indent;
        let y = row.y;
        let color = m.color;
        let dash = if m.dashed { "4" } else { "none" };
        let dir = if m.to_right() { 1 } else { -1 };
        let (tip, base) = if m.a == m.b {
            let end = self.people[m.a].center() + self.fold(m.a);
            write!(paper.svg,r#"<path d="M{x} {y}H{end}v16H{x}" fill="none" stroke="{color}" stroke-dasharray="{dash}"/>"#).ok()?;
            (x, y + 16)
        } else {
            let right = self.people[m.right()].center() - 8;
            let (source, mut tip) = if dir > 0 { (x, right) } else { (right, x) };
            let mut dy = if m.diagonal { 30 } else { 0 };
            if m.failed {
                tip -= dir * self.spacing / 2;
                dy /= 2;
                let cross = tip + dir * 16;
                write!(
                    paper.svg,
                    r#"<path d="M{} {}l16 16m-16 0l16 -16" fill="none" stroke="{color}"/>"#,
                    cross - 8,
                    y + dy - 8
                )
                .ok()?;
            }
            write!(paper.svg,r#"<path d="M{source} {y}L{tip} {}" fill="none" stroke="{color}" stroke-dasharray="{dash}"/>"#,y+dy).ok()?;
            (tip, y + dy)
        };
        let (close, fill) = if m.open { ("", "none") } else { ("Z", color) };
        write!(
            paper.svg,
            r#"<path d="M{} {}L{tip} {base}L{} {}{close}" fill="{fill}" stroke="{color}"/>"#,
            tip - 8 * dir,
            base - 4,
            tip - 8 * dir,
            base + 4
        )
        .ok()
    }

    pub(super) fn labels(&self, paper: &mut Paper, row: &Row<'_>, m: Message<'_>) -> Option<()> {
        let l = self.people[m.left()].center();
        let r = self.people[m.right()].center();
        write!(
            paper.svg,
            r#"<g fill="{}" font-size="{}">"#,
            m.color, paper.size
        )
        .ok()?;
        let mut bottom = row.y - 4;
        for line in row.lines.iter().rev() {
            let (w, h) = paper.measure(line)?;
            let x = if m.a == m.b {
                l + row.indent + 12
            } else if m.to_right() {
                l + row.indent + 16
            } else {
                r - w - 12
            };
            paper.text(
                Box2 {
                    x,
                    y: bottom - h,
                    w,
                    h,
                },
                line,
            )?;
            bottom -= h + 2;
        }
        for (i, text) in m.notes.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let (w, h) = text_size(paper, text)?;
            let x = if i == 0 {
                l - w - 40
            } else if m.a == m.b {
                r + self.fold(m.a) + 16
            } else {
                r + 16
            };
            note(
                paper,
                Box2 {
                    x,
                    y: row.y - (h + 4) / 2,
                    w: w + 16,
                    h: h + 4,
                },
                text,
            )?;
        }
        paper.svg.push_str("</g>");
        Some(())
    }
}

fn note(paper: &mut Paper, area: Box2, text: &str) -> Option<()> {
    let Box2 { x, y, w, h } = area;
    let r = x + w;
    write!(paper.svg,r##"<rect x="{}" y="{}" width="{}" height="{h}" fill="black" opacity=".17"/><path d="M{x} {y}H{r}l8 8V{}H{x}ZM{r} {y}v8h8" fill="#ffb6c1" stroke="black"/>"##,x+3,y+5,w+8,y+h).ok()?;
    let mut top = y + 2;
    for line in label_lines(text) {
        let (w, h) = paper.measure(line)?;
        paper.text(
            Box2 {
                x: x + 8,
                y: top,
                w,
                h,
            },
            line,
        )?;
        top += h + 2;
    }
    Some(())
}
