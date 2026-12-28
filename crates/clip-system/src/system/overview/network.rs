//! Mounted link state, assigned addresses and the last comparable interval
//! answer different questions. Keep their sources and failure modes distinct.
use super::{Document, Fact, Focus, Outcome, Value, visual};
use crate::system::model::TrafficSample;
use crate::system::network::traffic::{RX, TX, sample};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{RichText, Ui};
use little_clip_core::file_inventory::format_size;

/// The namespace inventory can fail after a successful link response.
/// Keep each available counter, but compare only directions sampled together.
pub(super) struct Interface<'a> {
    name: &'a Fact,
    pub(super) addresses: Option<Addresses<'a>>,
    rx: Option<&'a TrafficSample>,
    tx: Option<&'a TrafficSample>,
}

impl<'a> Interface<'a> {
    pub(super) fn observed(doc: &'a Document) -> Option<Self> {
        let topology = doc
            .topology
            .as_ref()
            .filter(|t| !t.retained && t.heading == "Network relationships")?;
        let node = topology.nodes.first()?;
        let field = |key| {
            doc.observed_fact(key)
                .filter(|f| f.source == node.path && f.observed_generation == Some(doc.generation))
        };
        let direction = |key| field(key).and_then(|_| sample(doc, key));
        Some(Self {
            name: field("Interface name")?,
            addresses: field("Address inventory").map(|f| {
                Addresses::observed(doc, f, &node.label, topology.coverage == Outcome::Truncated)
            }),
            rx: direction(RX),
            tx: direction(TX),
        })
    }

    pub(super) fn rates(&self) -> Option<(u64, u64)> {
        let (rx, tx) = (self.rx?, self.tx?);
        if rx.sample_ms != tx.sample_ms {
            return None;
        }
        Some((rx.per_second?, tx.per_second?))
    }
}

pub(super) struct Addresses<'a> {
    pub(super) summary: Option<&'a str>,
    inventory: &'a str,
    visible: Vec<&'a Fact>,
    more: bool,
}

impl<'a> Addresses<'a> {
    fn observed(doc: &'a Document, inventory: &'a Fact, summary: &'a str, truncated: bool) -> Self {
        let mut rows = Self {
            summary: Some(summary),
            inventory: inventory.display_value(),
            visible: Vec::new(),
            more: truncated,
        };
        for fact in doc.facts.iter().filter(|f| {
            matches!(f.semantic, Some(Value::NetworkAddress { .. }))
                || f.label == "Point-to-point peer address"
        }) {
            if fact.retained
                || fact.outcome != Outcome::Observed
                || fact.source != inventory.source
                || fact.observed_generation != inventory.observed_generation
            {
                // The compact summary can include this row. Hide it without
                // discarding other current records in the full inspector.
                rows.summary = None;
                rows.more = true;
            } else if rows.visible.len() < 4 {
                rows.visible.push(fact);
            } else {
                rows.more = true;
            }
        }
        rows
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(interface) = Interface::observed(doc) else {
        return false;
    };
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(interface.name.display_value());
            if let Some(kind) = doc.reading("Interface classification") {
                ui.label(kind.trim_end_matches(" · driver unavailable"));
            }
        });
        let status = doc.reading("Administrative state").unwrap_or("Unavailable");
        visual::metrics(
            ui,
            c,
            focus,
            &[
                (
                    "Configured",
                    status.trim_end_matches(" (configured)"),
                    "Administrative state",
                ),
                (
                    "Operational state",
                    doc.reading("Operational state").unwrap_or("—"),
                    "Operational state",
                ),
                ("Carrier", doc.reading("Carrier").unwrap_or("—"), "Carrier"),
                ("MTU · bytes", doc.reading("MTU").unwrap_or("—"), "MTU"),
            ],
        );
        ui.horizontal_wrapped(|ui| {
            for key in [
                "MAC address",
                "Interface index",
                "VLAN ID",
                "Negotiated speed",
                "Duplex",
            ] {
                if let Some(value) = doc
                    .reading(key)
                    .filter(|v| !v.eq_ignore_ascii_case("unknown"))
                {
                    ui.weak(key);
                    if ui.link(value).clicked() {
                        focus.query = key.into();
                    }
                }
            }
        });
        if doc.reading("Operational state") == Some("unknown") {
            ui.weak("No operational state was reported. Carrier and configured state are independent readings.");
        }
    });
    ui.add_space(4.);
    visual::panel(ui, c, |ui| addresses(ui, doc, &interface, c, focus));
    if interface.rx.is_some() || interface.tx.is_some() {
        ui.add_space(4.);
        visual::panel(ui, c, |ui| traffic(ui, &interface, c, focus));
    }
    queues(ui, doc, c, focus);
    true
}

