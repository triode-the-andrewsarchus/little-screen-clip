//! Numeric SVG marks survive font outlining without embedding the source.
//! Coordinates are in the renderer's original view box, before SVG scaling.
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Statement(Range<usize>),
    Object {
        span: Range<usize>,
        center: [f32; 2],
        size: [f32; 2],
        order: usize,
    },
    Plane {
        zero: [f32; 2],
        width: f32,
    },
}

fn pair(fields: &mut std::str::Split<'_, char>) -> Option<[f32; 2]> {
    Some([fields.next()?.parse().ok()?, fields.next()?.parse().ok()?])
}

fn key(fields: &mut std::str::Split<'_, char>) -> Option<(Range<usize>, usize)> {
    let start = fields.next()?.parse().ok()?;
    let end = fields.next()?.parse().ok()?;
    let order = fields.next()?.parse().ok()?;
    Some((start..end, order))
}

impl Mark {
    pub fn read(id: &str) -> Option<Self> {
        let bare = id
            .strip_prefix(super::tikz::PREFIX)
            .or_else(|| id.strip_prefix(super::pikchr::PREFIX))
            .or_else(|| id.strip_prefix(super::lini::PREFIX))?;
        let mut fields = bare.split('_');
        let mark = match fields.next()? {
            "plane" => Self::Plane {
                zero: pair(&mut fields)?,
                width: fields.next()?.parse().ok()?,
            },
            "part" | "node" => Self::Statement(key(&mut fields)?.0),
            "object" => {
                let (span, order) = key(&mut fields)?;
                Self::Object {
                    span,
                    order,
                    center: pair(&mut fields)?,
                    size: pair(&mut fields)?,
                }
            }
            _ => return None,
        };
        fields.next().is_none().then_some(mark)
    }
}
