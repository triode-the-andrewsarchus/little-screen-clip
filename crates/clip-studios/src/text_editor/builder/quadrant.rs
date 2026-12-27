//! Mermaid quadrant charts. Renderer order can differ from statement order.
//! Tie a point to its own authored pair and keep any classes and local styles.
use super::*;
use canvas::{Pick, View};
use clip_diagrams::diagram::mermaid_source::{
    Model, families::quadrant_chart::QuadrantChartStyles,
};
use drawing::{Inspector, Surface};
use egui::Pos2;

mod panel;
mod plot;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Chart::read(s)?))
}

struct Point {
    name: String,
    label: Range<usize>,
    span: Range<usize>,
    pos: [f64; 2],
    coords: [Range<usize>; 2],
    style: Range<usize>,
    radius: f32,
    color: Option<String>,
}

#[derive(Default)]
struct Caption {
    text: String,
    range: Option<Range<usize>>,
}

struct Chart {
    title: String,
    headings: [Caption; 8],
    points: Vec<Point>,
    selected: Option<Pick>,
    rename: String,
    name: String,
    values: [String; 2],
    drag: Option<(usize, Pos2)>,
}

// The two endpoint captions of each axis are followed by the four quadrants,
// clockwise from the upper right in the file's numbering.
const CAPTIONS: [&str; 8] = [
    "Left",
    "Right",
    "Bottom",
    "Top",
    "Upper right",
    "Upper left",
    "Lower left",
    "Lower right",
];

fn trimmed(s: &str, span: Range<usize>) -> Range<usize> {
    let raw = &s[span.clone()];
    let at = span.end - raw.trim_start().len();
    at..at + raw.trim().len()
}

impl Point {
    fn read(s: &str, span: Range<usize>, label: Range<usize>, name: &str) -> Result<Self, String> {
        let error = "Use Source for point coordinates outside 0–1.";
        let tail = s.get(label.end..span.end).ok_or(error)?;
        let first = label.end + tail.find('[').ok_or(error)? + 1;
        let end = first + s[first..span.end].find(']').ok_or(error)?;
        let cut = first + s[first..end].find(',').ok_or(error)?;
        let coords = [trimmed(s, first..cut), trimmed(s, cut + 1..end)];
        let parse = |r: Range<usize>| number(&s[r]).ok_or_else(|| error.to_owned());
        let pos = [parse(coords[0].clone())?, parse(coords[1].clone())?];
        let attrs = &s[end + 1..span.end];
        let style = end + 1..end + 1 + attrs.split("%%").next().unwrap().trim_end().len();
        Ok(Self {
            name: name.into(),
            label,
            span,
            pos,
            coords,
            style,
            radius: 7.,
            color: None,
        })
    }
    fn apply_style(&mut self, style: &QuadrantChartStyles) {
        if let Some(color) = &style.color {
            self.color = Some(color.clone());
        }
        if let Some(radius) = style.radius {
            self.radius = (radius as f32).clamp(3., 22.)
        }
    }
    fn move_to(&self, s: &str, values: [f64; 2]) -> String {
        let changes = self
            .coords
            .iter()
            .zip(values)
            .enumerate()
            .filter(|(i, (_, v))| *v != self.pos[*i])
            .map(|(_, (span, v))| (span.clone(), v.to_string()))
            .collect();
        patches(s, changes)
    }
    fn property(&self, s: &str, key: &str, value: &str) -> String {
        let raw = &s[self.style.clone()];
        let mut at = self.style.start;
        for token in raw.split(',') {
            if let Some((name, _)) = token.split_once(':')
                && name.trim() == key
            {
                let range = trimmed(s, at + name.len() + 1..at + token.len());
                return replace(s, range, value);
            }
            at += token.len() + 1;
        }
        let at = self.style.end;
        let sep = if raw.trim().is_empty() { " " } else { ", " };
        replace(s, at..at, &format!("{sep}{key}: {value}"))
    }
}

fn number(v: &str) -> Option<f64> {
    v.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| (0.0..=1.0).contains(n))
}

