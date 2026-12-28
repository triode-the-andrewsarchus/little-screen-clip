//! A checked location can explain an entry without opening its contents.
use super::{
    Document, Filesystem, Focus, Kind, Outcome, WorkbenchColors, attributes, peripherals::pairs,
    visual,
};
use crate::system::{Relation, proc_reports::block};
use egui::{Rect, Ui};
use std::path::Path;

fn topic(doc: &Document) -> Option<&'static str> {
    if doc.report_guide().is_some()
        || doc
            .facts
            .iter()
            .any(|f| !f.interface && f.outcome != Outcome::NotRequested)
    {
        return None;
    }
    if let Some(name) = doc.proc_topic() {
        return Some(name);
    }
    // Only claim a metadata-only inspection when that is the actual policy.
    if !doc.facts.iter().any(|f| {
        f.label == "Attribute policy"
            && f.source == doc.path
            && !f.retained
            && f.outcome == Outcome::NotRequested
    }) {
        return None;
    }
    match doc.kind {
        Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        } => Some("Kernel object attribute"),
        Kind::Kernel {
            filesystem: Filesystem::Proc,
        } => Some("Kernel report"),
        _ => None,
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(format!("{} · metadata only", topic(doc)?))
}

/// Short answers available from other reports on this procfs mount. The
/// relation itself is supplied by the worker and checked again on activation.
fn alternatives(doc: &Document) -> impl Iterator<Item = (&Relation, &'static str)> {
    doc.relations.iter().filter_map(|link| {
        let source = doc.interface_context?;
        let target = link.context?;
        if !link.system
            || link.directory
            || link.identity.is_none()
            || target.kind != source.kind
            || !source.object.same_hierarchy_mount(target.object)
        {
            return None;
        }
        let hint = match link.target.to_str()? {
            "/proc/meminfo" => "RAM and free swap",
            "/proc/pressure/memory" => "Memory stalls",
            "/proc/pressure/cpu" => "CPU wait time",
            "/proc/stat" => "Interrupt time",
            "/proc/uptime" => "Estimated boot time",
            "/proc/version" => "Release and build",
            block::IO => "Read and write rates",
            block::PARTITIONS => "Device sizes",
            _ => return None,
        };
        Some((link, hint))
    })
}