fn queues(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut fields = [
        "Observed queue directories",
        "Reported queue counts",
        "Peer namespace reference",
    ]
    .into_iter()
    .filter_map(|key| {
        doc.facts.iter().find(|f| {
            f.label == key && !f.retained && f.observed_generation == Some(doc.generation)
        })
    })
    .peekable();
    if fields.peek().is_none() {
        return;
    }
    ui.add_space(4.);
    visual::panel(ui, c, |ui| {
        ui.strong("Queues and links");
        for fact in fields {
            ui.horizontal_wrapped(|ui| {
                if ui.link(&fact.label).clicked() {
                    focus.query.clone_from(&fact.label);
                }
                if fact.value.is_some() {
                    ui.label(fact.display_value());
                } else {
                    ui.colored_label(c.warning, fact.outcome.to_string());
                }
            });
        }
    });
}

fn inventory_issue<'a>(doc: &'a Document, name: &Fact) -> Option<&'a str> {
    doc.facts.iter().find_map(|f| {
        if f.source != name.source || f.observed_generation != name.observed_generation {
            return None;
        }
        match f.label.as_str() {
            "Address inventory" | "Current-namespace link query" | "Network view correlation" => {
                f.error.as_deref()
            }
            "Netlink policy" if !f.retained => f.value.as_deref(),
            _ => None,
        }
    })
}

fn address(ui: &mut Ui, fact: &Fact, c: WorkbenchColors, focus: &mut Focus) {
    let (ip, scope, flags) = match &fact.semantic {
        Some(Value::NetworkAddress { cidr, scope, flags }) => (
            cidr.as_str(),
            crate::system::network::scope_label(*scope),
            *flags,
        ),
        _ => (fact.display_value(), "peer", 0),
    };
    ui.horizontal_wrapped(|ui| {
        if ui
            .link(RichText::new(ip).monospace())
            .on_hover_text(fact.display_value())
            .clicked()
        {
            focus.query.clone_from(&fact.label);
        }
        ui.label(scope);
        if flags & libc::IFA_F_TENTATIVE != 0 {
            ui.colored_label(c.warning, "Tentative");
        }
        if flags & libc::IFA_F_DADFAILED != 0 {
            ui.colored_label(c.warning, "Duplicate address check failed");
        }
    });
}

fn addresses(
    ui: &mut Ui,
    doc: &Document,
    interface: &Interface<'_>,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    if ui
        .link(RichText::new("Assigned addresses").strong())
        .clicked()
    {
        focus.query = "address".into();
    }
    let Some(rows) = &interface.addresses else {
        if let Some(issue) = inventory_issue(doc, interface.name) {
            ui.colored_label(c.warning, issue);
        } else {
            ui.weak("Current network namespace unavailable or interface identity unconfirmed.");
        }
        return;
    };
    for fact in &rows.visible {
        address(ui, fact, c, focus);
    }
    if rows.summary.is_none() {
        ui.colored_label(
            c.warning,
            "Some address records are unavailable for this observation.",
        );
    } else if rows.visible.is_empty() && !rows.more {
        ui.label("No assigned addresses reported for this interface.");
    }
    if rows.more {
        if ui
            .link(format!("All address fields · {}", rows.inventory))
            .clicked()
        {
            focus.query = "address".into();
        }
    } else {
        ui.weak("Current network namespace · reachability untested");
    }
}

