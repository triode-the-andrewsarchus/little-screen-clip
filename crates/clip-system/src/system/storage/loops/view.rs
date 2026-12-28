//! Presentation of the bounded loop scan. Never re-resolve a path while drawing.
use super::{CHECKS, COVERAGE, ENTRIES, FAILED, LOOPS, MATCHES, MAX_ENTRIES, MAX_MATCHES, is_loop};
use crate::system::{
    Document,
    model::{Fact, Outcome, Value},
    overview::{Focus, visual},
    storage::{Storage, bytes},
    strip::draw_fields,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::kernel_interface::Kind;

fn coverage(doc: &Document) -> Option<&Fact> {
    if doc.kind != Kind::Content || doc.interface_directory {
        return None;
    }
    doc.facts
        .iter()
        .find(|f| f.label == COVERAGE && !f.retained)
}

fn count(doc: &Document, coverage: &Fact, key: &str) -> Option<u64> {
    let field = doc.observed_fact(key)?;
    if field.source != coverage.source
        || field.observed_generation != coverage.observed_generation
        || field.origin != "loop inventory"
    {
        return None;
    }
    field.unsigned_value()
}

pub(in crate::system) fn headline(doc: &Document) -> Option<String> {
    if let Some(disk) = doc.storage.as_ref().filter(|s| loop_device(s))
        && doc.verified_backing().is_some()
    {
        return Some(disk.summary());
    }
    let source = coverage(doc)?;
    let matches = count(doc, source, MATCHES)?;
    Some(format!(
        "Loop associations · Matches {matches} · {}",
        source.outcome
    ))
}

pub(in crate::system) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    c: WorkbenchColors,
) -> bool {
    if let Some(source) = coverage(doc) {
        let cells: Vec<_> = [
            (MATCHES, "Matches"),
            (CHECKS, "Backing checks"),
            (LOOPS, "Loop entries"),
            (FAILED, "Unresolved"),
        ]
        .into_iter()
        .filter_map(|(key, name)| {
            Some((name, count(doc, source, key)?.to_string(), c.text_primary))
        })
        .collect();
        draw_fields(ui, rect, &cells, c);
        return !cells.is_empty();
    }
    let Some(storage) = doc.storage.as_ref().filter(|s| loop_device(s)) else {
        return false;
    };
    let mut cells = Vec::new();
    if let Some(link) = doc.verified_backing() {
        let name = link
            .backing
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        cells.push(("Backing file", name.into_owned(), c.text_primary));
        if let Some((start, _)) = extent(doc, storage, link.sequence) {
            cells.push(("Offset", bytes(start), c.text_primary));
        }
    } else if storage.backing.is_some() {
        let reason = doc.relations.iter().find_map(|r| r.attachment_warning(doc));
        cells.push((
            "Loop backing",
            reason.unwrap_or("Unverified").into(),
            c.warning,
        ));
    } else {
        cells.push(("Block device", storage.name.clone(), c.text_primary));
    }
    for key in ["Disk sequence", "Read only", "Device number"] {
        if let Some(fact) = doc.observed_fact(key) {
            cells.push((key, fact.display_value().to_owned(), c.text_primary));
        }
    }
    draw_fields(ui, rect, &cells, c);
    true
}

pub(in crate::system) fn file(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(source) = coverage(doc) else {
        return false;
    };
    let read = |key| count(doc, source, key);
    let totals = [read(ENTRIES), read(LOOPS), read(CHECKS), read(MATCHES)];
    visual::panel(ui, c, |ui| {
        let file = doc.path.file_name().unwrap_or_default().to_string_lossy();
        ui.heading(file);
        if let [Some(seen), Some(loops), Some(checks), Some(matches)] = totals {
            match matches {
                0 => {
                    ui.strong("No matching attachment observed");
                }
                1 => {
                    ui.strong("One matching attachment observed");
                }
                _ => {
                    ui.strong(format!("{matches} matching attachments observed"));
                }
            }
            for relation in &doc.relations {
                let Some(link) = relation.loop_association.as_ref().filter(|a| {
                    a.backing == doc.path && relation.attachment_warning(doc).is_none()
                }) else {
                    continue;
                };
                ui.horizontal_wrapped(|ui| {
                    focus.link(ui, doc, &relation.target, &relation.label);
                    ui.label(format!("Disk sequence · {}", link.sequence));
                });
            }
            visual::metrics(
                ui,
                c,
                focus,
                &[
                    ("Block entries", &seen.to_string(), ENTRIES),
                    ("Loop entries", &loops.to_string(), LOOPS),
                    ("Backing checks", &checks.to_string(), CHECKS),
                    ("Matches", &matches.to_string(), MATCHES),
                ],
            );
            if loops == 0 {
                ui.label("No loop registrations were visible among the scanned entries.");
            } else if loops > checks {
                ui.label(format!(
                    "{} loop entries had no visible control directory.",
                    loops - checks
                ));
            }
            if let Some(failed) = read(FAILED).filter(|n| *n > 0) {
                ui.colored_label(
                    c.warning,
                    format!("{failed} backing checks were inconclusive."),
                );
            }
        }
        if source.outcome != Outcome::Observed {
            ui.colored_label(c.warning, format!("Partial scan · {}", source.outcome));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.link(COVERAGE).clicked() {
                focus.query = COVERAGE.into();
            }
            ui.weak(source.source.to_string_lossy());
        });
        ui.small(format!("This scan checks file identity and disk sequence. It covers up to {MAX_ENTRIES} block entries and {MAX_MATCHES} matches. Attachments can change or be hidden in this view."));
    });
    true
}

