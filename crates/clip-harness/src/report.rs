//! Worker-built tables. Rows retain terminal identities, even for repeated labels.
use crate::{
    model::{NetSignals, PinRole},
    parts::product,
    project::{Build, Item, labels, terminals},
    wireviz::{Conductor, Endpoint, Harness, LinkKind},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

pub struct Row {
    pub target: Endpoint,
    pub cells: Vec<String>,
}
pub struct Table {
    pub columns: &'static [&'static str],
    pub rows: Vec<Row>,
}
impl Table {
    fn new(columns: &'static [&'static str]) -> Self {
        Self {
            columns,
            rows: vec![],
        }
    }
    fn push<const N: usize>(&mut self, target: Endpoint, cells: [String; N]) {
        debug_assert_eq!(N, self.columns.len());
        self.rows.push(Row {
            target,
            cells: cells.into(),
        });
    }
    pub fn csv(&self) -> String {
        let mut csv = self.columns.join(",") + "\r\n";
        for row in &self.rows {
            for (i, value) in row.cells.iter().enumerate() {
                if i > 0 {
                    csv.push(',');
                }
                csv.push('"');
                if value.trim_start().starts_with(['=', '+', '-', '@']) {
                    csv.push('\'');
                }
                csv.push_str(&value.replace('"', "\"\""));
                csv.push('"');
            }
            csv.push_str("\r\n");
        }
        csv
    }
}

pub struct Report {
    pub wiring: Table,
    pub parts: Table,
    pub cuts: Table,
    pub labels: Table,
    pub test: Table,
    pub issues: Table,
    pub revision: String,
    pub stale: bool,
    pub probes: Vec<(Endpoint, Endpoint)>,
    pub neighbors: HashMap<Endpoint, Vec<Endpoint>>,
    pub names: HashMap<Endpoint, String>,
}
pub fn owner(h: &Harness, e: Endpoint) -> &str {
    match e {
        Endpoint::Connector(i) | Endpoint::Pin { connector: i, .. } => &h.connectors[i].name,
        Endpoint::Cable { cable, .. } => &h.cables[cable].name,
    }
}
pub fn core(cable: usize, wire: usize) -> Endpoint {
    Endpoint::Cable {
        cable,
        conductor: Conductor::Wire(wire),
    }
}
fn revision(h: &Harness, b: &Build) -> String {
    // View, placement and workshop results never affect electrical identity.
    let mut hash = Sha256::new();
    for c in &h.connectors {
        let d = &b.items[&c.name];
        hash.update(format!(
            "{:?}",
            (
                &c.name, &c.pins, &d.part, d.plug, &d.profile, &d.mpn, &d.contact, d.splice,
                &d.roles
            )
        ));
    }
    for c in &h.cables {
        let d = &b.items[&c.name];
        hash.update(format!(
            "{:?}",
            (
                &c.name, &c.wires, &c.shield, &d.mpn, d.awg, d.mm, d.slack, d.strip, d.pair,
                d.drain, c.bundle
            )
        ));
    }
    for l in &h.links {
        hash.update(format!("{:?}", (l.kind, l.endpoints)));
    }
    format!("{:x}", hash.finalize())
}

