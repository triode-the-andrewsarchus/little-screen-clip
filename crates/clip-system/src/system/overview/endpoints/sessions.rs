use super::*;
use std::{collections::BTreeMap, path::Path};

const ALLOCATION: &str = "Virtual-console allocation";
const COVERAGE: &str = "Process scan coverage";

struct Member<'a> {
    pid: u32,
    start: u64,
    name: &'a str,
    session: i32,
    group: i32,
    foreground: i32,
    target: Option<&'a Path>,
}

/// A matching device number on a separate devpts mount is only a candidate.
/// An open descriptor is a separate observation, never proof of control.
fn members(doc: &Document, number: Option<u8>) -> impl Iterator<Item = Member<'_>> {
    let stale_alias = number == Some(0) && terminal::observed_active(doc).is_none();
    doc.facts.iter().filter_map(move |f| {
        let Value::Terminal {
            pid,
            name,
            start,
            session,
            group,
            foreground,
            verified: observed,
        } = f.semantic.as_ref()?
        else {
            return None;
        };
        if f.retained
            || f.outcome != Outcome::Observed
            || stale_alias
            || *observed != number.is_some()
            || f.source != Path::new(&format!("/proc/{pid}/stat"))
        {
            return None;
        }
        // Match the first system relation just as Focus::link does. Never
        // navigate to a process whose PID has been reused since this sample.
        let path = f.source.parent()?;
        let target = doc
            .relations
            .iter()
            .find(|r| r.system && r.target == path)
            .filter(|r| r.process_start == Some(*start))
            .map(|r| r.target.as_path());
        Some(Member {
            pid: *pid,
            start: *start,
            name,
            session: *session,
            group: *group,
            foreground: *foreground,
            target,
        })
    })
}

fn allocation(doc: &Document, number: u8) -> Option<u8> {
    let selected = if number == 0 {
        terminal::observed_active(doc)?
    } else {
        number
    };
    let Value::Integer(registered) = doc.observed_fact(ALLOCATION)?.semantic.as_ref()? else {
        return None;
    };
    (*registered == i128::from(selected)).then_some(selected)
}

fn coverage(doc: &Document) -> Option<String> {
    let fact = doc
        .facts
        .iter()
        .find(|f| f.label == COVERAGE || f.label == "Process associations")?;
    Some(if fact.retained {
        "Last scan".into()
    } else if fact.outcome == Outcome::NotRequested {
        "Pending".into()
    } else {
        fact.outcome.to_string()
    })
}

pub(super) fn readings(doc: &Document, number: Option<u8>) -> Vec<(&'static str, String)> {
    let mut values = Vec::new();
    if let Some(vt) = number {
        let state = allocation(doc, vt)
            .map(|v| format!("tty{v} allocated"))
            .unwrap_or_else(|| "Unknown".into());
        values.push(("Allocation", state));
    }
    let count = members(doc, number).count();
    if count > 0 {
        values.push((
            if number.is_some() {
                "Linked processes"
            } else {
                "Candidates"
            },
            count.to_string(),
        ));
    }
    if let Some(scope) = coverage(doc) {
        values.push(("Process scan", scope));
    }
    values
}

fn virtual_console(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, number: u8) {
    visual::panel(ui, c, |ui| {
        ui.strong("Virtual-console activity");
        ui.heading(headline(doc).unwrap_or_default());
        let state = allocation(doc, number)
            .map(|n| format!("tty{n} · allocated console"))
            .unwrap_or_else(|| "Unknown".into());
        ui.horizontal_wrapped(|ui| {
            if ui
                .link(ALLOCATION)
                .on_hover_text("Show the kernel VC registration in Fields")
                .clicked()
            {
                focus.query = ALLOCATION.into();
            }
            ui.label(state);
        });
        ui.colored_label(
            c.text_secondary,
            "An inactive console can remain allocated. No screen contents were read.",
        );
    });
}

fn process_link(ui: &mut Ui, doc: &Document, focus: &mut Focus, member: &Member<'_>) {
    let mut caption = format!(
        "{} · PID {}",
        member.name.replace(char::is_control, "�"),
        member.pid
    );
    if i64::from(member.pid) == i64::from(member.session) {
        caption.push_str(" · Session leader");
    }
    if let Some(path) = member.target {
        // A refreshed row at this same list position can name a new process.
        ui.push_id(
            (
                &doc.identity,
                doc.namespace.mount,
                doc.namespace.pid,
                doc.generation,
                member.pid,
                member.start,
            ),
            |ui| {
                focus.link(ui, doc, path, &caption);
            },
        );
    } else {
        ui.label(caption);
    }
}