fn loop_device(storage: &Storage) -> bool {
    !storage.retained
        && is_loop(&storage.disk)
        && matches!(
            storage.class.as_str(),
            "Unattached loop device" | "Loop device"
        )
}

/// End offsets describe this mapping, never the size of the backing object.
fn extent(doc: &Document, storage: &Storage, sequence: u64) -> Option<(u64, u64)> {
    let id = doc.observed_attribute(&storage.disk, "diskseq")?;
    let size = doc.observed_attribute(&storage.disk, "size")?;
    let offset = doc.observed_attribute(&storage.disk.join("loop"), "offset")?;
    if id.unsigned_value()? != sequence
        || id.observed_generation != size.observed_generation
        || size.observed_generation != offset.observed_generation
        || storage.capacity != size.unsigned_value()
        || !matches!(&offset.semantic, Some(Value::Measurement { unit, .. }) if unit == "bytes")
    {
        return None;
    }
    // The original integer is exact even for byte offsets not representable in f64.
    let start = offset.raw.as_deref()?.parse::<u64>().ok()?;
    let length = storage.capacity.filter(|n| *n > 0)?;
    Some((start, start.checked_add(length)?))
}

pub(in crate::system) fn device(
    ui: &mut Ui,
    doc: &Document,
    storage: &Storage,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    if !loop_device(storage) {
        return false;
    }
    ui.strong("Loop backing");
    if let Some(path) = &storage.backing {
        if let Some(link) = doc.verified_backing() {
            focus.link(ui, doc, path, &path.to_string_lossy());
            if let Some((start, end)) = extent(doc, storage, link.sequence) {
                visual::distribution(
                    ui,
                    &[
                        ("Offset", start as f64, &bytes(start), c.border),
                        (
                            "Mapped",
                            (end - start) as f64,
                            &bytes(end - start),
                            c.accent,
                        ),
                    ],
                );
                ui.small(format!("Backing bytes {start} to {end} (exclusive). The backing file may extend further."));
            }
        } else {
            ui.colored_label(
                c.warning,
                "Attachment unverified. Refresh to check the mapping.",
            );
            ui.label(format!("Reported backing path · {}", path.display()));
        }
    } else if storage.class == "Unattached loop device" {
        ui.label("No backing file was reported and the observed capacity is zero.");
    } else {
        ui.label("Backing file unavailable. Attachment state is unknown.");
    }
    let values: Vec<_> = [
        ("Disk sequence", "Disk sequence"),
        ("Offset", "Backing offset"),
        ("Reported limit", "Size limit"),
        ("Autoclear", "Autoclear"),
        ("Direct I/O", "Direct I/O"),
        ("Partition scan", "Partition scanning"),
    ]
    .into_iter()
    .filter_map(|(label, key)| Some((label, doc.observed_fact(key)?.display_value(), key)))
    .collect();
    visual::metrics(ui, c, focus, &values);
    for mount in storage.mounts.iter().take(8) {
        ui.label(format!("{} · {}", mount.filesystem, mount.target.display()));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{
        retained_provenance_fixture,
        storage::{loops::tests::mapping_facts, tests::storage},
    };
    use std::path::Path;

    #[test]
    fn mapping_needs_consistent_offset_capacity_and_disk_sequence() {
        let mut doc = retained_provenance_fixture();
        let root = Path::new("/fixture/loop7");
        let disk = storage(root);
        doc.facts = mapping_facts(root, 7);
        assert_eq!(extent(&doc, &disk, 7), Some((4096, 516096)));
        assert_eq!(extent(&doc, &disk, 8), None);
        doc.facts[0].retained = true;
        assert_eq!(extent(&doc, &disk, 7), None);
        doc.facts[0].retained = false;
        doc.facts[1].observed_generation = Some(3);
        assert_eq!(extent(&doc, &disk, 7), None);
        doc.facts[1].observed_generation = None;
        doc.facts[0].raw = Some(u64::MAX.to_string());
        assert_eq!(extent(&doc, &disk, 7), None);
        doc.facts[0].raw = Some("0".into());
        doc.facts[2].semantic = Some(Value::Integer(1024));
        assert_eq!(extent(&doc, &disk, 7), None);
    }
}
