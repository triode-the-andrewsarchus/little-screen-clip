//! Mounted link state, assigned addresses and the last comparable interval
//! answer different questions. Keep their sources and failure modes distinct.
use super::{Document, Focus, Outcome, Value, visual};
use crate::system::network::traffic::{RX, TX, sample};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{RichText, Ui};
use little_clip_core::file_inventory::format_size;

pub(super) fn rates(doc: &Document) -> Option<(u64, u64)> {
    Some((sample(doc, RX)?.per_second?, sample(doc, TX)?.per_second?))
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(name) = doc.reading("Interface name") else {
        return false;
    };
    if !doc
        .topology
        .as_ref()
        .is_some_and(|t| !t.retained && t.heading == "Network relationships")
    {
        return false;
    }
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(name);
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
    visual::panel(ui, c, |ui| addresses(ui, doc, c, focus));
    if sample(doc, RX).is_some() && sample(doc, TX).is_some() {
        ui.add_space(4.);
        visual::panel(ui, c, |ui| traffic(ui, doc, c, focus));
    }
    ui.add_space(4.);
    visual::panel(ui, c, |ui| {
        ui.strong("Queues and links");
        for key in [
            "Observed queue directories",
            "Reported queue counts",
            "Peer namespace reference",
        ] {
            if let Some(fact) = doc.facts.iter().find(|f| f.label == key && !f.retained) {
                ui.horizontal_wrapped(|ui| {
                    if ui.link(key).clicked() {
                        focus.query = key.into();
                    }
                    if fact.value.is_some() {
                        ui.label(fact.display_value());
                    } else {
                        ui.colored_label(c.warning, fact.outcome.to_string());
                    }
                });
            }
        }
    });
    true
}

fn addresses(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if ui
        .link(RichText::new("Assigned addresses").strong())
        .clicked()
    {
        focus.query = "address".into();
    }
    let Some(inventory) = doc.reading("Address inventory") else {
        if let Some(issue) = doc.facts.iter().find(|f| {
            matches!(
                f.label.as_str(),
                "Address inventory"
                    | "Current-namespace link query"
                    | "Network view correlation"
                    | "Netlink policy"
            )
        }) {
            ui.colored_label(
                c.warning,
                issue
                    .error
                    .as_deref()
                    .unwrap_or_else(|| issue.display_value()),
            );
        } else {
            ui.weak("Current network namespace unavailable or interface identity unconfirmed.");
        }
        return;
    };
    let rows: Vec<_> = doc
        .facts
        .iter()
        .filter_map(|f| {
            if f.retained || f.outcome != Outcome::Observed {
                return None;
            }
            match &f.semantic {
                Some(Value::NetworkAddress { cidr, scope, flags }) => Some((
                    f,
                    cidr.as_str(),
                    crate::system::network::scope_label(*scope),
                    *flags,
                )),
                _ if f.label == "Point-to-point peer address" => {
                    Some((f, f.display_value(), "peer", 0))
                }
                _ => None,
            }
        })
        .collect();
    let listed = rows.len();
    for (addr, ip, scope, flags) in rows.into_iter().take(4) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .link(RichText::new(ip).monospace())
                .on_hover_text(addr.display_value())
                .clicked()
            {
                focus.query.clone_from(&addr.label);
            }
            ui.label(scope);
            if flags & 64 != 0 {
                ui.colored_label(c.warning, "Tentative");
            }
            if flags & 8 != 0 {
                ui.colored_label(c.warning, "Duplicate address check failed");
            }
        });
    }
    if listed == 0 {
        ui.label("No assigned addresses reported for this interface.");
    }
    if listed > 4
        || doc
            .topology
            .as_ref()
            .is_some_and(|t| t.coverage == Outcome::Truncated)
    {
        if ui
            .link(format!("All address fields · {inventory}"))
            .clicked()
        {
            focus.query = "address".into();
        }
    } else {
        ui.weak("Current network namespace · reachability untested");
    }
}

fn traffic(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let (Some(rx), Some(tx)) = (sample(doc, RX), sample(doc, TX)) else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.strong("Interface traffic");
        if ui.link("Counters").clicked() {
            focus.query = "Traffic".into();
        }
    });
    if let Some((r, t)) = rates(doc) {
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
    for (caption, key, counter) in [("Received", RX, rx), ("Sent", TX, tx)] {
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
    use crate::system::{
        model::{Fact, TrafficSample},
        overview::testing::{panel, sysfs_fixture},
    };
    use egui_kittest::kittest::Queryable;
    use std::path::Path;

    #[test]
    fn traffic_and_tentative_addresses_keep_separate_targets_at_every_width() {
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
}
