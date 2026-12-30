use super::{
    BINS, Bin, COLORS, COLUMNS, Document, EXCERPT_COLUMNS, EXCERPT_LINES, ExcerptLine, Minimap,
    stream::{self, Lines},
};
use crate::{
    file_source::FileSource,
    text_preview::{SYNTAX_SET, THEME_SET},
};
use std::{
    io::{BufRead, BufReader, Seek},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
use syntect::{easy::HighlightLines, highlighting::Color, parsing::SyntaxReference};
use unicode_width::UnicodeWidthChar;

pub(in crate::file_manager) use little_clip_core::text_format::{is_typescript_source, known_text};

pub(in crate::file_manager) fn load(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<Arc<Document>, String> {
    let (mut file, source) =
        crate::file_source::ReadCheck::default().open(path, None, cancelled)?;
    let bytes = source.observed_size();
    if bytes > 256 * 1024 * 1024 {
        return Err("Structural preview limited to 256 MiB; open to inspect".into());
    }
    let scan = stream::Scan::read(&mut file, &source, cancelled)?;
    if scan.shape.lossy && !known_text(path) {
        return Err("Unrecognized non-UTF-8 file".into());
    }
    let mut document = prepare(path, source, &scan, &mut file, cancelled)?;
    document.workflow =
        clip_file_formats::workflow::Graph::read_json(path, &mut file, bytes, cancelled)
            .map(Arc::new);
    document.diagram = super::super::diagram_strip::Document::read(
        path,
        &mut file,
        bytes,
        cancelled,
        &document.source,
        scan.shape.lossy,
        &mut document.note,
    )?;
    if document.diagram.is_some() {
        document.markdown = None;
    }
    document.source.check_file(&file)?;
    Ok(Arc::new(document))
}

fn select_syntax(
    path: &Path,
    filename: &str,
    extension: &str,
    detected: &str,
    explicit_plain_ext: bool,
    prefix: &str,
) -> &'static SyntaxReference {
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

fn labels(
    syntax: &SyntaxReference,
    extension: &str,
    detected: &str,
    explicit_plain_ext: bool,
) -> (String, String) {
    let language = little_clip_core::syntax::language_display_name(detected);
    let name = match syntax.name.as_str() {
        "Plain Text" => "Text",
        "Configuration" if language != "Text" => language,
        _ if detected != "txt" && language != "Text" => language,
        other => other,
    };
    let badge = if extension.len() <= 5
        && (detected != "txt"
            || (!explicit_plain_ext && SYNTAX_SET.find_syntax_by_extension(extension).is_some()))
    {
        extension
    } else {
        detected
    };
    (name.to_owned(), badge.to_uppercase())
}

fn prepare(
    path: &Path,
    source: FileSource,
    scan: &stream::Scan,
    file: &mut std::fs::File,
    cancelled: &AtomicBool,
) -> Result<Document, String> {
    let shape = &scan.shape;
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
    let neutral = source.observed_size() > 16 * 1024 * 1024
        || shape.lines > 250_000
        || shape.longest > stream::LINE_LIMIT;
    let markdown = little_clip_core::syntax::map_extension_to_language(&extension) == Some("md")
        && little_clip_core::diagram::Format::from_source_extension(&extension, prefix).is_none();
    let (language, badge) = labels(syntax, &extension, detected, explicit_plain_ext);
    Ok(Document {
        lines: shape.lines,
        language,
        badge,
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
        markdown: markdown.then(|| source.clone()),
        minimap: minimap(file, &source, scan, (!neutral).then_some(syntax), cancelled)?,
        source,
        metadata: markdown
            .then(|| super::metadata::Summary::parse(&shape.prefix))
            .flatten(),
    })
}

// The fixed geometry and default theme here are independent of file identity,
// directory, classification and UI palette. Keep those on the per-file document.
fn minimap(
    file: &mut std::fs::File,
    source: &FileSource,
    scan: &stream::Scan,
    syntax: Option<&'static SyntaxReference>,
    cancelled: &AtomicBool,
) -> Result<Arc<Minimap>, String> {
    static MAPS: little_clip_core::preview_cache::Cache<Option<usize>, Minimap> =
        little_clip_core::preview_cache::Cache::new(16 << 20);
    // Syntax references are from one immutable process-lifetime inventory.
    // Even two grammars with the same name can have different rules.
    let key = syntax.map(|s| std::ptr::from_ref(s).addr());
    if let Some(text) = scan.contents.as_deref() {
        return MAPS.render(text, key, cancelled, || {
            summarize(text, scan.shape.lines, syntax, cancelled)
        });
    }
    MAPS.load(source, key, cancelled, || {
        file.rewind().map_err(|e| e.to_string())?;
        let reader = BufReader::with_capacity(64 * 1024, file);
        summarize(reader, scan.shape.lines, syntax, cancelled)
    })
}

fn summarize(
    reader: impl BufRead,
    lines: u64,
    syntax: Option<&SyntaxReference>,
    cancelled: &AtomicBool,
) -> Result<(Minimap, usize), String> {
    let bins = lines.clamp(1, BINS as u64) as usize;
    let mut data: Vec<_> = (0..bins)
        .map(|_| Bin {
            start: 0,
            end: 0,
            bytes: 0..0,
            last_line: String::new(),
            cells: vec![[0; COLORS.len()]; COLUMNS],
            excerpt: Vec::new(),
        })
        .collect();
    let mut highlighter =
        syntax.map(|s| HighlightLines::new(s, &THEME_SET.themes["base16-eighties.dark"]));
    let mut reader = Lines::new(reader);
    let mut number = 0;
    let mut line_offset = 0;
    while let Some(line) = reader.next(cancelled).map_err(|e| e.to_string())? {
        if number >= lines {
            return Err("Source changed while reading".into());
        }
        let bin = &mut data[(number * bins as u64 / lines) as usize];
        if bin.end == 0 {
            bin.start = number;
            bin.bytes.start = line_offset;
        }
        bin.end = number + 1;
        bin.bytes.end = reader.offset;
        line_offset = reader.offset;
        let expanded = expand_tabs(&line);
        let tokens = if let Some(highlighter) = &mut highlighter {
            highlighter
                .highlight_line(&expanded, &SYNTAX_SET)
                .map_err(|error| error.to_string())?
                .into_iter()
                .map(|(style, text)| (style.foreground, text))
                .collect()
        } else {
            vec![(COLORS[0], expanded.as_str())]
        };
        let keep_excerpt = bin.excerpt.len() < EXCERPT_LINES;
        let excerpt = add_line(bin, &tokens, number + 1, keep_excerpt);
        if keep_excerpt {
            bin.excerpt.push(excerpt);
        }
        if number + 1 == lines || (number + 1) * bins as u64 / lines != number * bins as u64 / lines
        {
            bin.last_line = expanded.chars().take(EXCERPT_COLUMNS).collect::<String>();
            if bin.last_line.ends_with('\n') {
                bin.last_line.pop();
            }
        }
        number += 1;
    }
    if number != lines {
        return Err("Source changed while reading".into());
    }
    let columns = data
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
    let bytes = size_of::<Minimap>()
        + data.capacity() * size_of::<Bin>()
        + data.iter().map(Bin::heap_bytes).sum::<usize>();
    Ok((
        Minimap {
            bins: data,
            columns,
            bytes,
        },
        bytes,
    ))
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
