use super::{
    BINS, Bin, COLORS, COLUMNS, Document, EXCERPT_COLUMNS, EXCERPT_LINES, ExcerptLine,
    stream::{self, Lines},
};
use crate::{
    file_source::FileSource,
    text_preview::{SYNTAX_SET, THEME_SET},
};
use std::{
    io::{BufReader, Seek, SeekFrom},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
use syntect::{easy::HighlightLines, highlighting::Color};
use unicode_width::UnicodeWidthChar;

pub(in crate::file_manager) use little_clip_core::text_format::{is_typescript_source, known_text};

pub(in crate::file_manager) fn load(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<Arc<Document>, String> {
    let source = FileSource::capture(path)?;
    let (mut file, _) =
        crate::file_source::ReadCheck::default().open(path, Some(&source), cancelled)?;
    let bytes = file.metadata().map_err(|e| e.to_string())?.len();
    if bytes > 256 * 1024 * 1024 {
        return Err("Structural preview limited to 256 MiB; open to inspect".into());
    }
    let shape = stream::scan(&mut file, cancelled).map_err(|e| e.to_string())?;
    if shape.lossy && !known_text(path) {
        return Err("Unrecognized non-UTF-8 file".into());
    }
    let neutral =
        bytes > 16 * 1024 * 1024 || shape.lines > 250_000 || shape.longest > stream::LINE_LIMIT;
    let (mut document, syntax, markdown) = prepare(path, source.clone(), &shape, neutral);
    if bytes <= 2_097_152
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        document.workflow =
            clip_file_formats::workflow::Graph::read(&mut file, false, cancelled).map(Arc::new);
    }
    document.diagram = super::super::diagram_strip::Document::read(
        path,
        &mut file,
        bytes,
        cancelled,
        &source,
        shape.lossy,
        &mut document.note,
    )?;
    document.markdown = (markdown && document.diagram.is_none()).then(|| source.clone());
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    summarize(&mut document, file, syntax, neutral, cancelled)?;
    source.check()?;
    Ok(Arc::new(document))
}

fn select_syntax(
    path: &Path,
    filename: &str,
    extension: &str,
    detected: &str,
    explicit_plain_ext: bool,
    prefix: &str,
) -> &'static syntect::parsing::SyntaxReference {
    if path.extension().is_none()
        && let Some(syntax) = SYNTAX_SET.find_syntax_by_extension(filename)
    {
        return syntax;
    }
    if detected != "txt" || explicit_plain_ext {
        return crate::text_preview::find_syntax(detected);
    }
    SYNTAX_SET
        .find_syntax_by_extension(extension)
        .or_else(|| {
            SYNTAX_SET.find_syntax_by_first_line(
                prefix
                    .trim_start_matches('\u{feff}')
                    .lines()
                    .next()
                    .unwrap_or_default(),
            )
        })
        .unwrap_or_else(|| crate::text_preview::find_syntax(detected))
}

fn prepare(
    path: &Path,
    source: FileSource,
    shape: &stream::Shape,
    neutral: bool,
) -> (Document, &'static syntect::parsing::SyntaxReference, bool) {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or(filename.trim_start_matches('.'))
        .to_ascii_lowercase();
    let prefix = &shape.prefix[..shape
        .prefix
        .floor_char_boundary(shape.prefix.len().min(8192))];
    let detected = little_clip_core::syntax::detect_language(prefix, Some(&extension));
    let explicit_plain_ext = matches!(extension.as_str(), "txt" | "text" | "log");
    let syntax = select_syntax(
        path,
        filename,
        &extension,
        detected,
        explicit_plain_ext,
        &shape.prefix,
    );
    let bins = shape.lines.clamp(1, BINS as u64) as usize;
    let markdown = little_clip_core::syntax::map_extension_to_language(&extension) == Some("md")
        && little_clip_core::diagram::Format::from_source_extension(&extension, prefix).is_none();
    let document = Document {
        lines: shape.lines,
        language: if syntax.name == "Configuration"
            || (detected != "txt" && syntax.name != "Plain Text")
        {
            let language = little_clip_core::syntax::language_display_name(detected);
            if language == "Text" {
                syntax.name.clone()
            } else {
                language.into()
            }
        } else if syntax.name == "Plain Text" {
            "Text".into()
        } else {
            syntax.name.clone()
        },
        badge: if extension.len() <= 5
            && (detected != "txt"
                || (!explicit_plain_ext
                    && SYNTAX_SET.find_syntax_by_extension(&extension).is_some()))
        {
            extension.to_uppercase()
        } else {
            detected.to_uppercase()
        },
        note: match (neutral, shape.lossy) {
            (true, true) => "Monochrome overview · lossy UTF-8".into(),
            (true, false) => "Monochrome overview (large file or long lines)".into(),
            (false, true) => "Lossy UTF-8 preview".into(),
            _ => String::new(),
        },
        workflow: None,
        diagram: None,
        license: (!shape.lossy && shape.prefix.len() as u64 == source.observed_size())
            .then(|| clip_file_formats::license::recognize(path, &shape.prefix))
            .flatten(),
        markdown: None,
        source,
        metadata: markdown
            .then(|| super::metadata::Summary::parse(&shape.prefix))
            .flatten(),
        columns: COLUMNS,
        bins: (0..bins)
            .map(|_| Bin {
                start: 0,
                end: 0,
                bytes: 0..0,
                last_line: String::new(),
                cells: vec![[0; COLORS.len()]; COLUMNS],
                excerpt: Vec::new(),
            })
            .collect(),
    };
    (document, syntax, markdown)
}

