//! Properties of the document itself. Do not query a vault, execute a
//! notebook, open an attachment or follow a canvas resource for a sort key.
use super::*;
use clip_file_formats::{bases, calendar, canvas, email, jupyter, reference};
use little_clip_core::file_format::MailKind;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Document | Category::Presentation | Category::Spreadsheet => office(input, out)?,
        Category::Workflow => {
            *out = super::super::identify::program(input.file, input.ext, input.cancel)?;
        }
        Category::Mail => mail(input.entry, input.file, input.cancel, out)?,
        Category::Contact => contact(input.file, out)?,
        Category::Calendar => events(input.file, out)?,
        Category::Base => {
            let bytes = snapshot(input.file, bases::MAX_BYTES)?;
            let doc = bases::Base::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?;
            out.number(Field::Views, doc.views.len());
            out.number(Field::Properties, doc.property_count());
            out.number(Field::Formulas, doc.formulas.len());
        }
        Category::Canvas => {
            let doc = canvas::Document::parse(&snapshot(input.file, canvas::MAX_BYTES)?)?;
            out.number(Field::Nodes, doc.nodes.len());
            out.number(Field::Links, doc.edges.len());
            out.number(Field::BrokenLinks, doc.dangling);
        }
        Category::Notebook => notebook(input, out)?,
        Category::Web | Category::Bibliography | Category::Genealogy => collection(input, out)?,
        Category::Book | Category::Handwriting => books::read(input, out)?,
        _ => {}
    }
    Ok(())
}

fn notebook(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let doc = jupyter::inventory(&snapshot(input.file, jupyter::MAX_BYTES)?, input.cancel)?;
    out.number(Field::Cells, doc.cells);
    out.number(Field::CodeCells, doc.code);
    out.number(Field::MarkdownCells, doc.markdown);
    out.number(Field::RawCells, doc.raw);
    out.number(Field::Figures, doc.figures);
    out.number(Field::Executed, doc.executed);
    let (rank, state) = match (doc.code, doc.executed) {
        (0, _) => (0, "No code"),
        (_, 0) => (1, "Unexecuted"),
        (n, m) if n == m => (3, "All executed"),
        _ => (2, "Partial"),
    };
    out.amount(Field::Execution, rank, state.into());
    out.text(Field::Kernel, doc.kernel);
    out.text(Field::Language, doc.language);
    Ok(())
}

fn collection(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    use clip_file_formats::inspection;
    match input.family {
        Category::Web => web(input, out)?,
        Category::Bibliography => {
            let stats = inspection::citation_inventory(
                &snapshot(input.file, 4 << 20)?,
                input.ext,
                input.cancel,
            )?;
            out.number(Field::References, stats.references);
            out.number(Field::WithDoi, stats.with_doi);
            if let Some(year) = stats.earliest {
                out.number(Field::Earliest, year)
            }
            if let Some(year) = stats.latest {
                out.number(Field::Latest, year)
            }
        }
        Category::Genealogy => {
            let stats =
                inspection::family_inventory(&snapshot(input.file, 4 << 20)?, input.cancel)?;
            out.number(Field::People, stats.people);
            out.number(Field::Families, stats.families);
            out.number(Field::Sources, stats.sources);
        }
        _ => {}
    }
    Ok(())
}

fn web(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    use clip_file_formats::html_preview;
    let bytes = prefix(input.file, 1 << 20)?;
    let complete = input.entry.size_bytes == bytes.len() as u64;
    let page = match input.ext {
        "htm" | "html" | "xhtml" => html_preview::properties(&String::from_utf8_lossy(&bytes))?,
        "mht" | "mhtml" => html_preview::archived_properties(&bytes, complete)?,
        _ if complete => {
            let link = reference::parse(&input.entry.path, &bytes)?;
            let reference::Content::Link(address) = link.content else {
                return Err("Expected a web shortcut".into());
            };
            let mut info = html_preview::PageInfo::default();
            info.set_location(&address);
            info
        }
        _ => return Err("Excessive shortcut size".into()),
    };
    out.text(Field::Title, page.title);
    out.text(Field::Website, page.host);
    if input.family == Category::Web {
        out.text(Field::Scheme, page.scheme);
    }
    out.text(Field::Language, page.language);
    if let Some(links) = page.links
        && complete
    {
        out.number(Field::Links, links)
    }
    Ok(())
}

