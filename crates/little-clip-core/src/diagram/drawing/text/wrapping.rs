//! Preserve the authored string. Only the displayed string gets soft breaks.
use super::*;

pub(super) fn validate(original: &str, display: &str) -> Result<(), Error> {
    for text in [original, display] {
        if text.contains('\0') || text.chars().count() > 4096 {
            return Err(invalid("Text must fit within 4096 characters."));
        }
    }
    if original == display {
        return Ok(());
    }
    // Imported drawings may also break a long word. A soft break can replace
    // spacing or add a newline, but must not drop a character or a hard break.
    let original = original.replace("\r\n", "\n").replace('\r', "\n");
    let mut rest = original.as_str();
    let mismatch = || invalid("The displayed and original text disagree. Check them in Source.");
    for (i, line) in display
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .enumerate()
    {
        if i != 0 {
            rest = rest
                .strip_prefix('\n')
                .unwrap_or_else(|| rest.trim_start_matches([' ', '\t']));
        }
        rest = rest.strip_prefix(line).ok_or_else(mismatch)?;
    }
    if !rest.is_empty() {
        return Err(mismatch());
    }
    Ok(())
}

struct Word<'a> {
    body: &'a str,
    gap: &'a str,
    ending: &'a str,
    width: f64,
    space: f64,
}

/// Ask the renderer for every token advance in one font shaping pass.
fn words<'a>(
    text: &'a str,
    measure: impl FnOnce(&[&str]) -> Result<Vec<f64>, String>,
) -> Result<Vec<Word<'a>>, Error> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (end, _) in unicode_linebreak::linebreaks(text) {
        let token = &text[start..end];
        let line = token.trim_end_matches(['\r', '\n']);
        let body = line.trim_end_matches([' ', '\t']);
        parts.push(Word {
            body,
            gap: &line[body.len()..],
            ending: &token[line.len()..],
            width: 0.,
            space: 0.,
        });
        start = end;
    }
    let runs: Vec<_> = parts
        .iter()
        .flat_map(|word| [word.body, word.gap])
        .collect();
    let widths = measure(&runs).map_err(invalid)?;
    if widths.len() != runs.len() || !widths.iter().all(|w| w.is_finite() && *w >= 0.) {
        return Err(invalid("Could not measure the label's line breaks."));
    }
    for (part, &[width, space]) in parts.iter_mut().zip(widths.as_chunks::<2>().0) {
        part.width = width;
        part.space = space;
    }
    Ok(parts)
}

fn arrange(words: &[Word<'_>], limit: f64, step: f64) -> (String, [f64; 2]) {
    let mut result = String::new();
    let mut width: f64 = 0.;
    let mut widest: f64 = 0.;
    let mut height = step;
    let mut gap = "";
    for word in words {
        if width > 0. && width + word.width > limit {
            result.push('\n');
            height += step;
            width = 0.;
        } else {
            result.push_str(gap);
        }
        result.push_str(word.body);
        gap = word.gap;
        width += word.width;
        widest = widest.max(width);
        width += word.space;
        if !word.ending.is_empty() {
            result.push_str(gap);
            result.push_str(word.ending);
            gap = "";
            height += step;
            width = 0.;
        }
    }
    result.push_str(gap);
    (result, [widest, height])
}

impl Scene {
    /// Plan soft breaks using the shape's local outline. The edit worker
    /// measures the complete result again before placing or fitting the label.
    pub fn wrap_label(
        &self,
        id: &str,
        text: &str,
        font: &TextStyle,
        measure: impl FnOnce(&[&str]) -> Result<Vec<f64>, String>,
    ) -> Result<String, Error> {
        let owner = self.label_shape(id)?;
        validate_font(font)?;
        validate(text, text)?;
        let words = words(text, measure)?;
        let b = owner.bounds;
        let step = font.size * font.line_height;
        let mut limit = b.width * LABEL_FILL;
        let mut best = (String::new(), (f64::INFINITY, f64::INFINITY));
        // Start with a full-width line. For a taller paragraph or a curved
        // outline, bracket the point at which width and height use equal
        // fractions of the available space. Prefer fewer lines at full size.
        let mut low = 0.;
        let mut high = words
            .iter()
            .map(|w| w.width + w.space)
            .sum::<f64>()
            .max(limit);
        for _ in 0..14 {
            let (display, size) = arrange(&words, limit, step);
            let radius = owner.label_radius(b, placement::center(b.center(), size), size);
            let score = (radius.max(LABEL_FILL), size[1]);
            if score < best.1 {
                best = (display, score);
            }
            if radius <= LABEL_FILL || high - low < 0.1 {
                break;
            }
            if size[0] / b.width > size[1] / b.height {
                high = limit;
            } else {
                low = limit;
            }
            limit = (low + high) / 2.;
        }
        validate(text, &best.0)?;
        Ok(best.0)
    }
}
