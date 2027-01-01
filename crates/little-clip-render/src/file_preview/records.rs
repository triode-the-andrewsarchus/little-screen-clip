//! Source-only clipboard previews for saved documents and database catalogs.
use super::{Preview, Summary};
use clip_file_formats::{bases::Base, calendar, canvas, email, gcode};
use little_clip_core::{
    file_format::lowercase_extension, file_source::read_file_snapshot, path_address::display_path,
    sqlite_snapshot,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests;

type Reader = fn(&Path, &str, &AtomicBool) -> Option<Summary>;

fn reader(path: &Path) -> Option<Reader> {
    Some(match lowercase_extension(path)?.as_ref() {
        "ics" => calendar,
        _ if little_clip_core::file_format::MailKind::for_path(path).is_some() => email,
        "ipynb" => notebook,
        "canvas" => canvas,
        "base" => base,
        "gco" | "gcode" => toolpath,
        "db" | "db3" | "sqlite" | "sqlite3" => sqlite,
        _ => return None,
    })
}

pub(super) fn candidate(path: &Path) -> bool {
    reader(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let reader = reader(path)?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let filename = path.file_name().map(Path::new).map(display_path)?;
    let summary = reader(path, &filename, cancel)?;
    (!cancel.load(Ordering::Relaxed)).then_some(Preview::Summary(summary))
}

fn snapshot(path: &Path, limit: usize, cancel: &AtomicBool) -> Option<Vec<u8>> {
    let bytes = read_file_snapshot(path, limit).ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(bytes)
}

fn notebook(path: &Path, _: &str, cancel: &AtomicBool) -> Option<Summary> {
    let doc = clip_file_formats::jupyter::load(path, cancel).ok()?;
    let language = if doc.kernel.is_empty() {
        &doc.language
    } else {
        &doc.kernel
    };
    let mut card = Summary::new(
        "Jupyter Notebook",
        format!("{} cells · {language}", doc.cells.len()),
    );
    for cell in doc.cells.iter().take(6) {
        let mut label = cell.kind.label().to_owned();
        if let Some(n) = cell.execution {
            label.push_str(&format!(" [{n}]"));
        }
        if cell.has_error() {
            label.push_str(" · Error");
        }
        card.row(label, &cell.title);
    }
    Some(card)
}

fn calendar(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let document = calendar::Document::parse(&snapshot(path, calendar::MAX_BYTES, cancel)?).ok()?;
    let title = document.names.first().map_or(title, String::as_str);
    let mut card = Summary::new(
        title,
        format!("Calendar · Events {}", document.events.len()),
    );
    for index in document.order.into_iter().take(6) {
        let event = &document.events[index];
        let when = event.start.as_ref().map_or("Undated", |start| &start.label);
        let title = if event.cancelled {
            format!("{} (cancelled)", event.title)
        } else {
            event.title.clone()
        };
        card.row(when, title);
    }
    Some(card)
}

fn email(path: &Path, _title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let document =
        email::Document::from_file(path, &snapshot(path, email::MAX_BYTES, cancel)?, cancel)
            .ok()?;
    let mut card = Summary::new(
        &document.subject,
        format!("Email · Attachments {}", document.attachments.len()),
    );
    for (name, value) in &document.headers {
        if matches!(name.as_str(), "From" | "Date") {
            card.row(name, value);
        }
    }
    card.row("Message", document.excerpt());
    for attachment in document.attachments.iter().take(2) {
        card.row("Attachment", &attachment.name);
    }
    Some(card)
}

fn canvas(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let document = canvas::Document::parse(&snapshot(path, canvas::MAX_BYTES, cancel)?).ok()?;
    let mut card = Summary::new(
        title,
        format!(
            "JSON Canvas · Nodes {} · Connections {}",
            document.nodes.len(),
            document.edges.len()
        ),
    );
    for node in document.nodes.iter().take(6) {
        card.row(node.body.kind(), node.body.content());
    }
    Some(card)
}

fn base(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let bytes = snapshot(path, clip_file_formats::bases::MAX_BYTES, cancel)?;
    let definition = Base::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    let mut card = Summary::new(
        title,
        format!(
            "Obsidian Base · Views {} · Formulas {}",
            definition.views.len(),
            definition.formulas.len()
        ),
    );
    for view in definition.views.iter().take(4) {
        card.row(&view.name, &view.kind);
    }
    if let Some(view) = definition.views.first() {
        let fields = view
            .order
            .iter()
            .take(5)
            .map(|key| definition.label(key))
            .collect::<Vec<_>>();
        if !fields.is_empty() {
            card.row("Properties", fields.join(", "));
        }
        card.row("Criteria", definition.criteria(view));
    }
    Some(card)
}

fn toolpath(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let document = gcode::Document::parse(&snapshot(path, gcode::MAX_BYTES, cancel)?).ok()?;
    let mut card = Summary::new(
        title,
        format!(
            "G-code · Moves {} · {:.1} mm",
            document.moves.len(),
            document.length_mm
        ),
    );
    for (index, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        card.row(
            axis,
            format!(
                "{:.2}–{:.2} mm",
                document.bounds[0][index], document.bounds[1][index]
            ),
        );
    }
    for (name, value) in document.slicer.iter().take(2) {
        card.row(name, value);
    }
    if document.notes.len() > 1 {
        card.row("Program coordinates", "Partial toolpath");
    }
    Some(card)
}

fn sqlite(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    const LIMIT: usize = 128 << 20;
    let bytes = snapshot(path, LIMIT, cancel)?;
    if bytes.len() < 100 || !bytes.starts_with(b"SQLite format 3\0") {
        return None;
    }
    let wal = bytes[18..20].contains(&2);
    let mut db = sqlite_snapshot::open(&bytes, 1 << 20).ok()?;
    sqlite_snapshot::authorize_reads(&mut db).ok()?;
    // Only read object names. Do not run views, sort the full schema or follow sidecars.
    let mut query = db
        .prepare(
            "SELECT type, name FROM main.sqlite_schema WHERE type IN ('table', 'view') LIMIT 32",
        )
        .ok()?;
    let rows = query
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .ok()?;
    let subtitle = if wal {
        "SQLite · Checkpointed schema"
    } else {
        "SQLite schema"
    };
    let mut card = Summary::new(title, subtitle);
    for row in rows {
        let (kind, name) = row.ok()?;
        if !name.starts_with("sqlite_") {
            card.row(if kind == "view" { "View" } else { "Table" }, name);
        }
    }
    Some(card)
}
