//! Use just the public name, reported size, references, consumers and state.
//! No load addresses, parameters or extra fields enter a cached observation.
use super::{Document, Fact, Relation, Value, invalid};
use crate::system::model::LoadedModule;
use little_clip_core::{
    file_inventory::format_size,
    kernel_interface::{Filesystem, Kind, MountIdentity},
};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

pub(in crate::system) const PATH: &str = "/proc/modules";
const ORIGIN: &str = "procfs modules · first five columns";
const LIMIT: usize = 384;

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

/// The dependencies column uses a trailing comma and an optional marker
/// for permanent modules. Neither the marker nor the dash names a client.
fn parse_users(list: &str) -> io::Result<(Vec<String>, bool)> {
    let mut users = Vec::new();
    if list == "-" {
        return Ok((users, false));
    }
    let mut permanent = false;
    let mut seen = BTreeSet::new();
    for user in list.strip_suffix(',').unwrap_or(list).split(',') {
        if !seen.insert(user) {
            return Err(invalid());
        }
        match user {
            "[permanent]" => permanent = true,
            _ if valid_name(user) => users.push(user.to_owned()),
            _ => return Err(invalid()),
        }
    }
    Ok((users, permanent))
}

impl LoadedModule {
    pub(in crate::system) fn sysfs(&self) -> PathBuf {
        Path::new("/sys/module").join(&self.name)
    }

    pub(in crate::system) fn references(&self) -> String {
        self.refs.map_or_else(|| "—".into(), |n| n.to_string())
    }

    fn record(line: &str) -> io::Result<(Self, String)> {
        let mut columns = line.split_whitespace();
        let mut next = || columns.next().ok_or_else(invalid);
        let name = next()?;
        let size = next()?.parse::<u64>().map_err(|_| invalid())?;
        let refs = next()?;
        let clients = next()?;
        let state = next()?;
        if !valid_name(name) || !matches!(state, "Live" | "Loading" | "Unloading") {
            return Err(invalid());
        }
        let (users, permanent) = parse_users(clients)?;
        let row = Self {
            name: name.to_owned(),
            bytes: size,
            refs: if matches!(refs, "-" | "-1") {
                None
            } else {
                Some(refs.parse().map_err(|_| invalid())?)
            },
            users,
            permanent,
            state: state.into(),
        };
        Ok((row, format!("{name} {size} {refs} {clients} {state}")))
    }

    fn into_fact(self, raw: String) -> Fact {
        let mut parts = vec![
            format_size(self.bytes),
            self.state.clone(),
            format!("References {}", self.references()),
        ];
        if self.permanent {
            parts.push("Permanent".into());
        }
        if !self.users.is_empty() {
            parts.push(format!("Used by {}", self.users.join(", ")));
        }
        let mut fact = Fact::text(
            format!("{} · module", self.name),
            parts.join(" · "),
            PATH.into(),
        );
        fact.origin = ORIGIN.into();
        fact.raw = Some(raw);
        fact.semantic = Some(Value::LoadedModule(Box::new(self)));
        fact
    }
}

pub(super) fn decode(text: &str) -> io::Result<Vec<Fact>> {
    let mut facts = Vec::new();
    let mut total = 0u64;
    let mut seen = BTreeSet::new();
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        if seen.len() >= LIMIT {
            facts.push(Fact::failure(
                "Module inventory",
                PATH.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("First {LIMIT} modules shown"),
                ),
            ));
            break;
        }
        let (row, raw) = LoadedModule::record(line)?;
        if !seen.insert(row.name.clone()) {
            return Err(invalid());
        }
        total = total.checked_add(row.bytes).ok_or_else(invalid)?;
        facts.push(row.into_fact(raw));
    }
    facts.insert(
        0,
        Fact::counter("Module rows", seen.len() as u64, Path::new(PATH), ORIGIN),
    );
    let mut bytes = Fact::counter("Reported module bytes", total, Path::new(PATH), ORIGIN);
    bytes.value = Some(format_size(total));
    facts.insert(1, bytes);
    Ok(facts)
}

pub(in crate::system) fn rows(doc: &Document) -> impl Iterator<Item = (&Fact, &LoadedModule)> {
    doc.facts.iter().filter_map(|f| match &f.semantic {
        Some(Value::LoadedModule(row))
            if !f.retained && f.outcome == crate::system::model::Outcome::Observed =>
        {
            Some((f, row.as_ref()))
        }
        _ => None,
    })
}

pub(super) fn link(doc: &mut Document) {
    let Ok(root) = MountIdentity::directory(Path::new("/sys")) else {
        return;
    };
    let items: Vec<_> = rows(doc)
        .filter_map(|(_, row)| {
            let rel = Relation::new(&row.name, row.sysfs());
            let context = rel.context?;
            if !rel.directory
                || context.kind
                    != (Kind::Kernel {
                        filesystem: Filesystem::Sysfs,
                    })
                || !context.object.same_hierarchy_mount(root)
                || std::fs::canonicalize(&rel.target).ok()? != rel.target
            {
                return None;
            }
            rel.verify_metadata().ok()?;
            Some(rel)
        })
        .collect();
    doc.relations.extend(items);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_counts_and_named_users_survive_without_load_addresses() {
        let fields = decode(concat!(
            "alpha 8192 4 beta,gamma,[permanent], Live 0x123456789abcdef\n",
            "beta 4096 - - Loading 0x9999 (O)\n",
            "gamma 0 -1 - Unloading 0x0000\n",
        ))
        .unwrap();
        let json = serde_json::to_string(&fields).unwrap();
        assert!(!json.contains("0x"));
        assert_eq!(fields[1].display_value(), "12.0 KiB");
        assert_eq!(
            fields[2].raw.as_deref(),
            Some("alpha 8192 4 beta,gamma,[permanent], Live")
        );
        let Some(Value::LoadedModule(alpha)) = &fields[2].semantic else {
            unreachable!()
        };
        assert_eq!(alpha.users, ["beta", "gamma"]);
        assert!(alpha.permanent);
        assert_eq!(alpha.refs, Some(4));
        assert!(fields[3].display_value().contains("References —"));
        assert!(
            fields[4]
                .display_value()
                .contains("Unloading · References —")
        );
        assert_eq!(decode("").unwrap()[0].display_value(), "0");
    }
    #[test]
    fn truncated_inventory_reports_the_count_and_size_of_visible_modules_only() {
        let text: String = (0..LIMIT + 4)
            .map(|i| format!("module{i} 256 0 - Live 0x0\n"))
            .collect();
        let facts = decode(&text).unwrap();
        assert_eq!(facts[0].display_value(), LIMIT.to_string());
        assert_eq!(
            facts[1].semantic,
            Some(Value::Integer((LIMIT * 256) as i128))
        );
        assert_eq!(
            facts.last().unwrap().outcome,
            crate::system::model::Outcome::Truncated
        );
    }

    #[test]
    fn malformed_records_cannot_become_lookup_paths_or_wrapped_totals() {
        for line in [
            "../root 1 2 - Live",
            ".. 1 2 - Live",
            "mod 1 2 a/b, Live",
            "mod 1 2 a,, Live",
            "mod 1 2 a,a, Live",
            "foo 2 0 -",
            "bad 1 2 - xx",
            "mod 1 -2 - Live",
            "a 1 0 - Live\na 3 1 b, Live",
            "a 18446744073709551615 0 - Live\nb 2 0 - Live",
        ] {
            assert!(decode(line).is_err(), "{line}");
        }
    }
}
