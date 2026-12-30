use super::{
    BINS, Bin, COLORS, COLUMNS, Document, EXCERPT_COLUMNS, EXCERPT_LINES, ExcerptLine, Minimap,
    cells::{COLOR_LINE_LIMIT, Cells, Counts},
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

type Syntax = &'static SyntaxReference;
type Maps = little_clip_core::preview_cache::Cache<Option<usize>, Minimap>;
static MAPS: Maps = Maps::new(16 << 20);

/// Owned by a single visible request. Retain the checked handle and the
/// bounded snapshot across passes, never in the process-wide map cache.
pub(in crate::file_manager) struct Highlight {
    document: Arc<Document>,
    syntax: Syntax,
    scan: stream::Scan,
    file: std::fs::File,
}

impl Highlight {
    pub(in crate::file_manager) fn finish(
        mut self,
        cancel: &AtomicBool,
    ) -> Result<Arc<Document>, String> {
        let map = minimap(
            &mut self.file,
            &self.document.source,
            &self.scan,
            Some(self.syntax),
            cancel,
        )?;
        self.document.source.check_file(&self.file)?;
        Arc::make_mut(&mut self.document).minimap = map;
        Ok(self.document)
    }
}

pub(in crate::file_manager) fn load(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<Arc<Document>, String> {
    read(path, cancelled, false).map(|(document, _)| document)
}

pub(in crate::file_manager) fn read(
    path: &Path,
    cancelled: &AtomicBool,
    progressive: bool,
) -> Result<(Arc<Document>, Option<Highlight>), String> {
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
    let mut note = String::new();
    let diagram = super::super::diagram_strip::Document::read(
        path,
        &mut file,
        bytes,
        cancelled,
        &source,
        scan.shape.lossy,
        &mut note,
    )?;
    let (mut document, deferred) = prepare(
        path,
        source,
        &scan,
        &mut file,
        cancelled,
        progressive && diagram.is_none(),
    )?;
    document.workflow =
        clip_file_formats::workflow::Graph::read_json(path, &mut file, bytes, cancelled)
            .map(Arc::new);
    if !note.is_empty() {
        document.note = note;
    }
    if diagram.is_some() {
        document.diagram = diagram;
        document.markdown = None;
    }
    document.source.check_file(&file)?;
    let document = Arc::new(document);
    let highlight = deferred.map(|syntax| Highlight {
        document: document.clone(),
        syntax,
        scan,
        file,
    });
    Ok((document, highlight))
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
    progressive: bool,
) -> Result<(Document, Option<Syntax>), String> {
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
        || shape.lines > COLOR_LINE_LIMIT
        || shape.longest > stream::LINE_LIMIT;
    let markdown = little_clip_core::syntax::map_extension_to_language(&extension) == Some("md")
        && little_clip_core::diagram::Format::from_source_extension(&extension, prefix).is_none();
    let (language, badge) = labels(syntax, &extension, detected, explicit_plain_ext);
    let (map, deferred) = initial_map(
        file,
        &source,
        scan,
        (!neutral).then_some(syntax),
        cancelled,
        progressive,
    )?;
    let mut note = match (neutral, shape.lossy) {
        (true, true) => "Monochrome overview · lossy UTF-8".into(),
        (true, false) => "Monochrome overview (large file or long lines)".into(),
        (false, true) => "Lossy UTF-8 preview".into(),
        _ => String::new(),
    };
    let is_plain_text = matches!(extension.as_str(), "txt" | "text");
    let unusual_endings = matches!(
        shape.line_endings,
        stream::LineEndings::Crlf | stream::LineEndings::Cr | stream::LineEndings::Mixed
    );
    if is_plain_text && (shape.bom.is_some() || unusual_endings) {
        let mut parts = Vec::new();
        if let Some(bom) = shape.bom {
            parts.push(bom.label());
        }
        if shape.line_endings != stream::LineEndings::None {
            parts.push(shape.line_endings.label());
        }
        let extra = parts.join(" · ");
        if note.is_empty() {
            note = extra;
        } else {
            note.push_str(" · ");
            note.push_str(&extra);
        }
    }
    let metadata = if markdown {
        super::metadata::Summary::parse(&shape.prefix)
    } else if detected == "py" {
        super::metadata::Summary::parse_python(&shape.prefix)
    } else if matches!(detected, "sh" | "fish" | "nu" | "csh" | "elv" | "xsh") {
        super::metadata::Summary::parse_shell(&shape.prefix)
    } else if is_plain_text {
        super::metadata::Summary::parse_text_info(shape.bom, shape.line_endings)
    } else {
        None
    };
    Ok((
        Document {
            lines: shape.lines,
            language,
            badge,
            note,
            workflow: None,
            diagram: None,
            license: (!shape.lossy && shape.prefix.len() as u64 == source.observed_size())
                .then(|| clip_file_formats::license::recognize(path, &shape.prefix))
                .flatten(),
            markdown: markdown.then(|| source.clone()),
            minimap: map,
            source,
            metadata,
        },
        deferred,
    ))
}

// Grammars come from a single immutable inventory. Equal names do not imply
// equal rules, so key by the process-lifetime syntax reference.
fn syntax_id(syntax: Syntax) -> usize {
    std::ptr::from_ref(syntax).addr()
}

fn initial_map(
    file: &mut std::fs::File,
    source: &FileSource,
    scan: &stream::Scan,
    syntax: Option<Syntax>,
    cancel: &AtomicBool,
    progressive: bool,
) -> Result<(Arc<Minimap>, Option<Syntax>), String> {
    let defer = progressive
        && syntax.is_some_and(|s| !std::ptr::eq(s, SYNTAX_SET.find_syntax_plain_text()));
    if !defer {
        return Ok((minimap(file, source, scan, syntax, cancel)?, None));
    }
    stream::check_cancel(cancel).map_err(|e| e.to_string())?;
    let key = syntax.map(syntax_id);
    let cached = match &scan.contents {
        Some(text) => MAPS.rendered(text, key),
        None => MAPS.loaded(source, key),
    };
    if let Some(map) = cached {
        return Ok((map, None));
    }
    Ok((minimap(file, source, scan, None, cancel)?, syntax))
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
    let key = syntax.map(syntax_id);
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
            cells: Cells::Mono(Box::default()),
            excerpt: Vec::with_capacity((lines.div_ceil(bins as u64) as usize).min(EXCERPT_LINES)),
        })
        .collect();
    let mut highlighter = syntax
        .filter(|s| {
            lines <= COLOR_LINE_LIMIT && !std::ptr::eq(*s, SYNTAX_SET.find_syntax_plain_text())
        })
        .map(|s| HighlightLines::new(s, &THEME_SET.themes["base16-eighties.dark"]));
    let mut counts = [[0; COLORS.len()]; COLUMNS];
    let mut reader = Lines::new(reader);
    let mut number = 0;
    let mut line_offset = 0;
    while let Some((line, offset)) = reader.next(cancelled).map_err(|e| e.to_string())? {
        if number >= lines {
            return Err("Source changed while reading".into());
        }
        let bin = &mut data[(number * bins as u64 / lines) as usize];
        if bin.end == 0 {
            bin.start = number;
            bin.bytes.start = line_offset;
        }
        bin.end = number + 1;
        bin.bytes.end = offset;
        line_offset = offset;
        let expanded = expanded_line(&line);
        record(bin, &mut counts, &expanded, &mut highlighter)?;
        if number + 1 == lines || (number + 1) * bins as u64 / lines != number * bins as u64 / lines
        {
            bin.cells = Cells::pack(&counts, highlighter.is_some());
            counts.fill([0; COLORS.len()]);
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
        .map(|bin| bin.cells.columns())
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

fn record(
    bin: &mut Bin,
    counts: &mut Counts,
    line: &str,
    highlighter: &mut Option<HighlightLines<'_>>,
) -> Result<(), String> {
    let keep = bin.excerpt.len() < EXCERPT_LINES;
    let excerpt = if let Some(highlighter) = highlighter {
        let tokens = highlighter
            .highlight_line(line, &SYNTAX_SET)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|(style, text)| (style.foreground, text));
        add_line(counts, tokens, bin.end, keep)
    } else if !keep && plain_occupancy(counts, line) {
        return Ok(());
    } else {
        add_line(counts, [(COLORS[0], line)], bin.end, keep)
    };
    if keep {
        bin.excerpt.push(excerpt);
    }
    Ok(())
}

// Beyond the excerpt a plain row contributes just the occupied columns.
// A non-printing or multi-byte character needs the regular display-width path.
fn plain_occupancy(counts: &mut Counts, line: &str) -> bool {
    let text = line.strip_suffix('\n').unwrap_or(line).as_bytes();
    let visible = &text[..text.len().min(COLUMNS)];
    if !visible.iter().all(|b| matches!(b, b' '..=b'~')) {
        return false;
    }
    for (cell, byte) in counts.iter_mut().zip(visible) {
        cell[0] += u32::from(*byte != b' ');
    }
    true
}

fn expanded_line(line: &str) -> std::borrow::Cow<'_, str> {
    let line = line.trim_start_matches('\u{feff}');
    if line.as_bytes().contains(&b'\t') {
        expand_tabs(line).into()
    } else {
        line.into()
    }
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

fn add_line<'a>(
    counts: &mut Counts,
    tokens: impl IntoIterator<Item = (Color, &'a str)>,
    number: u64,
    keep: bool,
) -> ExcerptLine {
    let mut column = 0;
    let mut excerpt_characters = 0;
    let mut truncated = false;
    let mut runs = Vec::new();
    let mut text = String::new();
    for (color, token) in tokens {
        let category = category(color);
        let start = text.len();
        for character in token
            .chars()
            .filter(|character| !matches!(character, '\r' | '\n'))
        {
            let width = character.width().unwrap_or(0);
            if !character.is_whitespace() {
                for cell in counts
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
        if text.len() > start {
            runs.push((text.len() as u16, category as u8));
        }
    }
    if keep && truncated {
        text.push('…');
        runs.push((text.len() as u16, 1));
    }
    ExcerptLine {
        number,
        text: text.into(),
        runs: runs.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_occupancy_matches_highlighted_rows_and_rejects_nonprinting_columns() {
        let empty = [[0; COLORS.len()]; COLUMNS];
        for line in ["", "     words and numbers 0123\n", &"a ".repeat(200)] {
            let mut fast = empty;
            let mut slow = empty;
            assert!(plain_occupancy(&mut fast, line));
            add_line(&mut slow, [(COLORS[0], line)], 1, false);
            assert_eq!(fast, slow);
        }
        for line in ["ab\u{7f}c", "   \u{c}f", "a\u{301}", "🌧雪"] {
            let mut fast = empty;
            assert!(!plain_occupancy(&mut fast, line));
            assert_eq!(fast, empty);
        }
    }
}