fn session(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    rows: &[Member<'_>],
) {
    let first = &rows[0];
    let mut groups: BTreeMap<i32, Vec<&Member<'_>>> = BTreeMap::new();
    if first.foreground > 0 {
        groups.entry(first.foreground).or_default();
    }
    for member in rows {
        groups.entry(member.group).or_default().push(member);
    }
    let mut y = ui
        .strong(format!("Session {}", first.session))
        .rect
        .bottom();
    if first.foreground <= 0 {
        ui.colored_label(c.text_secondary, "Foreground group unreported");
    }
    for (id, members) in groups {
        branch(ui, c, &mut y, None, |ui| {
            let role = if id > 0 && id == first.foreground {
                "Foreground group"
            } else {
                "Process group"
            };
            ui.strong(format!("{role} {id}"));
            if members.is_empty() {
                ui.colored_label(c.text_secondary, "No members in this scan.");
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.;
                for member in members {
                    process_link(ui, doc, focus, member);
                }
            });
        });
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    number: Option<u8>,
) {
    if let Some(number) = number {
        virtual_console(ui, doc, c, focus, number);
        ui.add_space(4.);
    }
    let mut groups = BTreeMap::new();
    for member in members(doc, number) {
        groups
            .entry((member.session, member.foreground))
            .or_insert_with(Vec::new)
            .push(member);
    }
    visual::panel(ui, c, |ui| {
        if number.is_some() {
            ui.strong("Observed terminal relationships");
        } else {
            ui.strong("Possible terminal relationships");
            ui.colored_label(c.warning, "Candidate only · devpts instance unverified");
            ui.label("Terminal numbers can repeat across devpts mounts. An open descriptor can confirm access to this node while the controlling terminal remains uncertain.");
        }
        if let Some(scope) = coverage(doc)
            && ui
                .link(format!("Process scan · {scope}"))
                .on_hover_text("Show scan coverage in Fields")
                .clicked()
        {
            focus.query = "Process".into();
        }
        if groups.is_empty() {
            ui.colored_label(
                c.text_secondary,
                "No current session links to display. An incomplete scan can miss processes.",
            );
        }
        for rows in groups.values() {
            ui.separator();
            session(ui, doc, c, focus, rows);
        }
    });
    ownership(ui, doc, c, focus);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Relation, model::Fact, overview::peripherals::tests::assert_layout};

    fn node(major: u32, minor: u32) -> Document {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.path = "/fixture/alias".into();
        doc.kind = Kind::Character { major, minor };
        doc.interface_directory = false;
        doc.relations.clear();
        doc.facts = [
            ("Permissions", "0620"),
            ("Owner", "1000:5"),
            ("Access", "Unverified"),
        ]
        .into_iter()
        .map(|(key, value)| {
            let mut f = Fact::text(key, value, doc.path.clone());
            f.interface = true;
            f
        })
        .collect();
        crate::system::pseudo::describe(&mut doc);
        crate::system::console::describe(&mut doc);
        doc
    }

    #[test]
    fn character_contracts_are_passive_and_fit_both_themes() {
        for (major, minor) in [
            (1, 3),
            (1, 5),
            (1, 7),
            (1, 8),
            (1, 9),
            (1, 11),
            (4, 0),
            (5, 1),
            (7, 0),
            (7, 65),
            (7, 130),
            (136, 2),
        ] {
            assert_layout(
                &node(major, minor),
                super::super::strip,
                super::super::inspector,
            );
        }
        let mut fake = node(1, 3);
        fake.kind = Kind::Block { major: 1, minor: 3 };
        assert!(headline(&fake).is_none());
    }

    #[test]
    fn process_links_require_current_stat_identity_and_matching_scope() {
        let mut doc = node(136, 9);
        let mut fact = Fact::text(
            "Possible terminal relationships · PID 41",
            "unparsed text",
            "/proc/41/stat".into(),
        );
        fact.semantic = Some(Value::Terminal {
            pid: 41,
            name: "example".into(),
            start: 1234,
            session: 41,
            group: 41,
            foreground: 41,
            verified: false,
        });
        doc.facts.insert(0, fact);
        doc.relations.push(Relation {
            label: "process".into(),
            target: "/proc/41".into(),
            system: true,
            directory: true,
            process_start: Some(1235),
            identity: None,
            context: None,
            loop_association: None,
            cgroup_hierarchy: None,
        });
        assert!(members(&doc, None).next().unwrap().target.is_none());
        doc.relations[0].process_start = Some(1234);
        assert_eq!(
            members(&doc, None).next().unwrap().target,
            Some(Path::new("/proc/41"))
        );
        assert!(members(&doc, Some(1)).next().is_none());
        assert_layout(&doc, super::super::strip, super::super::inspector);
        doc.facts[0].retained = true;
        assert!(members(&doc, None).next().is_none());
        doc.facts[0].retained = false;
        doc.facts[0].source = "/proc/42/stat".into();
        assert!(members(&doc, None).next().is_none());
    }

    #[test]
    fn current_console_does_not_adopt_another_vts_allocation() {
        let mut doc = node(4, 0);
        let mut active = Fact::text(
            "Virtual-console activity",
            "tty1",
            "/sys/class/tty/tty0/active".into(),
        );
        active.semantic = Some(Value::Integer(1));
        let mut registered = Fact::text(ALLOCATION, "tty2", "/sys/class/vc/vcs2/dev".into());
        registered.semantic = Some(Value::Integer(2));
        doc.facts = vec![active, registered];
        assert_eq!(allocation(&doc, 0), None);
        assert_eq!(allocation(&doc, 2), Some(2));
        doc.facts[1].retained = true;
        assert_eq!(allocation(&doc, 2), None);
    }
}