fn explorer(doc: &Document) -> Option<&Relation> {
    doc.relations.iter().find(|r| {
        r.system
            && r.directory
            && r.identity.is_some()
            && r.context.is_some()
            && r.target.starts_with("/sys")
            && r.label != "Kernel object"
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    if topic(doc).is_none() {
        return false;
    }
    let mut values = alternatives(doc)
        .map(|(r, hint)| (hint, format!("→ {}", r.label)))
        .collect::<Vec<_>>();
    if values.is_empty()
        && let Some(name) = doc.path.file_name()
    {
        values.push((
            if doc.interface_directory {
                "Directory"
            } else {
                "Entry"
            },
            name.to_string_lossy().into_owned(),
        ));
    }
    if let Some(mode) = doc.interface_fact("Permissions") {
        values.push((
            "Mode",
            format!(
                "{}   {}",
                mode.display_value(),
                mode.mode_bits().unwrap_or_default()
            ),
        ));
    }
    if let Some(owner) = doc.interface_fact("Owner") {
        values.push(("Owner · UID:GID", owner.display_value().into()));
    }
    if let Some(r) = explorer(doc) {
        values.push(("Related", r.label.trim_start_matches("Explore ").to_owned()));
    }
    pairs(ui, rect, c, values)
}

fn purpose(doc: &Document) -> Option<&'static str> {
    if doc.kind
        != (Kind::Kernel {
            filesystem: Filesystem::Proc,
        })
    {
        return Some(
            "Files shows this attribute’s location and permissions. Its containing object can have more settings and relationships.",
        );
    }
    if doc.path.starts_with("/proc/sys") {
        return Some(
            "These entries expose runtime settings through sysctl. Files leaves their values unread.",
        );
    }
    Some(match doc.path.to_str()? {
        "/proc/cmdline" => {
            "These parameters were supplied at boot. They can include private configuration."
        }
        "/proc/vmstat" | "/proc/buddyinfo" | "/proc/zoneinfo" => {
            "These counters describe how the kernel manages pages. The NUMA view groups memory and CPUs by node."
        }
        "/proc/interrupts" | "/proc/softirqs" => {
            "These counts cover individual processors. CPU activity shows how much time went into handling interrupts."
        }
        "/proc/swaps" => {
            "The memory report shows total and free swap space without listing backing paths."
        }
        "/proc/mdstat" => {
            "Software RAID combines devices into arrays. A device’s size and activity alone cannot tell you whether the array is healthy."
        }
        "/proc/kmsg" => {
            "A stream of kernel messages can contain sensitive records. Opening a stream may consume messages."
        }
        "/proc/kallsyms" | "/proc/kcore" | "/proc/iomem" | "/proc/ioports" => {
            "This interface can describe kernel memory or hardware addresses. The preview is limited to file metadata."
        }
        _ => return None,
    })
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(subject) = topic(doc) else {
        return false;
    };
    visual::panel(ui, c, |ui| {
        ui.heading(subject);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Metadata only");
            if !doc.interface_directory {
                ui.weak("Contents were not read");
            }
        });
        if let Some(hint) = purpose(doc) {
            ui.label(hint);
        }
        let options: Vec<_> = alternatives(doc).collect();
        let columns = if ui.available_width() >= 370. { 2 } else { 1 };
        for row in options.chunks(columns) {
            ui.separator();
            ui.columns(row.len(), |cells| {
                for (cell, (link, hint)) in cells.iter_mut().zip(row) {
                    cell.colored_label(c.text_secondary, *hint);
                    focus.link(cell, doc, &link.target, &link.label);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            if let Some(entry) = doc.containing_object() {
                let parent = &entry.target;
                let label = if parent == Path::new("/proc") {
                    "Explore kernel reports".into()
                } else {
                    format!(
                        "Inspect {}",
                        parent.file_name().unwrap_or_default().to_string_lossy()
                    )
                };
                focus.link(ui, doc, parent, &label);
            }
            if let Some(r) = explorer(doc) {
                focus.link(ui, doc, &r.target, &r.label);
            }
        });
    });
    attributes::permissions(ui, doc, c, focus);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Fact, overview::testing, worker};
    use egui_kittest::kittest::Queryable;

    #[test]
    fn protected_entries_offer_only_observed_parents_and_respect_the_file_mode() {
        let mut doc = worker::interface(Path::new("/proc/cmdline")).unwrap();
        for width in [272., 840.] {
            let mut h = testing::panel(&doc, width);
            h.run();
            h.get_by_label("Kernel boot parameters");
            h.get_by_label("Contents were not read");
            h.get_by_label("Explore kernel reports").click();
            h.run();
            assert_eq!(
                h.state().inspect.as_ref().unwrap().target,
                Path::new("/proc")
            );
        }
        doc.interface_context = None;
        let mut h = testing::panel(&doc, 286.);
        h.run();
        assert!(h.query_by_label("Explore kernel reports").is_none());
        h.get_by_label_contains("Inspect Group").click();
        h.run();
        assert_eq!(h.state().query, "Permissions");
    }

    #[test]
    fn related_reports_describe_the_destination_and_require_its_mounted_identity() {
        let mut doc = worker::interface(Path::new("/proc/cmdline")).unwrap();
        assert!(!crate::system::proc_reports::collect(&mut doc));
        for frame in testing::strips([210., 324., 802.], |ui, rect, c, _| {
            assert!(strip(ui, rect, &doc, c));
        }) {
            assert!(frame.labels.iter().any(|s| s.contains("System uptime")));
        }
        for width in [253., 855.] {
            let mut h = testing::panel(&doc, width);
            h.run();
            h.get_by_label("Estimated boot time");
            h.get_by_label("Running kernel");
            h.get_by_label("System uptime").click();
            h.run();
            let link = h.state().inspect.as_ref().unwrap();
            assert_eq!(link.target, Path::new("/proc/uptime"));
            link.verify_metadata().unwrap();
        }
        doc.interface_context.as_mut().unwrap().object.mount += 1;
        let mut h = testing::panel(&doc, 310.);
        h.run();
        assert!(h.query_by_label("System uptime").is_none());
        assert!(h.query_by_label("Running kernel").is_none());
    }

    #[test]
    fn location_and_current_policy_must_match_a_metadata_view() {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        assert!(topic(&doc).is_none());
        doc.path = "/proc/sys/kernel/hostname".into();
        assert_eq!(topic(&doc), Some("Core kernel settings"));
        doc.facts
            .push(Fact::text("Features", "observed", doc.path.clone()));
        assert!(topic(&doc).is_none());
        doc.facts.pop();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        assert_eq!(topic(&doc), None);
        doc.path = "/sys/kernel/unknown".into();
        let mut policy = Fact::text("Attribute policy", "Unknown", doc.path.clone());
        policy.outcome = Outcome::NotRequested;
        doc.facts = vec![policy];
        assert_eq!(topic(&doc), Some("Kernel object attribute"));
        for frame in testing::strips([150., 280., 680.], |ui, rect, c, _| {
            assert!(strip(ui, rect, &doc, c));
        }) {
            assert!(frame.labels.iter().any(|s| s == "unknown"));
        }
        doc.facts[0].retained = true;
        assert!(topic(&doc).is_none());
        doc.facts[0].retained = false;
        doc.path = "/sys/kernel/other".into();
        assert!(topic(&doc).is_none());
    }
}