impl Report {
    pub fn new(h: &Harness, b: &Build) -> Self {
        let revision = revision(h, b);
        let mut r = Self {
            wiring: Table::new(&[
                "Conductor",
                "Color",
                "Signal",
                "Terminations",
                "AWG",
                "Strip mm",
            ]),
            parts: Table::new(&["Qty", "Description", "Manufacturer", "Part no.", "Used at"]),
            cuts: Table::new(&[
                "Cable", "Route", "Run mm", "Extra mm", "Cut mm", "Pieces", "Notes",
            ]),
            test: Table::new(&["Test", "Probe A", "Probe B", "Result"]),
            issues: Table::new(&["Level", "Location", "Finding"]),
            labels: Table::new(&["Identifier", "Marking"]),
            stale: !b.results.is_empty() && b.revision != revision,
            revision,
            probes: vec![],
            neighbors: HashMap::new(),
            names: terminals(h).collect(),
        };
        for (connector, c) in h.connectors.iter().enumerate() {
            r.names
                .insert(Endpoint::Connector(connector), c.name.clone());
            for (pin, label) in labels(c).into_iter().enumerate() {
                r.names.insert(
                    Endpoint::Pin { connector, pin },
                    format!("{} · {}", c.name, label),
                );
            }
        }
        for l in &h.links {
            if !matches!(l.kind, LinkKind::Cable | LinkKind::Loop) {
                continue;
            }
            let [a, z] = l.endpoints;
            r.neighbors.entry(a).or_default().push(z);
            r.neighbors.entry(z).or_default().push(a);
        }
        let mut bom = Materials::default();
        r.connectors(h, b, &mut bom);
        r.cables(h, b, &mut bom);
        r.conductors(h, b);
        r.nets(h, b);
        for ((description, make, part), (target, n, refs)) in bom.0 {
            r.parts.push(
                target,
                [n.to_string(), description, make, part, refs.join(", ")],
            );
        }
        r
    }
    fn issue(&mut self, e: Endpoint, level: &str, message: &str) {
        self.issues
            .push(e, [level.into(), self.names[&e].clone(), message.into()]);
    }
    fn connectors(&mut self, h: &Harness, b: &Build, bom: &mut Materials) {
        for (connector, c) in h.connectors.iter().enumerate() {
            if !c.used {
                continue;
            }
            let target = Endpoint::Connector(connector);
            let d = &b.items[&c.name];
            let description = d.description(c);
            self.labels
                .push(target, [c.name.clone(), description.clone()]);
            bom.item(target, &c.name, d, &description, 1);
            if d.mpn.is_empty() {
                self.issue(target, "Parts", "Select a housing or enter a part number");
            }
            if !d.part.is_empty() && d.definition().is_none() {
                self.issue(target, "Error", "Unknown library part");
            }
            if c.simple && c.pins.len() != 1 {
                self.issue(target, "Error", "Expected a single contact");
            }
            if !d.mate.is_empty() {
                self.check_mate(b, target, d);
            }
            let count = self.check_contacts(connector, c, d);
            if !d.contact.is_empty() {
                bom.add(target, &c.name, count, "Contact", &d.make, &d.contact);
            }
            if let Some(prod) = product(&d.part, d.gender()).filter(|p| p.housing == d.mpn) {
                if prod.contact != d.contact && !prod.contact.is_empty() {
                    self.issue(
                        target,
                        "Check",
                        "Contact differs from the referenced housing combination",
                    );
                }
                if !prod.fitting.is_empty() {
                    bom.add(target, &c.name, 1, "Lock", prod.make, prod.fitting);
                }
            }
        }
    }
    fn check_contacts(
        &mut self,
        connector: usize,
        c: &crate::wireviz::Connector,
        d: &Item,
    ) -> usize {
        if let Some(def) = d.definition() {
            if !def.profiles.iter().any(|p| p.id == d.profile) {
                self.issue(
                    Endpoint::Connector(connector),
                    "Error",
                    "Unknown signal profile. Confirm the pin roles",
                );
            }
            if d.required
                && def
                    .pins
                    .iter()
                    .filter(|p| p.shape != crate::model::PinShape::MissingKey)
                    .count()
                    != c.pins.len()
            {
                self.issue(
                    Endpoint::Connector(connector),
                    "Error",
                    "Required cavity count differs from selected housing",
                );
            }
        }
        let mut count = 0;
        let mut assigned = HashSet::new();
        for (pin, p) in c.pins.iter().enumerate() {
            let e = Endpoint::Pin { connector, pin };
            let n = self.neighbors.get(&e).map_or(0, Vec::len);
            if n > 0 {
                count += 1;
            }
            if n == 0 && d.required {
                self.issue(e, "Error", "Required contact is open");
            }
            if n > 1 && !d.splice {
                self.issue(
                    e,
                    "Check",
                    "Multiple terminations. Confirm terminal capacity",
                );
            }
            if d.definition().is_some() {
                match d.cavity(&p.id) {
                    None => self.issue(e, "Error", "No matching cavity on selected housing"),
                    Some(i) if !assigned.insert(i) => {
                        self.issue(e, "Error", "Two pin IDs map to the same cavity")
                    }
                    _ => {}
                }
            }
        }
        count
    }
    fn check_mate(&mut self, b: &Build, target: Endpoint, d: &Item) {
        match b.items.get(&d.mate) {
            None => self.issue(target, "Error", "Mating reference does not exist"),
            Some(other) if d.part.is_empty() || other.part.is_empty() => {
                self.issue(target, "Check", "Select both mating parts")
            }
            Some(other) if d.part != other.part || d.plug == other.plug => {
                self.issue(target, "Error", "Incompatible mating family or side")
            }
            Some(other) => {
                if let Some(p) = product(&d.part, d.gender())
                    && d.mpn == p.housing
                    && other.mpn != p.mate
                {
                    self.issue(
                        target,
                        "Check",
                        "Confirm counterpart part number against drawing",
                    );
                }
            }
        }
    }
    fn cables(&mut self, h: &Harness, b: &Build, bom: &mut Materials) {
        for (cable, c) in h.cables.iter().enumerate() {
            if !c.used {
                continue;
            }
            let d = &b.items[&c.name];
            let e = core(cable, 0);
            let pieces = if c.bundle { c.wires.len() } else { 1 };
            let kind = if c.bundle {
                "Individual wires".into()
            } else {
                format!(
                    "{} core cable{}",
                    c.wires.len(),
                    if c.shield.is_some() { " + shield" } else { "" }
                )
            };
            bom.item(e, &c.name, d, &kind, pieces);
            self.cuts.push(
                e,
                [
                    c.name.clone(),
                    d.route.clone(),
                    number(d.mm),
                    d.slack.to_string(),
                    d.cut().map_or_else(|| "—".into(), |x| x.to_string()),
                    pieces.to_string(),
                    d.note.clone(),
                ],
            );
            if d.mm == 0 {
                self.issue(e, "Build", "Specify run length before cutting");
            }
            if d.awg == 0 {
                self.issue(e, "Build", "Wire gauge unspecified");
            }
            if d.mpn.is_empty() {
                self.issue(e, "Parts", "Cable stock number missing");
            }
            if d.pair && (c.bundle || c.wires.len() != 2) {
                self.issue(
                    e,
                    "Error",
                    "The designated pair requires two cores in one cable",
                );
            }
            if d.drain && c.shield.is_none() {
                self.issue(e, "Error", "Requested screen is absent");
            }
        }
    }
    fn conductors(&mut self, h: &Harness, b: &Build) {
        for (e, name) in terminals(h) {
            let Endpoint::Cable { cable, conductor } = e else {
                continue;
            };
            let c = &h.cables[cable];
            if !c.used {
                continue;
            }
            let d = &b.items[&c.name];
            let (color, label) = match conductor {
                Conductor::Wire(i) => (
                    c.wires[i].color.clone().unwrap_or_default(),
                    c.wires[i].label.clone().unwrap_or_default(),
                ),
                Conductor::Shield => ("Shield".into(), "Screen".into()),
            };
            let ends = self.neighbors.get(&e).cloned().unwrap_or_default();
            let desc = ends
                .iter()
                .map(|p| self.names[p].as_str())
                .collect::<Vec<_>>()
                .join(" ↔ ");
            self.labels
                .push(e, [name.clone(), format!("{label}  {desc}")]);
            self.wiring.push(
                e,
                [
                    name,
                    color,
                    label,
                    desc,
                    number(d.awg.into()),
                    number(d.strip.into()),
                ],
            );
            match conductor {
                Conductor::Shield if ends.is_empty() || (d.drain && ends.len() < 2) => {
                    self.issue(e, "Check", "Check shield termination plan")
                }
                Conductor::Wire(_) if ends.len() < 2 => {
                    self.issue(e, "Check", "Open conductor or spare")
                }
                _ if ends.len() > 2 => {
                    self.issue(e, "Check", "Branch on one conductor. Check splice location")
                }
                _ => {}
            }
            for end in ends {
                self.check_contact_gauge(end, &b.items[owner(h, end)], d.awg);
            }
        }
    }
    fn check_contact_gauge(&mut self, end: Endpoint, pin: &Item, awg: u8) {
        if let Some(p) = product(&pin.part, pin.gender())
            && p.contact == pin.contact
            && let Some((lo, hi)) = p.awg
            && awg > 0
            && !(lo..=hi).contains(&awg)
        {
            self.issue(
                end,
                "Error",
                &format!("{awg} AWG outside {} range of {lo}–{hi} AWG", p.contact),
            );
        }
    }
    pub fn trace(&self, root: Endpoint) -> HashSet<Endpoint> {
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(cur) = stack.pop() {
            if seen.insert(cur)
                && let Some(next) = self.neighbors.get(&cur)
            {
                stack.extend(next);
            }
        }
        seen
    }
    fn nets(&mut self, h: &Harness, b: &Build) {
        let mut seen = HashSet::new();
        let mut groups = vec![];
        for (connector, c) in h.connectors.iter().enumerate().filter(|(_, c)| c.used) {
            for pin in 0..c.pins.len() {
                let e = Endpoint::Pin { connector, pin };
                if seen.contains(&e) {
                    continue;
                }
                let net = self.trace(e);
                let mut pins: Vec<_> = net
                    .iter()
                    .filter_map(|p| {
                        if let Endpoint::Pin { connector, pin } = *p {
                            Some((connector, pin))
                        } else {
                            None
                        }
                    })
                    .collect();
                seen.extend(net);
                pins.sort();
                self.check_rails(h, b, e, &pins);
                for &(connector, pin) in pins.iter().skip(1) {
                    self.probe(b, "Continuity", e, Endpoint::Pin { connector, pin });
                }
                groups.push(e);
            }
        }
        // One representative per net. Keep the test plan bounded on large looms.
        for (i, &a) in groups.iter().enumerate() {
            let rest = &groups[i + 1..];
            for &z in rest.iter().take(if groups.len() > 64 { 1 } else { 64 }) {
                self.probe(b, "Isolation", a, z);
            }
        }
        if groups.len() > 64 {
            self.issue(
                groups[0],
                "Test",
                "Large harness. Isolation samples adjacent nets only",
            );
        }
    }
    fn probe(&mut self, b: &Build, test: &str, a: Endpoint, z: Endpoint) {
        let key = self.test.rows.len().to_string();
        self.probes.push((a, z));
        let status = if self.stale {
            None
        } else {
            b.results.get(&key)
        };
        self.test.push(
            a,
            [
                test.into(),
                self.names[&a].clone(),
                self.names[&z].clone(),
                status.cloned().unwrap_or_else(|| "Pending".into()),
            ],
        );
    }
    fn check_rails(&mut self, h: &Harness, b: &Build, e: Endpoint, pins: &[(usize, usize)]) {
        if pins.len() < 2 {
            return;
        }
        let mut signals = NetSignals::default();
        for &(i, j) in pins {
            let c = &h.connectors[i];
            let d = &b.items[&c.name];
            let pin = &c.pins[j];
            if let Some(&role) = d.roles.get(&format!("{:?}", pin.id)) {
                signals.add(role, pin.label.as_deref().unwrap_or_default());
            } else if let (Some(def), Some(idx)) = (d.definition(), d.cavity(&pin.id)) {
                let s = def.profile(&d.profile).signals[idx];
                signals.add(s.role, s.name);
            }
        }
        use PinRole::*;
        for warning in signals.power_conflicts() {
            self.issue(e, "Error", warning);
        }
        if signals.rails.len() > 1 {
            self.issue(e, "Error", "Conflicting supply rails");
        }
        let roles = signals.roles;
        if roles.contains(&DiffPos) && roles.contains(&DiffNeg) {
            self.issue(e, "Error", "Opposite differential signals share a net");
        }
        if roles.contains(&NcKey) {
            self.issue(e, "Check", "Reserved contact connected");
        }
    }
}

