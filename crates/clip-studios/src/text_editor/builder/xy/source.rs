use super::*;

// The parser supplies the bracket payload, with point labels still attached.
// Split only at unquoted commas, then check every token against the model.
fn entries(s: &str, list: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut start = list.start;
    for (i, ch) in s[list.clone()].char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                let end = list.start + i;
                out.push(trimmed(s, start..end));
                start = end + 1;
            }
            _ => {}
        }
    }
    out.push(trimmed(s, start..list.end));
    out
}

fn number(s: &str, token: &Range<usize>, expected: f64) -> Result<Range<usize>, String> {
    let entry = &s[token.clone()];
    let digits = entry.split('"').next().unwrap_or_default().trim_end();
    if value(digits) != Some(expected) {
        return Err("Use ordinary numeric values between −10¹⁵ and 10¹⁵.".into());
    }
    Ok(token.start..token.start + digits.len())
}

impl Series {
    fn read(s: &str, typed: XyChartPlotModel, list: Range<usize>) -> Result<Self, String> {
        let line_start = s[..list.start].rfind('\n').map_or(0, |n| n + 1);
        let prefix = s[line_start..list.start].trim_start();
        let start = list.start - prefix.len();
        let first = keyword(typed.plot_type);
        let keyword = start..start + first.len();
        let end = s[..list.start].trim_end().len() - 1;
        if !prefix.starts_with(first) || keyword.end > end {
            return Err("Put each bar or line series on its own line.".into());
        }
        let caption = trimmed(s, keyword.end..end);
        let name = typed.title.unwrap_or_default();
        if s[caption.clone()].trim_matches('"') != name {
            return Err("Use a plain series title for graphical editing.".into());
        }
        let caption = if caption.is_empty() {
            keyword.end..keyword.end
        } else {
            caption
        };
        let line = drawing::entry_line(s, start..list.end).ok_or("Missing series declaration.")?;
        if s[list.end..line.end].trim() != "]" || s[line.clone()].trim_end().contains(['\n', '\r'])
        {
            return Err("Use a single line for each series.".into());
        }
        let entries = entries(s, list);
        if entries.len() != typed.values.len() || typed.values.is_empty() {
            return Err("Check the number of values in the series against the X axis.".into());
        }
        let numbers = entries
            .iter()
            .zip(&typed.values)
            .map(|(entry, &v)| number(s, entry, v))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            name,
            kind: typed.plot_type,
            line,
            keyword,
            caption,
            entries,
            numbers,
            values: typed.values,
            labels: typed.point_labels,
        })
    }
}

struct Categories {
    title: String,
    labels: Vec<String>,
    spans: Option<Vec<Range<usize>>>,
}

fn names(
    s: &str,
    axis: Axis,
    plots: &[XyChartPlotModel],
    lists: &mut Vec<Range<usize>>,
) -> Result<Categories, String> {
    match axis {
        Axis::Band { title, categories } => {
            let position = lists
                .iter()
                .position(|r| {
                    s[..r.start]
                        .rsplit('\n')
                        .next()
                        .is_some_and(|head| head.trim_start().starts_with("x-axis"))
                })
                .ok_or("Give the X axis a category list.")?;
            let labels = entries(s, lists.remove(position));
            if labels.len() != categories.len()
                || labels
                    .iter()
                    .zip(&categories)
                    .any(|(r, t)| s[r.clone()].trim_matches('"') != t)
            {
                return Err("Check the X axis category labels.".into());
            }
            Ok(Categories {
                title,
                labels: categories,
                spans: Some(labels),
            })
        }
        Axis::Linear { title, .. } => {
            let labels = plots[0]
                .data
                .iter()
                .map(|(x, _)| x.clone())
                .collect::<Vec<_>>();
            if plots.iter().any(|p| p.data.len() != labels.len()) {
                return Err("Numeric X axes need an equal number of values per series.".into());
            }
            Ok(Categories {
                title,
                labels,
                spans: None,
            })
        }
    }
}

fn orientation(s: &str, header: Range<usize>) -> Range<usize> {
    let rest = &s[header.end..];
    let suffix = rest.split('\n').next().unwrap_or_default();
    let first = suffix.split_whitespace().next().unwrap_or_default();
    let len = match first {
        "horizontal" | "vertical" => suffix.len() - suffix.trim_start().len() + first.len(),
        _ => 0,
    };
    header.end..header.end + len
}

fn payload_ranges(
    s: &str,
    payloads: impl Iterator<Item = Range<usize>>,
) -> (Vec<Range<usize>>, Option<Range<usize>>) {
    let mut lists = Vec::new();
    let mut y_range = None;
    for r in payloads {
        if s[..r.start].trim_end().ends_with('[') && s[r.end..].trim_start().starts_with(']') {
            lists.push(r);
        } else if !s[..r.start].ends_with('"')
            && s[r.clone()]
                .split_once("-->")
                .is_some_and(|(a, b)| value(a).zip(value(b)).is_some())
            && s[..r.start]
                .rsplit('\n')
                .next()
                .is_some_and(|t| t.trim_start().starts_with("y-axis"))
        {
            y_range = Some(r);
        }
    }
    (lists, y_range)
}

impl Chart {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "xychart")?;
        let Model::XyChart(model) = model else {
            return Err("Expected an XY chart.".into());
        };
        if !(1..=MAX_SERIES).contains(&model.plots.len()) {
            return Err("XY editing supports 1–16 series.".into());
        }
        let mut payloads = facts
            .expected_syntax
            .into_iter()
            .map(|item| item.span.start..item.span.end);
        let header = payloads.next().ok_or("Missing XY chart header.")?;
        let direction = orientation(s, header);
        let (mut lists, y_range) = payload_ranges(s, payloads);
        let Categories {
            title: category_title,
            labels: categories,
            spans: names,
        } = names(s, model.x_axis, &model.plots, &mut lists)?;
        if lists.len() != model.plots.len() || !(1..=MAX_POINTS).contains(&categories.len()) {
            return Err(
                "Use up to 256 categories and a bracketed list on each series line.".into(),
            );
        }
        let series = model
            .plots
            .into_iter()
            .zip(lists)
            .map(|(plot, list)| Series::read(s, plot, list))
            .collect::<Result<Vec<_>, _>>()?;
        let Axis::Linear {
            title: value_title,
            min,
            max,
        } = model.y_axis
        else {
            return Err("Use a numeric Y axis.".into());
        };
        let values: Vec<_> = series
            .iter()
            .flat_map(|row| row.values.iter().copied())
            .collect();
        let scale = match (y_range.as_ref(), min, max) {
            (Some(_), Some(lo), Some(hi)) => Extent::between(lo, hi),
            _ => Extent::for_bars(&values),
        }
        .ok_or("Use increasing limits on the Y axis.")?;
        let draft = Draft {
            min: min.unwrap_or_default().to_string(),
            max: max.unwrap_or_default().to_string(),
            ..Default::default()
        };
        let mut chart = Self {
            title: drawing::Title::read(s, model.title),
            category_title,
            value_title,
            horizontal: model.orientation == "horizontal",
            direction,
            y_range,
            scale,
            categories,
            names,
            series,
            selected: Cell::default(),
            drag: None,
            draft,
        };
        chart.select(0, 0);
        Ok(chart)
    }
}
