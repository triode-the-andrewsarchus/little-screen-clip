//! Box native inline pictures alongside the surrounding node text.

use crate::canvas::Item;
use crate::scene::{Label, Point, Transform};
use crate::tex::{self, Token};
use crate::{keys, Error};

use super::{tikra_tokens, Engine};

pub(super) struct InlinePicture {
    origin: Point,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) depth: f64,
    drawing: Vec<Item>,
}

impl Engine {
    /// Replace each inline drawing with a box to reserve space during typesetting.
    pub(super) fn inline_pictures(
        &mut self,
        text: &str,
        fixed: bool,
    ) -> Result<(String, Vec<InlinePicture>), Error> {
        if !text.contains("\\tikz") && !text.contains("\\begin{tikzpicture}") {
            return Ok((text.to_owned(), Vec::new()));
        }
        let tokens = tikra_tokens(text);
        let mut rest = tokens.as_slice();
        let mut output = Vec::new();
        let mut pictures = Vec::new();
        while !rest.is_empty() {
            if let Some((end, baseline)) = picture_extent(rest) {
                let mut code = tikra_tokens("\\pgftransformreset");
                if fixed {
                    code.extend(tikra_tokens("\\ttfamily"));
                }
                code.extend_from_slice(&rest[..end]);
                let ((drawing, baseline), bounds) = self.run_unseen(code, |engine| {
                    engine.st.baseline = baseline;
                    let baseline = engine.picture_baseline();
                    (engine.canvas.items.clone(), baseline)
                })?;
                if let Some((lo, hi)) = bounds {
                    let marker = format!("\\tikrainline{{{}}}", pictures.len());
                    output.extend(tikra_tokens(&marker));
                    pictures.push(InlinePicture {
                        origin: lo,
                        width: hi.x - lo.x,
                        height: hi.y - lo.y,
                        depth: baseline - lo.y,
                        drawing,
                    });
                }
                rest = &rest[end..];
            } else {
                output.push(rest[0].clone());
                rest = &rest[1..];
            }
        }
        Ok((tex::tokens_to_text(&output), pictures))
    }
}

fn picture_extent(tokens: &[Token]) -> Option<(usize, Option<String>)> {
    let command = tokens.first()?;
    let body = if command.is_cs("tikz") {
        1
    } else if command.is_cs("begin") {
        environment_name(tokens)?
    } else {
        return None;
    };
    let first = skip_space(tokens, body);
    let (start, baseline) = if tokens.get(first).is_some_and(|token| token.is_char('[')) {
        let end = delimited(tokens, first, '[', ']')?;
        let baseline = keys::split_list(&tokens[first + 1..end - 1])
            .into_iter()
            .find(|key| key.key == "baseline")
            .map(|key| tex::tokens_to_text(&key.value.unwrap_or_default()));
        (skip_space(tokens, end), baseline)
    } else {
        (first, None)
    };
    let end = if command.is_cs("begin") {
        environment_end(tokens, start)?
    } else {
        command_end(tokens, start)?
    };
    Some((end, baseline))
}

fn environment_end(tokens: &[Token], mut offset: usize) -> Option<usize> {
    let mut depth = 1;
    loop {
        let token = tokens.get(offset)?;
        if let Some(end) = environment_name(&tokens[offset..]) {
            offset += end;
            if token.is_cs("end") {
                depth -= 1;
                if depth == 0 {
                    return Some(offset);
                }
            } else {
                depth += 1;
            }
        } else {
            offset += 1;
        }
    }
}

fn command_end(tokens: &[Token], start: usize) -> Option<usize> {
    if tokens.get(start)?.is_char('{') {
        return delimited(tokens, start, '{', '}');
    }
    let mut offset = start;
    loop {
        let token = tokens.get(offset)?;
        if token.is_char(';') {
            return Some(offset + 1);
        }
        offset = if token.is_char('{') {
            delimited(tokens, offset, '{', '}')?
        } else {
            offset + 1
        };
    }
}

fn skip_space(tokens: &[Token], at: usize) -> usize {
    at + tokens[at..].iter().take_while(|t| t.is_space()).count()
}

fn environment_name(tokens: &[Token]) -> Option<usize> {
    if !tokens
        .first()
        .is_some_and(|t| t.is_cs("begin") || t.is_cs("end"))
    {
        return None;
    }
    let start = skip_space(tokens, 1);
    if !tokens.get(start)?.is_char('{') {
        return None;
    }
    let end = delimited(tokens, start, '{', '}')?;
    (tex::tokens_to_string(&tokens[start + 1..end - 1]).trim() == "tikzpicture").then_some(end)
}

fn delimited(tokens: &[Token], at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(at) {
        if token.is_char(open) {
            depth += 1;
        } else if token.is_char(close) {
            depth -= 1;
            if depth == 0 {
                return Some(index + 1);
            }
        }
    }
    None
}

/// Return the measured picture items at the same positions as their text boxes.
pub(super) fn place_pictures(
    label: &mut Label,
    pictures: Vec<InlinePicture>,
    place: Transform,
    items: &mut Vec<Item>,
) {
    use mathra::layout::Item::Rule;
    let width = label.width();
    let mut pictures: Vec<_> = pictures.into_iter().map(Some).collect();
    for index in 0..label.lines.len() {
        let baseline = label.baseline(index);
        let line = &mut label.lines[index];
        let spare = width - line.width as f64 * label.scale;
        let offset = match label.align {
            'l' => 0.0,
            'r' => spare,
            _ => spare / 2.0,
        };
        line.items.retain(|item| {
            let Rule {
                x,
                y,
                color: Some(color),
                ..
            } = item
            else {
                return true;
            };
            let Some(marker) = color
                .strip_prefix("tikrainline")
                .and_then(|index| index.parse::<usize>().ok())
            else {
                return true;
            };
            let Some(picture) = pictures.get_mut(marker).and_then(Option::take) else {
                return true;
            };
            let x = offset + *x as f64 * label.scale - picture.origin.x;
            let y = baseline + *y as f64 * label.scale - picture.origin.y;
            items.push(Item::Transform {
                transform: place.compose(&Transform::translation(x, y)),
            });
            items.extend(picture.drawing);
            items.push(Item::End);
            false
        });
    }
}