fn mail(
    entry: &Entry,
    file: &mut File,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let kind = MailKind::for_path(&entry.path).unwrap_or(MailKind::Mime);
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let whole = length <= email::MAX_BYTES as u64;
    let bytes = if whole {
        snapshot(file, email::MAX_BYTES)?
    } else {
        prefix(file, 256 << 10)?
    };
    let mailbox = entry
        .path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mbox"));
    let stats = if mailbox || (matches!(kind, MailKind::Mime) && bytes.starts_with(b"From ")) {
        mailbox_summary(out, &bytes, whole, mailbox, cancel)?
    } else {
        email::inventory(kind, &bytes, whole, cancel)?
    };
    mail_details(out, &stats);
    mail_headers(out, stats.headers);
    Ok(())
}

fn mailbox_summary(
    out: &mut Summary,
    bytes: &[u8],
    whole: bool,
    mailbox: bool,
    cancel: &AtomicBool,
) -> Result<email::Inventory, String> {
    let mut rest = bytes;
    let first = email::next_mbox_message(&mut rest)?;
    let complete = whole || !rest.is_empty();
    if mailbox && whole {
        let mut n = 1u64;
        while !rest.is_empty() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Mail cancelled".into());
            }
            email::next_mbox_message(&mut rest)?;
            n += 1;
        }
        out.number(Field::Messages, n);
    }
    email::inventory(MailKind::Mime, first, complete, cancel)
}

fn mail_headers(out: &mut Summary, header: email::Headers) {
    out.text(Field::Subject, header.subject);
    for (k, v) in header.fields {
        match k.as_str() {
            "From" => out.text(Field::Sender, v),
            "In-Reply-To" => out.text(Field::ReplyTo, v),
            "To" => out.text(Field::Recipient, v),
            "Date" => {
                if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&v)
                    .or_else(|_| chrono::DateTime::parse_from_rfc2822(&v))
                {
                    out.timestamp(Field::Sent, t.to_utc());
                }
            }
            _ => {}
        }
    }
}

fn mail_details(out: &mut Summary, stats: &email::Inventory) {
    if let Some(t) = stats.received {
        out.timestamp(Field::Received, t);
    }
    if let Some(n) = stats.recipients {
        out.number(Field::Recipients, n);
    }
    if let Some(n) = stats.cc {
        out.number(Field::Cc, n);
    }
    if let Some(parts) = &stats.attachments {
        out.flag(Field::HasAttachments, !parts.is_empty());
        out.number(Field::Attachments, parts.len());
        let extensions = parts
            .iter()
            .filter_map(|a| std::path::Path::new(&a.name).extension()?.to_str())
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        out.text(
            Field::AttachmentTypes,
            list(extensions.iter().map(String::as_str)),
        );
    }
    if let Some(bytes) = stats.attachment_bytes {
        out.bytes(Field::AttachmentSize, bytes);
    }
}

fn contact(file: &File, out: &mut Summary) -> Result<(), String> {
    let bytes = prefix(file, 4 << 20)?;
    let text = String::from_utf8_lossy(&bytes);
    let fields = reference::contact_fields(&text)?;
    if file.metadata().is_ok_and(|m| m.len() == bytes.len() as u64)
        && let Some(n) = reference::contact_count(&text)
    {
        out.number(Field::Contacts, n);
    }
    for (field, names) in [
        (Field::ContactName, &["Formatted name", "Name"][..]),
        (Field::Organization, &["Company"]),
        (Field::Phone, &["Phone"]),
        (Field::Email, &["Email"]),
    ] {
        if let Some((_, v)) = names
            .iter()
            .find_map(|name| fields.iter().find(|(key, _)| key == name))
        {
            out.text(field, v);
        }
    }
    Ok(())
}

fn events(file: &mut File, out: &mut Summary) -> Result<(), String> {
    let doc = calendar::Document::parse(&snapshot(file, calendar::MAX_BYTES)?)?;
    out.number(Field::Events, doc.events.len());
    out.number(Field::Tasks, doc.tasks);
    if let Some(name) = doc.names.first() {
        out.text(Field::CalendarName, name)
    }
    let starts = doc.events.iter().filter_map(|e| e.start.as_ref());
    if let Some(first) = starts.clone().min_by_key(|t| t.tick) {
        out.event(Field::FirstEvent, first)
    }
    if let Some(last) = starts.max_by_key(|t| t.tick) {
        out.event(Field::LastEvent, last)
    }
    Ok(())
}

