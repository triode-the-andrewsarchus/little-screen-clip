//! Worker-prepared page fields alongside the existing source minimap.
use super::stream::{Bom, LineEndings};
use little_clip_core::{markdown_metadata, palette::AppPalette};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static PYTHON_CODING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"coding[:=]\s*([-\w.]+)").expect("valid PEP 263 regex"));

#[derive(Clone)]
pub(in crate::file_manager) struct Summary {
    pub(super) fields: Vec<(String, String)>,
    format: &'static str,
    title: &'static str,
    error: Option<String>,
}

fn clip(value: &str) -> String {
    let mut text: String = value.trim().chars().filter(|c| !c.is_control()).collect();
    if text.chars().count() > 160 {
        text = text.chars().take(160).collect();
        text.push('…');
    }
    text
}

fn shell_interpreter(shebang: &str) -> Option<String> {
    let body = shebang.strip_prefix("#!")?.trim();
    let mut parts = body.split_whitespace();
    let first = parts.next()?;
    let cmd = first.rsplit('/').next().unwrap_or(first);
    let interp = if cmd == "env" {
        let mut chosen = None;
        for token in parts {
            if token == "-S" || token == "-i" || token.starts_with('-') || token.contains('=') {
                continue;
            }
            chosen = Some(token.rsplit('/').next().unwrap_or(token));
            break;
        }
        chosen?
    } else {
        cmd
    };
    let clean = clip(interp);
    (!clean.is_empty()).then_some(clean)
}

fn python_docstring(source: &str) -> Option<String> {
    let mut rest = source.strip_prefix('\u{feff}').unwrap_or(source);
    loop {
        let line_end = rest.find('\n').unwrap_or(rest.len());
        let line = &rest[..line_end];
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if line_end == rest.len() {
                return None;
            }
            rest = &rest[line_end + 1..];
            continue;
        }
        let body = trimmed
            .strip_prefix("r\"\"\"")
            .or_else(|| trimmed.strip_prefix("R\"\"\""))
            .or_else(|| trimmed.strip_prefix("u\"\"\""))
            .or_else(|| trimmed.strip_prefix("U\"\"\""))
            .or_else(|| trimmed.strip_prefix("\"\"\""))
            .map(|after| (after, "\"\"\""))
            .or_else(|| {
                trimmed
                    .strip_prefix("r'''")
                    .or_else(|| trimmed.strip_prefix("R'''"))
                    .or_else(|| trimmed.strip_prefix("u'''"))
                    .or_else(|| trimmed.strip_prefix("U'''"))
                    .or_else(|| trimmed.strip_prefix("'''"))
                    .map(|after| (after, "'''"))
            });
        let (after, quote) = body?;
        let offset = line.len() - after.len();
        let content = &rest[offset..];
        let inside = content
            .split_once(quote)
            .map_or(content, |(inner, _)| inner);
        let summary = inside
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())?;
        let clean = clip(summary);
        return (!clean.is_empty()).then_some(clean);
    }
}

impl Summary {
    pub(super) fn parse(source: &str) -> Option<Self> {
        let metadata = markdown_metadata::parse(source)?;
        let mut fields = Vec::new();
        if let Ok(Value::Object(values)) = &metadata.value {
            for name in [
                "title",
                "date",
                "draft",
                "tags",
                "categories",
                "publishDate",
                "lastmod",
                "weight",
            ] {
                if let Some((key, value)) = values
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                {
                    let mut text = match value {
                        Value::String(text) => text.clone(),
                        _ => value.to_string(),
                    };
                    if text.chars().count() > 160 {
                        text = text.chars().take(160).collect();
                        text.push('…');
                    }
                    fields.push((key.clone(), text));
                }
            }
            if fields.is_empty() {
                fields.extend(metadata.display_fields().into_iter().take(4));
            }
        }
        Some(Self {
            fields,
            format: metadata.format.name(),
            title: "front matter",
            error: metadata
                .value
                .err()
                .map(|error| error.chars().take(1024).collect()),
        })
    }

