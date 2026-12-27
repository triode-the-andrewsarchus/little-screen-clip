//! Architecture-specific cpuinfo stanzas. Keep the documented identifiers,
//! grouping keys and feature lists, never the entire stanza or board serial.
use super::{Fact, Value, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

pub(in crate::system) const PATH: &str = "/proc/cpuinfo";
const ORIGIN: &str = "procfs cpuinfo · complete processor records";
const LIMIT: usize = 256;

struct Cpu<'a> {
    id: u32,
    fields: BTreeMap<&'a str, &'a str>,
}

impl<'a> Cpu<'a> {
    fn parse(stanza: &'a str) -> io::Result<Option<Self>> {
        let mut fields = BTreeMap::new();
        for (key, value) in stanza
            .lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim(), value.trim()))
            .filter(|(_, value)| !value.is_empty())
        {
            if fields.insert(key, value).is_some() && key == "processor" {
                return Err(invalid());
            }
        }
        let Some(id) = fields.get("processor") else {
            return Ok(None);
        };
        let id = id.parse().map_err(|_| invalid())?;
        Ok(Some(Self { id, fields }))
    }

    fn get(&self, names: &[&str]) -> Option<&'a str> {
        names
            .iter()
            .find_map(|name| self.fields.get(*name).copied())
    }

    fn location(&self) -> Option<(u32, u32)> {
        Some((
            self.get(&["physical id"])?.parse().ok()?,
            self.get(&["core id"])?.parse().ok()?,
        ))
    }
}

fn text(key: &str, value: String) -> Fact {
    let mut f = Fact::text(key, value, PATH.into());
    f.origin = ORIGIN.into();
    f
}

fn count(key: &str, n: usize) -> Fact {
    Fact::counter(key, n as u64, Path::new(PATH), ORIGIN)
}

fn cores(cpus: &[Cpu<'_>], facts: &mut Vec<Fact>) {
    let mut by_core = BTreeMap::<_, Vec<_>>::new();
    let mut packages = BTreeSet::new();
    for cpu in cpus {
        let Some((package, core)) = cpu.location() else {
            return;
        };
        packages.insert(package);
        by_core.entry((package, core)).or_default().push(cpu.id);
    }
    facts.push(count("Packages shown", packages.len()));
    facts.push(count("Cores shown", by_core.len()));
    for ((package, core), mut ids) in by_core {
        ids.sort_unstable();
        let label = format!("Package {package} · core {core} · CPUs");
        let mut f = text(
            &label,
            ids.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        );
        f.semantic = Some(Value::Core { package, core, ids });
        facts.push(f);
    }
}

fn features(cpus: &[Cpu<'_>], facts: &mut Vec<Fact>) {
    let mut flags = BTreeMap::new();
    for cpu in cpus {
        let Some(list) = cpu.get(&["flags", "Features"]) else {
            return;
        };
        for flag in list.split_whitespace().collect::<BTreeSet<_>>() {
            *flags.entry(flag).or_insert(0) += 1;
        }
    }
    let mut common = Vec::new();
    let mut variable = Vec::new();
    for (flag, n) in flags {
        if n == cpus.len() {
            common.push(flag)
        } else {
            variable.push(format!("{flag} ({n}/{})", cpus.len()))
        }
    }
    facts.push(count("Common flags", common.len()));
    facts.push(text("Flags on every shown CPU", common.join(" ")));
    if !variable.is_empty() {
        facts.push(text("Flags on some CPUs", variable.join(" · ")));
    }
}

pub(super) fn decode(body: &str) -> io::Result<Vec<Fact>> {
    let mut cpus = Vec::new();
    let mut numbers = BTreeSet::new();
    let mut facts = Vec::new();
    for stanza in body.split("\n\n") {
        let Some(cpu) = Cpu::parse(stanza)? else {
            continue;
        };
        if cpus.len() == LIMIT {
            facts.push(Fact::failure(
                "Processor records",
                PATH.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("First {LIMIT} processors shown"),
                ),
            ));
            break;
        }
        if !numbers.insert(cpu.id) {
            return Err(invalid());
        }
        cpus.push(cpu);
    }
    if cpus.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "No numbered processor records in this architecture's cpuinfo",
        ));
    }
    facts.push(count("Logical CPUs shown", cpus.len()));
    facts.push(text(
        "Processor IDs",
        numbers
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    ));
    for (key, names) in [
        (
            "Processor model",
            &["model name", "cpu model", "uarch", "cpu"] as &[_],
        ),
        ("Vendor", &["vendor_id", "CPU implementer"]),
        ("Microcode", &["microcode"]),
        ("Address sizes", &["address sizes"]),
        ("Architecture", &["CPU architecture", "isa"]),
    ] {
        let values: BTreeSet<_> = cpus.iter().filter_map(|cpu| cpu.get(names)).collect();
        if !values.is_empty() {
            facts.push(text(
                key,
                values.into_iter().collect::<Vec<_>>().join(" · "),
            ));
        }
    }
    features(&cpus, &mut facts);
    cores(&cpus, &mut facts);
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Outcome, proc_reports::bounded_report};

    #[test]
    fn package_and_core_are_paired_and_flags_are_intersected_per_processor() {
        let fields = decode(concat!(
            "processor: 0\nphysical id: 0\ncore id: 3\nflags: sse avx avx\n\n",
            "processor: 3\nphysical id: 1\ncore id: 3\nflags: sse mmx\n\n",
            "processor: 8\nphysical id: 0\ncore id: 3\nflags: sse avx\n\n"
        ))
        .unwrap();
        let value = |key: &str| {
            fields
                .iter()
                .find(|f| f.label == key)
                .unwrap()
                .display_value()
        };
        assert_eq!(value("Logical CPUs shown"), "3");
        assert_eq!(value("Packages shown"), "2");
        assert_eq!(value("Cores shown"), "2");
        assert_eq!(value("Package 0 · core 3 · CPUs"), "0, 8");
        assert_eq!(value("Flags on every shown CPU"), "sse");
        assert_eq!(value("Flags on some CPUs"), "avx (2/3) · mmx (1/3)");
        assert!(decode("processor: 0\n\nprocessor: 0\n").is_err());
        assert!(decode("processor: 0\nprocessor: 1\n").is_err());
    }

    #[test]
    fn only_complete_stanzas_enter_totals_and_unknown_keys_are_not_exported() {
        let body = b"processor: 7\nFeatures: aes asimd\nSerial: hidden-value\n\nprocessor: 8\nFeatures: aes\n";
        let fields = bounded_report(PATH, body.as_slice(), body.len() as u64).unwrap();
        assert_eq!(
            fields
                .iter()
                .find(|f| f.label == "Logical CPUs shown")
                .unwrap()
                .display_value(),
            "1"
        );
        assert!(fields.iter().all(|f| f.label != "Cores shown"));
        assert_eq!(fields.last().unwrap().outcome, Outcome::Truncated);
        assert!(
            !serde_json::to_string(&fields)
                .unwrap()
                .contains("hidden-value")
        );
        let mixed = decode("processor: 7\nFeatures: neon\n\nprocessor: 8\n").unwrap();
        assert!(mixed.iter().all(|f| f.label != "Common flags"));
    }
}
