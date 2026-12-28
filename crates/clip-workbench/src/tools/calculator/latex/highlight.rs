//! Safe red-highlight injection for ambiguous, incomplete, or unsupported LaTeX spans.
use super::Diagnostic;
use std::ops::Range;

/// Wraps non-overlapping, structurally balanced diagnostic spans in `{\color{red}{...}}`.
pub fn highlight_latex(source: &str, diagnostics: &[Diagnostic]) -> String {
    if diagnostics.is_empty() || source.is_empty() {
        return source.to_owned();
    }
    let mut spans: Vec<Range<usize>> = diagnostics
        .iter()
        .filter_map(|d| clamp_valid_span(source, &d.span))
        .collect();
    if spans.is_empty() {
        return source.to_owned();
    }
    spans.sort_by_key(|r| (r.start, r.end));

    // Merge overlapping or directly adjacent highlight ranges.
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(spans.len());
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span.start <= last.end
        {
            last.end = last.end.max(span.end);
            continue;
        }
        merged.push(span);
    }

    let mut out = String::with_capacity(source.len() + merged.len() * 16);
    let mut cursor = 0usize;
    for span in merged {
        if span.start < cursor || span.end > source.len() || span.start >= span.end {
            continue;
        }
        let slice = &source[span.clone()];
        if is_safe_color_slice(source, &span, slice) {
            out.push_str(&source[cursor..span.start]);
            out.push_str(r"{\color{red}{");
            out.push_str(slice);
            out.push_str("}}");
            cursor = span.end;
        }
    }
    out.push_str(&source[cursor..]);
    out
}

fn clamp_valid_span(source: &str, span: &Range<usize>) -> Option<Range<usize>> {
    let start = span.start.min(source.len());
    let end = span.end.min(source.len());
    if start >= end || !source.is_char_boundary(start) || !source.is_char_boundary(end) {
        return None;
    }
    Some(start..end)
}

fn is_safe_color_slice(source: &str, span: &Range<usize>, slice: &str) -> bool {
    if slice.trim().is_empty() {
        return false;
    }
    // Never split right inside a \command identifier.
    if span.start > 0 && inside_command_name(source, span.start) {
        return false;
    }
    if span.end < source.len() && inside_command_name(source, span.end) {
        return false;
    }
    // If preceded immediately by ^ or _, wrapping with {\color{red}{...}} requires care;
    // avoid breaking script attachment by ensuring balanced braces, \left/\right, \begin/\end.
    has_balanced_delimiters(slice)
}

fn inside_command_name(source: &str, boundary: usize) -> bool {
    let bytes = source.as_bytes();
    if boundary >= bytes.len() || !bytes[boundary].is_ascii_alphabetic() {
        return false;
    }
    let mut i = boundary;
    while i > 0 && bytes[i - 1].is_ascii_alphabetic() {
        i -= 1;
    }
    i > 0 && bytes[i - 1] == b'\\'
}

fn has_balanced_delimiters(slice: &str) -> bool {
    let bytes = slice.as_bytes();
    let mut brace_depth = 0i32;
    let mut left_right_depth = 0i32;
    let mut env_depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 1;
            if i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                match &slice[start..i] {
                    "left" => left_right_depth += 1,
                    "right" => {
                        left_right_depth -= 1;
                        if left_right_depth < 0 {
                            return false;
                        }
                    }
                    "begin" => env_depth += 1,
                    "end" => {
                        env_depth -= 1;
                        if env_depth < 0 {
                            return false;
                        }
                    }
                    _ => {}
                }
            } else if i < bytes.len() && bytes[i] == b'\\' {
                return false;
            } else if i < bytes.len() {
                let c = slice[i..].chars().next().unwrap();
                i += c.len_utf8();
            } else {
                // An unescaped trailing '\' would escape the closing '}' of \color{red}{...}.
                return false;
            }
            continue;
        }
        match bytes[i] {
            b'{' => brace_depth += 1,
            b'}' => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return false;
                }
            }
            b'&' => return false,
            _ => {}
        }
        i += 1;
    }
    brace_depth == 0 && left_right_depth == 0 && env_depth == 0
}