impl Chart {
    fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "quadrantChart")?;
        let Model::QuadrantChart(mut data) = model else {
            return Err("Expected a quadrant chart.".into());
        };
        if data.points.len() > 256 {
            return Err("The quadrant canvas supports up to 256 points.".into());
        }
        let mut headings: [Caption; 8] = Default::default();
        let mut points = Vec::new();
        for fact in facts.symbols {
            let label = fact.selection.start..fact.selection.end;
            if s.get(label.clone()).is_none() {
                return Err("Invalid label position.".into());
            }
            if fact.detail.as_deref() == Some("quadrant chart point") {
                let mut pt = Point::read(s, fact.span.start..fact.span.end, label, &fact.name)?;
                let Some(index) = data
                    .points
                    .iter()
                    .position(|point| point.text == pt.name && [point.x, point.y] == pt.pos)
                else {
                    return Err("Use Source for compound point syntax.".into());
                };
                let model = data.points.swap_remove(index);
                if let Some(style) = model
                    .class_name
                    .as_ref()
                    .and_then(|id| data.classes.get(id))
                {
                    pt.apply_style(style)
                }
                pt.apply_style(&model.styles);
                points.push(pt);
            } else if let Some(i) = heading(s, &label, fact.detail.as_deref()) {
                headings[i] = Caption {
                    text: fact.name,
                    range: Some(label),
                };
            }
        }
        if !data.points.is_empty() {
            return Err("Some points have no source position.".into());
        }
        Ok(Self {
            title: data.title.unwrap_or_default(),
            headings,
            points,
            selected: None,
            rename: String::new(),
            name: String::new(),
            values: ["0.5".into(), "0.5".into()],
            drag: None,
        })
    }
    fn select(&mut self, pick: Option<Pick>) {
        self.selected = pick;
        self.rename = match pick {
            Some(Pick::Port(port)) => {
                let pt = &self.points[port.node];
                self.values = pt.pos.map(|n| n.to_string());
                pt.name.clone()
            }
            Some(Pick::Link(i)) => self.headings[i].text.clone(),
            None => String::new(),
        };
    }
    fn set_caption(&self, s: &str, i: usize) -> String {
        let label = self.rename.trim();
        if let Some(r) = self.headings[i].range.clone() {
            return replace(s, r, label);
        }
        let command = if i >= 4 {
            format!("quadrant-{} {label}", i - 3)
        } else {
            let axis = if i < 2 { "x-axis" } else { "y-axis" };
            let sibling = &self.headings[i ^ 1];
            if let Some(range) = &sibling.range {
                return replace(s, range.end..range.end, &format!(" --> {label}"));
            }
            if i.is_multiple_of(2) {
                format!("{axis} {label}")
            } else {
                format!("{axis} {} --> {label}", CAPTIONS[i - 1])
            }
        };
        insert(s, s.len(), &format!("    {command}"))
    }
    fn append(&self, s: &str, at: [f64; 2]) -> String {
        let label = if self.name.trim().is_empty() {
            format!("Point {}", self.points.len() + 1)
        } else {
            self.name.trim().to_owned()
        };
        insert(s, s.len(), &format!("    {label}: [{}, {}]", at[0], at[1]))
    }
}

fn heading(s: &str, label: &Range<usize>, detail: Option<&str>) -> Option<usize> {
    let prefix = s[..label.start].rsplit('\n').next()?.trim_start();
    let second = usize::from(prefix.contains("-->"));
    match detail? {
        "quadrant chart x-axis" => Some(second),
        "quadrant chart y-axis" => Some(2 + second),
        "quadrant chart quadrant" => {
            let n = prefix
                .split_whitespace()
                .next()?
                .rsplit('-')
                .next()?
                .parse::<usize>()
                .ok()?;
            (1..=4).contains(&n).then(|| n + 3)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PRIORITIES: &str =
        include_str!("../../../../../docs/examples/diagrams/priorities.mermaid");
    fn check(s: &str) -> Chart {
        let chart = Chart::read(s).unwrap_or_else(|e| panic!("{e}\n{s}"));
        super::super::tests::render(Format::Mermaid, s);
        chart
    }
    #[test]
    fn labels_axes_and_points_follow_source_order_and_keep_other_coordinates() {
        let mut chart = check(PRIORITIES);
        assert_eq!(chart.points[0].name, "Tasks");
        assert_eq!(chart.headings[0].text, "Low effort");
        assert_eq!(chart.headings[1].text, "High effort");
        assert_eq!(chart.headings[4].text, "Schedule");
        assert_eq!(chart.headings[7].text, "Revisit");
        let changed = chart.points[1].move_to(PRIORITIES, [0.70, 0.42]);
        assert_eq!(changed, PRIORITIES.replace("0.61", "0.42"));
        check(&changed);
        chart.rename = "Tomorrow".into();
        let label = chart.set_caption(PRIORITIES, 5);
        assert_eq!(label, PRIORITIES.replace("Start", "Tomorrow"));
        check(&label);
        chart.name = "Source view".into();
        let added = chart.append(PRIORITIES, [0.1, 0.35]);
        assert_eq!(check(&added).points[3].name, "Source view");
    }
    #[test]
    fn class_defaults_can_be_overridden_without_mutating_other_points() {
        let s = "quadrantChart\r\n    classDef quick color: #109060, radius: 10\r\n    Landing:::quick: [0.21,0.70]\r\n    \"Preview\": [0.9, 0.1] radius: 9, color: #f3a090\r\n";
        let chart = check(s);
        assert_eq!(chart.points[0].radius, 10.);
        let next = chart.points[0].property(s, "radius", "14");
        assert_eq!(next, s.replace("0.70]", "0.70] radius: 14"));
        assert_eq!(check(&next).points[0].radius, 14.);
        let color = chart.points[1].property(s, "color", "#aa00dd");
        assert_eq!(color, s.replace("#f3a090", "#aa00dd"));
        let pt = &chart.points[1];
        let renamed = replace(&color, pt.label.clone(), "Profile");
        assert_eq!(renamed, color.replace("Preview", "Profile"));
        check(&renamed);
    }
}
