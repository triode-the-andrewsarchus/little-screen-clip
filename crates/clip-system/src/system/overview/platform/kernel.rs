use super::*;
use crate::system::{kernel_state, model::Value};

const LOCKDOWN: &str = "Kernel lockdown selection";
const MODULES: &str = "Kernel-reported security modules";
const WAITING: &str = "Outstanding userspace requests";
const LIMIT: &str = "Background request limit";
const THRESHOLD: &str = "Congestion threshold";
const CONNECTION: &str = "Connection identifier";
const INVENTORY: &str = "Interface directory inventory";

pub(super) fn headline(doc: &Document, fs: Filesystem) -> String {
    match fs {
        Filesystem::FuseControl if doc.reading(CONNECTION).is_some() => format!(
            "FUSE connection {} · Request snapshot",
            doc.reading(CONNECTION).unwrap_or_default()
        ),
        Filesystem::Trace if settings(doc, fs).next().is_some() => {
            "tracefs · Tracer and buffer settings".into()
        }
        Filesystem::Security if settings(doc, fs).next().is_some() => {
            "securityfs · Lockdown and security modules".into()
        }
        Filesystem::Bpf => "bpffs · Pinned objects · Metadata only".into(),
        Filesystem::Pstore => "pstore · Crash and firmware records · Metadata only".into(),
        Filesystem::Debug => "debugfs · Driver interfaces · Metadata only".into(),
        Filesystem::Binder => "binderfs · Binder devices · Metadata only".into(),
        Filesystem::Config => "configfs · Object directories · Metadata only".into(),
        Filesystem::ResourceControl => "resctrl · Resource groups · Metadata only".into(),
        _ => format!("{fs} · Metadata only"),
    }
}

fn settings(doc: &Document, fs: Filesystem) -> impl Iterator<Item = &Fact> {
    let root = doc
        .observed_fact("Passive inspection policy")
        .map(|f| f.source.as_path());
    doc.facts.iter().filter(move |f| {
        !f.interface
            && f.source.parent() == root
            && (!f.retained || f.outcome != Outcome::Observed)
            && kernel_state::approved(&f.source, fs)
    })
}

fn directory_count(doc: &Document) -> Option<String> {
    let tree = doc.topology.as_ref().filter(|t| !t.retained)?;
    let count = tree.nodes.len().saturating_sub(1);
    Some(match tree.coverage {
        Outcome::Observed => format!("{count} listed"),
        Outcome::Truncated => format!("{count} listed · Partial"),
        _ => "Unavailable".into(),
    })
}

/// The sampled types and the directory links have different limits. A list of
/// 16 links may describe only part of a larger set of observed directories.
fn entry_types(doc: &Document) -> Option<Vec<(&'static str, String)>> {
    let tree = doc.topology.as_ref()?;
    if tree.retained || tree.nodes.first()?.path != doc.path {
        return None;
    }
    let counts = tree.entry_types.as_ref()?;
    let mut fields = vec![
        ("Subdirectories", counts.directories.to_string()),
        ("Regular files", counts.files.to_string()),
        ("Symbolic links", counts.links.to_string()),
    ];
    for (label, count) in [
        ("Other types", counts.other),
        ("Unknown types", counts.unknown),
    ] {
        if count > 0 {
            fields.push((label, count.to_string()));
        }
    }
    Some(fields)
}

impl Fact {
    /// The order in securityfs is also the order in which hooks are checked.
    pub(in crate::system) fn security_modules(&self) -> Option<impl Iterator<Item = &str>> {
        if self.label != MODULES || self.retained || self.outcome != Outcome::Observed {
            return None;
        }
        Some(
            self.value
                .as_deref()?
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        )
    }

    pub(in crate::system::overview) fn lockdown_explanation(&self) -> Option<&'static str> {
        if self.label != LOCKDOWN || self.retained || self.outcome != Outcome::Observed {
            return None;
        }
        match self.current_value() {
            "none" => Some("Kernel lockdown is off. Other security checks can still apply."),
            "integrity" => {
                Some("Integrity mode restricts features that could modify the running kernel.")
            }
            "confidentiality" => Some(
                "Confidentiality mode adds limits on reading protected kernel data to the restrictions of integrity mode.",
            ),
            _ => None,
        }
    }
}

pub(super) fn readings(doc: &Document, fs: Filesystem) -> Vec<(&'static str, String)> {
    let keys: &[(&str, &str)] = match fs {
        Filesystem::Security => &[("Lockdown", LOCKDOWN), ("Security modules", MODULES)],
        Filesystem::Trace => &[
            ("Recording", "Ring-buffer recording"),
            ("Tracer", "Configured tracer"),
            ("Clock", "Selected trace clock"),
        ],
        Filesystem::FuseControl => &[
            ("Outstanding requests", WAITING),
            ("Congestion threshold", THRESHOLD),
            ("Background limit", LIMIT),
        ],
        _ => &[],
    };
    let mut items = Vec::new();
    for &(label, key) in keys {
        if let Some(fact) = doc.observed_fact(key) {
            let value = if let Some(modules) = fact.security_modules() {
                format!("{} reported", modules.count())
            } else {
                fact.current_value().into()
            };
            items.push((label, value));
        }
    }
    if items.is_empty() && settings(doc, fs).next().is_some() {
        let total = settings(doc, fs).count();
        let observed = settings(doc, fs)
            .filter(|f| f.outcome == Outcome::Observed)
            .count();
        items.push(("Attributes", format!("{observed} of {total} read")));
    }
    if doc.reading(CONNECTION).is_none()
        && let Some(count) = directory_count(doc)
    {
        if items.is_empty()
            && let Some(sample) = entry_types(doc)
        {
            items.extend(sample);
        } else {
            items.push(("Subdirectories", count));
        }
    }
    if let Some(permissions) = doc.observed_fact("Permissions") {
        items.push((
            "Mode",
            format!(
                "{}  {}",
                permissions.display_value(),
                permissions.mode_bits().unwrap_or_default()
            ),
        ));
    }
    if let Some(owner) = doc.reading("Owner") {
        items.push(("Owner · UID:GID", owner.into()));
    }
    items
}

