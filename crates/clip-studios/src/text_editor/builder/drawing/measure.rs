//! Edit literal coordinates in their original units, preserving spacing.
use super::*;

#[derive(Clone, Debug)]
pub(crate) struct Dimension {
    pub value: f32,
    number: Range<usize>,
    unit: f32,
}
impl Dimension {
    pub fn read(s: &str, range: Range<usize>, units: fn(&str) -> Option<f32>) -> Option<Self> {
        let whole = s.get(range.clone())?;
        let text = whole.trim();
        let start = range.start + (whole.len() - whole.trim_start().len());
        let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = units(&text[digits.len()..])?;
        let digits = digits.trim_end();
        let value = digits.parse::<f32>().ok()? * unit;
        (value.abs() <= 1000.).then_some(Self {
            value,
            number: start..start + digits.len(),
            unit,
        })
    }

    pub fn change(&self, next: f32) -> Option<(Range<usize>, String)> {
        ((next - self.value).abs() > 0.00001)
            .then(|| (self.number.clone(), plane::decimal(next / self.unit)))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Point {
    x: Dimension,
    y: Dimension,
}
impl Point {
    pub fn read(s: &str, range: Range<usize>, units: fn(&str) -> Option<f32>) -> Option<Self> {
        let comma = s[range.clone()].find(',')? + range.start;
        Some(Self {
            x: Dimension::read(s, range.start..comma, units)?,
            y: Dimension::read(s, comma + 1..range.end, units)?,
        })
    }
    pub fn value(&self) -> Vec2 {
        vec2(self.x.value, self.y.value)
    }
    pub fn changes(&self, next: Vec2, edits: &mut Vec<(Range<usize>, String)>) {
        for (dim, v) in [(&self.x, next.x), (&self.y, next.y)] {
            edits.extend(dim.change(v));
        }
    }
}