fn summarize(
    document: &mut Document,
    file: std::fs::File,
    syntax: &'static syntect::parsing::SyntaxReference,
    neutral: bool,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let bins = document.bins.len();
    let mut highlighter = HighlightLines::new(syntax, &THEME_SET.themes["base16-eighties.dark"]);
    let mut reader = Lines::new(BufReader::with_capacity(64 * 1024, file));
    let mut number = 0;
    let mut line_offset = 0;
    while let Some(line) = reader.next(cancelled).map_err(|e| e.to_string())? {
        if number >= document.lines {
            return Err("Source changed while reading".into());
        }
        let bin = &mut document.bins[(number * bins as u64 / document.lines.max(1)) as usize];
        if bin.end == 0 {
            bin.start = number;
            bin.bytes.start = line_offset;
        }
        bin.end = number + 1;
        bin.bytes.end = reader.offset;
        line_offset = reader.offset;
        let expanded = expand_tabs(&line);
        let tokens = if neutral {
            vec![(COLORS[0], expanded.as_str())]
        } else {
            highlighter
                .highlight_line(&expanded, &SYNTAX_SET)
                .map_err(|error| error.to_string())?
                .into_iter()
                .map(|(style, text)| (style.foreground, text))
                .collect()
        };
        let keep_excerpt = bin.excerpt.len() < EXCERPT_LINES;
        let excerpt = add_line(bin, &tokens, number + 1, keep_excerpt);
        if keep_excerpt {
            bin.excerpt.push(excerpt);
        }
        if number + 1 == document.lines
            || (number + 1) * bins as u64 / document.lines != number * bins as u64 / document.lines
        {
            bin.last_line = expanded.chars().take(EXCERPT_COLUMNS).collect::<String>();
            if bin.last_line.ends_with('\n') {
                bin.last_line.pop();
            }
        }
        number += 1;
    }
    if number != document.lines {
        return Err("Source changed while reading".into());
    }
    document.columns = document
        .bins
        .iter()
        .filter_map(|bin| {
            bin.cells
                .iter()
                .rposition(|cell| cell.iter().any(|count| *count > 0))
                .map(|column| column + 1)
        })
        .max()
        .unwrap_or(0)
        .clamp(16, COLUMNS);
    Ok(())
}

pub(in crate::file_manager) fn expand_tabs(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut column = 0;
    for character in line.trim_start_matches('\u{feff}').chars() {
        if character == '\t' {
            let count = 4 - column % 4;
            result.extend(std::iter::repeat_n(' ', count));
            column += count;
        } else {
            result.push(character);
            column += character.width().unwrap_or(0);
        }
    }
    result
}

fn category(color: Color) -> usize {
    COLORS
        .iter()
        .enumerate()
        .min_by_key(|(_, candidate)| {
            let dr = color.r as i32 - candidate.r as i32;
            let dg = color.g as i32 - candidate.g as i32;
            let db = color.b as i32 - candidate.b as i32;
            dr * dr + dg * dg + db * db
        })
        .map_or(0, |(index, _)| index)
}

fn add_line(bin: &mut Bin, tokens: &[(Color, &str)], number: u64, keep: bool) -> ExcerptLine {
    let mut column = 0;
    let mut excerpt_characters = 0;
    let mut truncated = false;
    let mut runs = Vec::new();
    for &(color, token) in tokens {
        let category = category(color);
        let mut text = String::new();
        for character in token
            .chars()
            .filter(|character| !matches!(character, '\r' | '\n'))
        {
            let width = character.width().unwrap_or(0);
            if !character.is_whitespace() {
                for cell in bin
                    .cells
                    .iter_mut()
                    .take((column + width).min(COLUMNS))
                    .skip(column)
                {
                    cell[category] += 1;
                }
            }
            if keep {
                if column < EXCERPT_COLUMNS && excerpt_characters < EXCERPT_COLUMNS {
                    text.push(character);
                    excerpt_characters += 1;
                } else {
                    truncated = true;
                }
            }
            column += width;
        }
        if !text.is_empty() {
            runs.push((text, category));
        }
    }
    if keep && truncated {
        runs.push(("…".into(), 1));
    }
    ExcerptLine { number, runs }
}