fn traffic(ui: &mut Ui, interface: &Interface<'_>, c: WorkbenchColors, focus: &mut Focus) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Interface traffic");
        if ui.link("Counters").clicked() {
            focus.query = "Traffic".into();
        }
    });
    if let Some((r, t)) = interface.rates() {
        ui.weak("Last interval · same scale in both directions");
        visual::measures(
            ui,
            c,
            &[
                ("Received", r as f64, &format!("{}/s", format_size(r))),
                ("Sent", t as f64, &format!("{}/s", format_size(t))),
            ],
            r.max(t).max(1) as f64,
        );
    } else {
        ui.weak("Rates need two comparable readings.");
    }
    for (caption, key, counter) in [("Received", RX, interface.rx), ("Sent", TX, interface.tx)] {
        let Some(counter) = counter else {
            continue;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.link(caption).clicked() {
                focus.query = key.into();
            }
            ui.strong(format!("{} total", format_size(counter.bytes)));
            ui.label(format!("{} packets", counter.packets));
            ui.weak(format!(
                "{} errors · {} dropped",
                counter.errors, counter.dropped
            ));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::overview::{
        readouts,
        testing::{panel, strips, sysfs_fixture},
    };
    use egui_kittest::kittest::Queryable;
    use std::path::Path;

    fn link() -> Document {
        let path = Path::new("/fixture/net/lan0");
        let mut doc = sysfs_fixture(path, "Network interface", "Network relationships");
        doc.generation = 5;
        for (key, value) in [
            ("Interface name", "lan0"),
            ("Administrative state", "Up (configured)"),
            ("Operational state", "dormant"),
            ("Carrier", "Down"),
            ("MAC address", "00:01:02:03:04:05"),
            ("Address inventory", "1 address"),
            ("Reported queue counts", "TX 16 · RX 8"),
        ] {
            doc.facts.push(Fact::text(key, value, path.into()));
        }
        let ip = "2001:db8:abcd:1111:2222:3333:4444:5555/128";
        doc.topology.as_mut().unwrap().nodes[0].label = ip.into();
        let mut address = Fact::text(format!("Address {ip}"), ip, path.into());
        address.semantic = Some(Value::NetworkAddress {
            cidr: ip.into(),
            scope: 0,
            flags: 64,
        });
        doc.facts.push(address);
        for key in [RX, TX] {
            let mut fact = Fact::text(key, "2 KiB", path.into());
            fact.semantic = Some(Value::Traffic(Box::new(TrafficSample {
                bytes: 2048,
                packets: 30,
                errors: 1,
                dropped: 2,
                sample_ms: 1900,
                per_second: Some(1024),
            })));
            doc.facts.push(fact);
        }
        doc.stamp_fact_generations();
        doc
    }

    #[test]
    fn traffic_and_tentative_addresses_keep_separate_targets_at_every_width() {
        let doc = link();
        for width in [279., 520., 680., 940.] {
            let mut h = panel(&doc, width);
            h.run();
            h.get_by_label("Tentative");
            h.get_by_label("Assigned addresses").click();
            h.run();
            assert_eq!(h.state().query, "address");
            h.get_by_label("Counters").click();
            h.run();
            assert_eq!(h.state().query, "Traffic");
        }
    }

    #[test]
    fn stale_or_unrelated_addresses_cannot_hide_a_current_peer_or_supply_a_summary() {
        let mut doc = link();
        let stale = doc
            .facts
            .iter_mut()
            .find(|f| matches!(f.semantic, Some(Value::NetworkAddress { .. })))
            .unwrap();
        stale.observed_generation = Some(4);
        for (address, source) in [
            ("192.0.2.1", "/fixture/net/lan0"),
            ("192.0.2.2", "/fixture/net/lan1"),
        ] {
            doc.facts.push(Fact::text(
                "Point-to-point peer address",
                address,
                source.into(),
            ));
        }
        doc.stamp_fact_generations();
        let rows = Interface::observed(&doc).unwrap().addresses.unwrap();
        assert!(rows.summary.is_none());
        assert_eq!(rows.visible.len(), 1);
        let mut h = panel(&doc, 336.0);
        h.run();
        h.get_by_label("192.0.2.1").click();
        h.run();
        assert_eq!(h.state().query, "Point-to-point peer address");
        h.get_by_label("All address fields · 1 address").click();
        h.run();
        assert_eq!(h.state().query, "address");
    }

    #[test]
    fn address_failure_preserves_rates_and_mismatched_samples_keep_only_totals() {
        let mut doc = link();
        let inventory = doc
            .facts
            .iter_mut()
            .find(|f| f.label == "Address inventory")
            .unwrap();
        inventory.retained = true;
        inventory.outcome = Outcome::TimedOut;
        inventory.error = Some("Address query timed out".into());
        for strip in strips([180., 380., 680.], |ui, rect, c, _| {
            assert!(readouts::strip(ui, rect, &doc, c));
        }) {
            assert!(strip.labels.iter().any(|s| s == "lan0"));
            assert!(!strip.labels.iter().any(|s| s == "Assigned addresses"));
            if strip.rect.width() > 600.0 {
                assert!(strip.labels.iter().any(|s| s == "Received"));
                assert!(strip.labels.iter().any(|s| s == "Sent"));
            }
        }
        let tx = doc.facts.iter_mut().find(|f| f.label == TX).unwrap();
        let Some(Value::Traffic(counter)) = &mut tx.semantic else {
            panic!()
        };
        counter.sample_ms += 50;
        assert!(Interface::observed(&doc).unwrap().rates().is_none());
        let mut h = panel(&doc, 336.0);
        h.run();
        h.get_by_label("Address query timed out");
        h.get_by_label("Rates need two comparable readings.");
        h.get_by_label("Sent").click();
        h.run();
        assert_eq!(h.state().query, TX);
        drop(h);
        doc.facts.retain(|f| f.label != TX);
        let mut h = panel(&doc, 336.0);
        h.run();
        h.get_by_label("Received").click();
        h.run();
        assert_eq!(h.state().query, RX);
    }
}