fn office(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if matches!(input.ext, "gdoc" | "gsheet" | "gslides") {
        return web(input, out);
    }
    match input.family {
        Category::Document if input.ext == "wpd" => {
            if let Some(header) = clip_file_formats::inspection::artwork::wordperfect_header(
                input.file,
                input.entry.size_bytes,
            )? {
                out.text(Field::Version, header.version);
            }
        }
        Category::Document | Category::Presentation => {
            properties(input.file, input.ext, input.family, out)
        }
        Category::Spreadsheet => spreadsheet(input, out)?,
        _ => {}
    }
    Ok(())
}

fn properties(file: &mut File, ext: &str, family: Category, out: &mut Summary) {
    if let Some(s) = little_clip_core::document::office_properties(file, ext) {
        if family != Category::Spreadsheet {
            office_stats(&s, family, out)
        }
        for (field, value) in [
            (Field::Title, s.title),
            (Field::Author, s.author),
            (Field::SavedWith, s.application),
            (Field::Language, s.language),
            (Field::Subject, s.subject),
            (Field::Keywords, s.keywords),
            (Field::SlideTheme, s.theme),
        ] {
            if let Some(text) = value {
                out.text(field, text)
            }
        }
        for (field, value) in [(Field::Authored, s.created), (Field::Saved, s.modified)] {
            if let Some(value) = value {
                out.recorded(field, &value)
            }
        }
        for (field, value) in [
            (Field::Encrypted, s.encrypted),
            (Field::SignaturePart, s.signature_part),
        ] {
            if let Some(value) = value {
                out.flag(field, value)
            }
        }
        if let Some(rev) = s.revision {
            out.number(Field::Revision, rev)
        }
        if let Some(secs) = s.edit_seconds {
            out.amount(Field::EditTime, secs, format!("{} min", secs.div_ceil(60)))
        }
    }
}

fn office_stats(
    s: &little_clip_core::document::OfficeProperties,
    family: Category,
    out: &mut Summary,
) {
    if let Some(n) = s.words {
        out.words(n)
    }
    for (field, value) in [
        (Field::TextChars, s.chars),
        (Field::NonSpaces, s.nonspace),
        (Field::HiddenSlides, s.hidden_slides),
        (Field::SpeakerNotes, s.notes),
        (Field::MediaClips, s.media),
    ] {
        if let Some(n) = value {
            out.number(field, n)
        }
    }
    if let Some((w, h)) = s.slide_size {
        out.aspect(Field::Aspect, w, h)
    }
    if family == Category::Presentation {
        if let Some(n) = s.slides.or(s.pages) {
            out.number(Field::Slides, n)
        }
    } else if let Some(n) = s.pages {
        out.number(Field::Pages, n)
    }
}

fn spreadsheet(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if matches!(
        input.ext,
        "xls" | "xlsb" | "xlsx" | "xlsm" | "xltx" | "xltm" | "ods" | "ots"
    ) {
        use std::io::Seek;
        properties(input.file, input.ext, input.family, out);
        input.file.rewind().map_err(|e| e.to_string())?;
    }
    let totals = input.wants(&[Field::WorkbookCells]);
    if let Some(s) = little_clip_core::spreadsheet::inventory_with_totals(
        input.file,
        input.ext,
        input.cancel,
        totals,
    ) {
        out.number(Field::Sheets, s.sheets);
        out.text(Field::SheetNames, s.names);
        for (key, value) in [
            (Field::Rows, s.rows),
            (Field::Columns, s.columns),
            (Field::Formulas, s.formulas),
            (Field::Charts, s.charts),
            (Field::FilledCells, s.filled),
            (Field::WorkbookCells, s.total),
        ] {
            if let Some(n) = value {
                out.number(key, n)
            }
        }
        if let Some(c) = s.delimiter {
            out.text(
                Field::Delimiter,
                match c {
                    ',' => "Comma",
                    '\t' => "Tab",
                    ';' => "Semicolon",
                    '|' => "Pipe",
                    _ => "",
                },
            )
        }
        if let Some(has) = s.header {
            out.flag(Field::HeaderHint, has)
        }
    }
    Ok(())
}