    pub(super) fn parse_python(source: &str) -> Option<Self> {
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let mut fields = Vec::new();
        let mut lines = text.lines();
        let first = lines.next();
        if let Some(line) = first
            && line.starts_with("#!")
        {
            fields.push(("shebang".into(), clip(line)));
        }
        for line in first.into_iter().chain(lines.next()) {
            let trimmed = line.trim_start();
            if trimmed.starts_with('#')
                && let Some(caps) = PYTHON_CODING.captures(trimmed)
                && let Some(encoding) = caps.get(1)
            {
                fields.push(("encoding".into(), clip(encoding.as_str())));
                break;
            }
        }
        if let Some(doc) = python_docstring(text) {
            fields.push(("doc".into(), doc));
        }
        (!fields.is_empty()).then_some(Self {
            fields,
            format: "Python",
            title: "header",
            error: None,
        })
    }

    pub(super) fn parse_shell(source: &str) -> Option<Self> {
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let first = text.lines().next()?;
        if !first.starts_with("#!") {
            return None;
        }
        let mut fields = vec![("shebang".into(), clip(first))];
        if let Some(interp) = shell_interpreter(first) {
            fields.push(("interpreter".into(), interp));
        }
        Some(Self {
            fields,
            format: "Shell",
            title: "header",
            error: None,
        })
    }

    pub(super) fn parse_text_info(bom: Option<Bom>, endings: LineEndings) -> Option<Self> {
        let unusual = matches!(
            endings,
            LineEndings::Crlf | LineEndings::Cr | LineEndings::Mixed
        );
        if bom.is_none() && !unusual {
            return None;
        }
        let mut fields = Vec::new();
        if let Some(bom) = bom {
            fields.push(("BOM".into(), bom.label().into()));
        }
        if endings != LineEndings::None {
            fields.push(("line endings".into(), endings.label().into()));
        }
        Some(Self {
            fields,
            format: "Text",
            title: "encoding",
            error: None,
        })
    }

    /// Paints within the row's original height and returns its remaining source area.
    pub(in crate::file_manager) fn show(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: egui::Id,
        palette: &AppPalette,
    ) -> egui::Rect {
        if rect.width() < 360.0
            || rect.height() < 36.0
            || self.fields.is_empty() && self.error.is_none()
        {
            return rect;
        }
        let width = (rect.width() * 0.36).clamp(160.0, 380.0);
        let panel = egui::Rect::from_min_size(rect.min, egui::vec2(width, rect.height()));
        let painter = ui.painter_at(panel.intersect(ui.clip_rect()));
        let color = crate::hex_to_c32(&palette.colors.text_primary);
        let rows = if let Some(error) = &self.error {
            vec![
                (
                    format!("{} {}", self.format, self.title),
                    ui.visuals().error_fg_color,
                ),
                (error.clone(), color),
            ]
        } else if self.fields.is_empty() {
            vec![(format!("{} {}", self.format, self.title), color)]
        } else {
            self.fields
                .iter()
                .map(|(key, value)| {
                    let text = if key.eq_ignore_ascii_case("title") {
                        value.clone()
                    } else {
                        format!("{key}: {value}")
                    };
                    (text, color)
                })
                .collect()
        };
        for (index, (text, color)) in rows.into_iter().enumerate() {
            let top = panel.top() + 3.0 + index as f32 * 16.0;
            if top + 13.0 > panel.bottom() {
                break;
            }
            let mut job = egui::text::LayoutJob::simple_singleline(
                text,
                egui::FontId::proportional(13.0),
                color,
            );
            job.wrap.max_width = panel.width() - 12.0;
            job.wrap.max_rows = 1;
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(panel.left() + 5.0, top), galley, color);
        }
        painter.line_segment(
            [panel.right_top(), panel.right_bottom()],
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        ui.interact(panel, id, egui::Sense::hover())
            .on_hover_ui(|ui| {
                ui.label(format!("{} {}", self.format, self.title));
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                for (key, value) in &self.fields {
                    ui.label(format!("{key}: {value}"));
                }
            });
        egui::Rect::from_min_max(panel.right_top() + egui::vec2(8.0, 0.0), rect.max)
    }
}