fn number(v: u32) -> String {
    if v == 0 { "—".into() } else { v.to_string() }
}
type Totals = BTreeMap<(String, String, String), (Endpoint, usize, Vec<String>)>;
#[derive(Default)]
struct Materials(Totals);
impl Materials {
    fn add(&mut self, e: Endpoint, name: &str, count: usize, kind: &str, make: &str, mpn: &str) {
        if count == 0 {
            return;
        }
        let row = self
            .0
            .entry((kind.into(), make.into(), mpn.into()))
            .or_insert((e, 0, vec![]));
        row.1 += count;
        row.2.push(name.into());
    }
    fn item(&mut self, e: Endpoint, name: &str, item: &Item, kind: &str, count: usize) {
        self.add(e, name, count, kind, &item.make, &item.mpn);
        if !item.accessory.is_empty() {
            self.add(
                e,
                name,
                item.quantity.max(1).into(),
                &item.accessory,
                "",
                "",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{examples::example, wireviz::edits::Editable};
    #[test]
    fn splice_testing_follows_the_net_and_invalidates_only_after_build_changes() {
        let s = example(2);
        let e = Editable::parse(&s).unwrap();
        let mut b = Build::read(&s, &e).unwrap();
        let h = e.harness();
        let r = Report::new(h, &b);
        assert_eq!(
            r.test
                .rows
                .iter()
                .filter(|row| row.cells[0] == "Continuity")
                .count(),
            8
        );
        assert_eq!(r.test.rows.len(), 14);
        assert_eq!(r.trace(core(0, 0)).len(), 7);
        assert!(!r.issues.csv().contains("Multiple terminations"));
        b.results.insert("0".into(), "Pass".into());
        b.revision = r.revision;
        b.items.get_mut("A").unwrap().position = Some([16, 96]);
        assert_eq!(Report::new(h, &b).test.rows[0].cells[3], "Pass");
        b.items.get_mut("A").unwrap().awg = 24;
        let r = Report::new(h, &b);
        assert!(r.stale);
        assert_eq!(r.test.rows[0].cells[3], "Pending");
    }
    #[test]
    fn mismatched_rails_gauge_cavities_and_missing_shields_are_actionable() {
        let s = "connectors:\n  A: {pincount: 4}\n  B: {pincount: 4}\n  C: {pincount: 3}\ncables:\n  W: {wirecount: 2}\nconnections:\n  - [{A: 1}, {W: 1}, {B: 4}]\n  - [{C: 1}, {W: 2}]\n";
        let e = Editable::parse(s).unwrap();
        let mut b = Build::read(s, &e).unwrap();
        for name in ["A", "B"] {
            let d = b.items.get_mut(name).unwrap();
            d.part = "usb_a_2".into();
            d.required = true;
        }
        let c = b.items.get_mut("C").unwrap();
        c.part = "jst_ph2".into();
        c.plug = true;
        let p = product(&c.part, c.gender()).unwrap();
        c.contact = p.contact.into();
        c.mpn = p.housing.into();
        c.mate = "B".into();
        let d = b.items.get_mut("W").unwrap();
        d.awg = 18;
        d.drain = true;
        let report = Report::new(e.harness(), &b);
        let issues = report.issues.csv();
        for warning in [
            "shorted to Ground",
            "Required contact",
            "No matching cavity",
            "Incompatible mating",
            "AWG outside",
            "screen is absent",
        ] {
            assert!(issues.contains(warning), "{warning} in {issues}");
        }
        assert!(report.parts.csv().contains(p.contact));
    }
}
