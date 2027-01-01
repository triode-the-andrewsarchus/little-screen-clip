//! Properties of the document itself. Do not query a vault, execute a
//! notebook, open an attachment or follow a canvas resource for a sort key.
use super::*;
use clip_file_formats::{bases, calendar, canvas, email, jupyter, reference};
use little_clip_core::file_format::MailKind;

pub(super) fn read(
    family: Category,
    entry: &Entry,
    file: &mut File,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    match family {
        Category::Document | Category::Presentation => office(
            file,
            &lowercase_extension(&entry.path).unwrap_or_default(),
            family,
            out,
        ),
        Category::Spreadsheet => {
            let ext = lowercase_extension(&entry.path).unwrap_or_default();
            if let Some(s) = little_clip_core::spreadsheet::inventory(file, &ext, cancel) {
                out.number(Field::Sheets, s.sheets);
                for (key, value) in [
                    (Field::Rows, s.rows),
                    (Field::Columns, s.columns),
                    (Field::Formulas, s.formulas),
                ] {
                    if let Some(n) = value {
                        out.number(key, n)
                    }
                }
            }
        }
        Category::Mail => mail(entry, file, cancel, out)?,
        Category::Contact => contact(file, out)?,
        Category::Calendar => events(file, out)?,
        Category::Base => {
            let bytes = snapshot(file, bases::MAX_BYTES)?;
            let doc = bases::Base::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?;
            out.number(Field::Views, doc.views.len());
            out.number(Field::Properties, doc.property_count());
            out.number(Field::Formulas, doc.formulas.len());
        }
        Category::Canvas => {
            let doc = canvas::Document::parse(&snapshot(file, canvas::MAX_BYTES)?)?;
            out.number(Field::Nodes, doc.nodes.len());
            out.number(Field::Links, doc.edges.len());
            out.number(Field::BrokenLinks, doc.dangling);
        }
        Category::Notebook => {
            let doc = jupyter::parse(&snapshot(file, jupyter::MAX_BYTES)?, cancel)?;
            out.number(Field::Cells, doc.cells.len());
            out.number(
                Field::CodeCells,
                doc.cells
                    .iter()
                    .filter(|cell| cell.kind == jupyter::Kind::Code)
                    .count(),
            );
            out.text(Field::Kernel, doc.kernel);
            out.text(Field::Language, doc.language);
        }
        _ => {}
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
    let header = if matches!(kind, MailKind::Mime) {
        let bytes = prefix(file, 256 << 10)?;
        let mut msg = bytes.as_slice();
        if msg.starts_with(b"From ")
            && let Some(start) = msg.iter().position(|b| *b == b'\n')
        {
            msg = &msg[start + 1..];
        }
        email::headers(kind, msg, cancel)?
    } else {
        email::headers(kind, &snapshot(file, email::MAX_BYTES)?, cancel)?
    };
    out.text(Field::Subject, header.subject);
    for (k, v) in header.fields {
        match k.as_str() {
            "From" => out.text(Field::Sender, v),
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
    Ok(())
}

fn contact(file: &File, out: &mut Summary) -> Result<(), String> {
    let bytes = prefix(file, 1 << 20)?;
    let text = String::from_utf8_lossy(&bytes);
    let fields = reference::contact_fields(&text)?;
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

fn office(file: &mut File, ext: &str, family: Category, out: &mut Summary) {
    if let Some(s) = little_clip_core::document::office_properties(file, ext) {
        if let Some(title) = s.title {
            out.text(Field::Title, title)
        }
        if let Some(author) = s.author {
            out.text(Field::Author, author)
        }
        if let Some(lang) = s.language {
            out.text(Field::Language, lang)
        }
        if let Some(n) = s.words {
            out.number(Field::Words, n)
        }
        if family == Category::Presentation {
            if let Some(n) = s.slides.or(s.pages) {
                out.number(Field::Slides, n)
            }
        } else if let Some(n) = s.pages {
            out.number(Field::Pages, n)
        }
    }
}
