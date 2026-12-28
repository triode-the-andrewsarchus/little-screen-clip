//! Index local file metadata and Markdown headers below the owning directory. Keep each parent
//! pinned until its children have been opened and never follow symlinks.
use little_clip_core::{
    file_source::FileSource,
    kernel_interface::{self, PinnedContentDir},
    markdown_metadata,
};
use serde_json::{Map, Value};
use std::{
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_NOTES: usize = 192;
const MAX_ENTRIES: usize = 2048;
const MAX_DEPTH: usize = 3;

pub(super) struct Note {
    pub file: Map<String, Value>,
    pub properties: Map<String, Value>,
}

#[derive(Default)]
struct Inventory {
    notes: Vec<Note>,
    origin: Option<String>,
    entries: usize,
    markdown: usize,
    skipped: usize,
    limited: bool,
}

pub(super) fn collect(path: &Path, cancel: &AtomicBool) -> Result<(Vec<Note>, String), String> {
    let parent = path.parent().ok_or("Missing base directory")?;
    let dir = kernel_interface::pin_content_directory(parent).map_err(|e| e.to_string())?;
    let device = dir.metadata().map_err(|e| e.to_string())?.dev();
    let mut out = Inventory::default();
    // Reserve a slot for the file that defines "this" even in a large folder.
    if let Some(name) = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.starts_with('.'))
    {
        let local = dir.anchor().join(name);
        let md = local
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("md"));
        if local.symlink_metadata().is_ok_and(|m| m.is_file())
            && let Ok(note) = read_note(&local, name, "", name, md)
        {
            out.origin = Some(name.to_owned());
            out.notes.push(note);
            out.markdown = usize::from(md);
        }
    }
    out.scan(dir, "", 0, device, cancel)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Base loading cancelled".into());
    }
    out.notes
        .sort_by(|a, b| a.file["path"].as_str().cmp(&b.file["path"].as_str()));
    let mut coverage = format!(
        "{} notes · {} other files · local folder + 3 levels",
        out.markdown,
        out.notes.len() - out.markdown
    );
    if out.limited {
        coverage.push_str(" · partial scan")
    }
    if out.skipped != 0 {
        coverage.push_str(&format!(" · {} unreadable", out.skipped))
    }
    Ok((out.notes, coverage))
}

impl Inventory {
    fn scan(
        &mut self,
        dir: PinnedContentDir,
        folder: &str,
        depth: usize,
        device: u64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let entries = std::fs::read_dir(dir.anchor()).map_err(|e| e.to_string())?;
        for entry in entries {
            if cancel.load(Ordering::Relaxed) {
                return Err("Base loading cancelled".into());
            }
            if self.entries >= MAX_ENTRIES {
                self.limited = true;
                break;
            }
            self.entries += 1;
            let Ok(entry) = entry else {
                self.skipped += 1;
                continue;
            };
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b".")
                || (depth == 0 && self.origin.as_ref().is_some_and(|n| name == n.as_str()))
            {
                continue;
            }
            if self.visit(entry, folder, depth, device, cancel).is_err() {
                self.skipped += 1
            }
        }
        Ok(())
    }

    fn visit(
        &mut self,
        entry: std::fs::DirEntry,
        folder: &str,
        depth: usize,
        device: u64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Non-UTF-8 name")?;
        let relative = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        if kind.is_dir() && depth < MAX_DEPTH {
            let child = kernel_interface::pin(&path, false)
                .and_then(PinnedContentDir::try_from)
                .map_err(|e| e.to_string())?;
            if child.metadata().map_err(|e| e.to_string())?.dev() == device {
                self.scan(child, &relative, depth + 1, device, cancel)?;
            }
        } else if kind.is_file() {
            let md = path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("md"));
            let count = if md {
                self.markdown
            } else {
                self.notes.len() - self.markdown
            };
            if count >= MAX_NOTES {
                self.limited = true;
            } else {
                let item = read_note(&path, &relative, folder, &name, md)?;
                self.notes.push(item);
                self.markdown += usize::from(md);
            }
        }
        Ok(())
    }
}

fn read_note(
    path: &Path,
    relative: &str,
    folder: &str,
    name: &str,
    md: bool,
) -> Result<Note, String> {
    // Binary attachments contribute metadata only, even if a formula names them.
    let file = if md {
        kernel_interface::open_content(path, false)
    } else {
        kernel_interface::pin(path, false)
    }
    .map_err(|e| e.to_string())?;
    let source = FileSource::capture_file(&file)?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    let mut fields = Map::new();
    let properties = if md {
        markdown(&file, &mut fields)?
    } else {
        Map::new()
    };
    source.check_file(&file)?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    fields.insert("name".into(), Value::from(name));
    fields.insert("basename".into(), Value::from(stem));
    fields.insert("fullname".into(), Value::from(name));
    fields.insert("folder".into(), Value::from(folder));
    fields.insert("path".into(), Value::from(relative));
    fields.insert("ext".into(), Value::from(ext));
    fields.insert("size".into(), Value::from(meta.len()));
    for (name, time) in [("ctime", meta.created()), ("mtime", meta.modified())] {
        if let Ok(t) = time {
            fields.insert(
                name.into(),
                Value::String(chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()),
            );
        }
    }
    Ok(Note {
        file: fields,
        properties,
    })
}

fn markdown(
    file: &std::fs::File,
    fields: &mut Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    let mut bytes = Vec::new();
    file.take(super::MAX_BYTES as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let front = markdown_metadata::parse(&text);
    let body = &text[front.as_ref().map_or(0, |m| m.body_start)..];
    let note = match front.map(|m| m.value).transpose()? {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    index_tags(fields, &note, body);
    index_links(fields, &text);
    Ok(note)
}

fn index_tags(fields: &mut Map<String, Value>, note: &Map<String, Value>, body: &str) {
    let mut tags = match note.get("tags") {
        Some(Value::Array(a)) => a.iter().take(128).cloned().collect(),
        Some(Value::String(v)) => vec![Value::from(v.as_str())],
        _ => Vec::new(),
    };
    for word in body
        .split_whitespace()
        .filter_map(|s| s.strip_prefix('#'))
        .take(128)
    {
        let tag = word.trim_end_matches(['.', ',', ':', ';', '!', '?']);
        if !tag.is_empty() && tag.len() < 128 && tag.chars().any(char::is_alphabetic) {
            tags.push(Value::from(tag));
        }
    }
    fields.insert("tags".into(), Value::Array(tags));
}

fn index_links(fields: &mut Map<String, Value>, text: &str) {
    use std::sync::LazyLock;
    static LINKS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(!?)(?:\[\[([^\]\n]+)\]\]|\[[^\]\n]*\]\(([^)\n]+)\))")
            .expect("Markdown links")
    });
    let mut links = Vec::new();
    let mut embeds = Vec::new();
    for parts in LINKS.captures_iter(text).take(256) {
        let Some(raw) = parts.get(2).or_else(|| parts.get(3)) else {
            continue;
        };
        let path = raw
            .as_str()
            .split(['|', '#'])
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches(['<', '>']);
        if path.is_empty() || path.len() > 512 || path.contains("://") {
            continue;
        }
        let path = percent_encoding::percent_decode_str(path)
            .decode_utf8_lossy()
            .into_owned();
        let targets = if &parts[1] == "!" {
            &mut embeds
        } else {
            &mut links
        };
        targets.push(Value::String(path));
    }
    fields.insert("links".into(), Value::Array(links));
    fields.insert("embeds".into(), Value::Array(embeds));
}