/// Show the unsuccessful checks once per reason and keep the individual errors
/// available by selecting a field. A retained value is never a fresh reading.
fn gaps(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut groups: Vec<(&Outcome, Vec<&str>)> = Vec::new();
    for f in doc
        .facts
        .iter()
        .filter(|f| !f.interface && !matches!(f.outcome, Outcome::Observed | Outcome::NotRequested))
    {
        if let Some((_, labels)) = groups
            .iter_mut()
            .find(|(outcome, _)| **outcome == f.outcome)
        {
            labels.push(&f.label);
        } else {
            groups.push((&f.outcome, vec![&f.label]));
        }
    }
    for (status, labels) in groups {
        let count = labels.len();
        let suffix = if count == 1 { "check" } else { "checks" };
        ui.colored_label(
            c.warning,
            egui::RichText::new(format!("{status} · {count} {suffix}")).strong(),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.;
            for label in labels {
                if ui
                    .link(label)
                    .on_hover_text("Show the individual check in Fields")
                    .clicked()
                {
                    focus.query = label.into();
                }
            }
        });
    }
}

fn security(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if let Some(fact) = doc.observed_fact(LOCKDOWN) {
        field(ui, c, focus, LOCKDOWN, fact.current_value(), LOCKDOWN);
        if let Some(note) = fact.lockdown_explanation() {
            ui.weak(note);
        }
        if let Some(Value::Selection { available, .. }) = &fact.semantic
            && !available.is_empty()
        {
            ui.colored_label(
                c.text_secondary,
                format!("Available modes · {}", available.join(" · ")),
            );
        }
    }
    if let Some(fact) = doc.observed_fact(MODULES) {
        ui.strong(MODULES);
        fact.check_order(ui, c, focus);
    }
}

fn connection(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if let Some(id) = doc.reading(CONNECTION) {
        field(ui, c, focus, CONNECTION, id, CONNECTION);
    }
    if let Some(waiting) = doc.reading(WAITING) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(waiting);
            ui.label(WAITING);
        });
    }
    if doc.reading(THRESHOLD).is_some() || doc.reading(LIMIT).is_some() {
        ui.separator();
        ui.strong("Background request settings");
        if let (Some(threshold), Some(limit)) = (doc.reading(THRESHOLD), doc.reading(LIMIT))
            && ui.available_width() >= 400.
        {
            visual::metrics(
                ui,
                c,
                focus,
                &[(THRESHOLD, threshold, THRESHOLD), (LIMIT, limit, LIMIT)],
            );
        } else {
            for key in [THRESHOLD, LIMIT] {
                if let Some(value) = doc.reading(key) {
                    field(ui, c, focus, key, value, key);
                }
            }
        }
        ui.colored_label(c.text_secondary,"The threshold and limit apply to background requests. The outstanding count alone cannot show how close the connection is to either setting.");
    }
}

fn directory(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, fs: Filesystem) {
    if doc.reading(CONNECTION).is_some() {
        return;
    }
    if doc
        .facts
        .iter()
        .any(|f| f.label == INVENTORY && !f.retained)
    {
        ui.weak("No directory listing. The number and types of entries are unknown.");
        return;
    }
    let Some(count) = directory_count(doc) else {
        return;
    };
    if settings(doc, fs).next().is_none()
        && let Some(sample) = entry_types(doc)
    {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Directory sample");
            ui.weak("One level · up to 128 entries");
        });
        let metrics = sample
            .iter()
            .map(|(label, value)| (*label, value.as_str(), "Inventory coverage"))
            .collect::<Vec<_>>();
        visual::metrics(ui, c, focus, &metrics);
        field(
            ui,
            c,
            focus,
            "Directory links",
            &count,
            "Inventory coverage",
        );
    } else {
        field(
            ui,
            c,
            focus,
            "Immediate subdirectories",
            &count,
            "Inventory coverage",
        );
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    fs: Filesystem,
) {
    visual::panel(ui, c, |ui| {
        if fs != Filesystem::FuseControl || doc.reading(CONNECTION).is_none() {
            ui.strong(headline(doc, fs));
        }
        match fs {
            Filesystem::Security => security(ui, doc, c, focus),
            Filesystem::Trace => {
                for f in settings(doc, fs).filter(|f| f.outcome == Outcome::Observed) {
                    field(ui, c, focus, &f.label, f.current_value(), &f.label);
                }
            }
            Filesystem::FuseControl => connection(ui, doc, c, focus),
            _ => {}
        }
        gaps(ui, doc, c, focus);
        directory(ui, doc, c, focus, fs);
    });
    ui.add_space(4.);
    super::super::attributes::permissions(ui, doc, c, focus);
    if let Some(mut policy) = doc.reading("Passive inspection policy") {
        if fs == Filesystem::Trace
            && settings(doc, fs).any(|f| {
                f.label == "Ring-buffer recording" && f.outcome == Outcome::PermissionDenied
            })
        {
            policy = "The mode and owner describe directory access only. Recording state remains unknown. Trace streams and buffers stay unread.";
        }
        ui.add_space(6.);
        ui.colored_label(c.text_secondary, policy);
    }
}
