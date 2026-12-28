use super::*;
use crate::system::buses::Node;
use crate::system::overview::peripherals::tests::{assert_layout, snapshot};

fn connector() -> Document {
    snapshot(
        "Display connectors",
        "card2-DP-4",
        &[
            ("Display interpretation", "Fixture", ""),
            ("Monitor name", "Desk panel", "edid"),
            ("Connection status", "connected", "status"),
            ("Encoder association", "disabled", "enabled"),
            (
                "Advertised mode names",
                "3840x2160\n1920x1080\n3840x2160\n720x480i",
                "modes",
            ),
            ("EDID physical size", "70×40 cm", "edid"),
            ("EDID manufacturer", "ACM", "edid"),
            (TIMING, "3840×2160 59.94 Hz", "edid"),
            ("Reported DPMS property", "Off", "dpms"),
            ("Monitor name", "Other display", "card2-DP-9/edid"),
        ],
    )
}

#[test]
fn connector_data_stays_scoped_to_selected_path_and_generation() {
    let mut doc = connector();
    assert_eq!(
        headline(&doc).as_deref(),
        Some("Desk panel · card2-DP-4 · connected")
    );
    let view = View::new(&doc).unwrap();
    let port = view.selected().unwrap();
    assert_eq!(port.encoder, "disabled");
    assert_eq!(port.size(), Some((70, 40)));
    assert_layout(&doc, strip, inspector);

    doc.facts[2].value = Some("disconnected".into());
    doc.topology.as_mut().unwrap().nodes.clear();
    let view = View::new(&doc).unwrap();
    let port = view.selected().unwrap();
    assert_eq!(port.identity("Monitor name"), None);
    assert_eq!(port.size(), None);
    assert_eq!(port.modes, None);
    assert_layout(&doc, strip, inspector);
    doc.facts[2].value = Some("connected".into());
    doc.facts[1].retained = true;
    doc.facts[2].observed_generation = Some(9);
    doc.facts[5].value = Some("0×27 cm".into());
    assert_eq!(headline(&doc).as_deref(), Some("card2-DP-4 · Unavailable"));
    assert_eq!(View::new(&doc).unwrap().selected().unwrap().size(), None);
    doc.topology.as_mut().unwrap().retained = true;
    assert!(headline(&doc).is_none());
}

#[test]
fn graphics_card_orders_observed_connections_first_and_handles_incomplete_ports() {
    let mut doc = snapshot(
        "Display connectors",
        "card3",
        &[
            ("Display interpretation", "Fixture", ""),
            ("Connection status", "disconnected", "card3-HDMI-A-2/status"),
            ("Connection status", "connected", "card3-DP-1/status"),
            ("Monitor name", "Studio panel", "card3-DP-1/edid"),
        ],
    );
    assert_layout(&doc, strip, inspector);
    let tree = doc.topology.as_mut().unwrap();
    tree.coverage = Outcome::Truncated;
    for name in ["card3-HDMI-A-2", "card3-DP-2", "card3-DP-1"] {
        tree.nodes.push(Node {
            path: doc.path.join(name),
            parent: Some(0),
            label: "stale label · connected · enabled".into(),
        });
    }
    let view = View::new(&doc).unwrap();
    assert_eq!(view.counts(), "1 connected · 3 ports observed");
    assert_eq!(view.ports[0].identity("Monitor name"), Some("Studio panel"));
    assert_eq!(view.ports[1].status, "Unavailable");
    assert_eq!(view.ports[2].status, "disconnected");
    assert_layout(&doc, strip, inspector);
}

#[test]
fn render_and_legacy_nodes_link_the_primary_card_without_claiming_its_ports() {
    for (name, purpose) in [
        ("renderD128", "GPU rendering"),
        ("controlD64", "Legacy DRM control"),
    ] {
        let mut doc = snapshot(
            "Display connectors",
            name,
            &[
                ("Display interpretation", "Fixture", ""),
                ("Device number", "226:128", "dev"),
                ("Graphics driver", "example", "driver"),
            ],
        );
        let card = doc.path.with_file_name("card4");
        let tree = doc.topology.as_mut().unwrap();
        tree.nodes.push(Node {
            path: card.clone(),
            parent: None,
            label: "card4".into(),
        });
        tree.nodes.push(Node {
            path: card.join("card4-DP-1"),
            parent: Some(1),
            label: "port".into(),
        });
        let view = View::new(&doc).unwrap();
        let fields = view.access_fields();
        assert!(fields.contains(&("Interface", purpose)));
        assert!(fields.contains(&("Device number", "226:128")));
        assert!(fields.contains(&("Primary card", "card4")));
        assert_eq!(view.ports.len(), 1);
        assert!(!headline(&doc).unwrap().contains("connected"));
        assert_layout(&doc, strip, inspector);

        let mut failed = doc.clone();
        failed.facts.clear();
        failed.topology = None;
        failed.last_error = Some("Collector timed out".into());
        failed.retain_failed_values(&doc);
        let cached = View::new(&failed).unwrap();
        let fields = cached.access_fields();
        assert!(fields.contains(&("Interface", purpose)));
        assert!(fields.contains(&("Primary card · last seen", "card4")));
        assert!(cached.ports.is_empty());
        assert!(
            !fields
                .iter()
                .any(|(_, value)| matches!(*value, "example" | "226:128"))
        );
        assert_layout(&failed, strip, inspector);
    }
}

#[test]
fn failed_refresh_keeps_the_display_role_and_one_age_without_replaying_monitor_state() {
    use crate::system::overview::testing::full_strips;

    let connector = connector();
    let primary = snapshot(
        "Display connectors",
        "card2",
        &[
            ("Display interpretation", "Fixture", ""),
            ("Connection status", "connected", "card2-DP-4/status"),
            ("Monitor name", "Desk panel", "card2-DP-4/edid"),
        ],
    );
    for (previous, purpose) in [
        (connector, "Display connector"),
        (primary, "Graphics and display"),
    ] {
        let mut failed = previous.clone();
        failed.facts.clear();
        failed.topology = None;
        failed.last_error = Some("Collector timed out".into());
        failed.retain_failed_values(&previous);
        failed.event_revision = crate::system::events::revision();
        let view = View::new(&failed).unwrap();
        assert!(view.access_fields().contains(&("Interface", purpose)));
        assert!(view.ports.is_empty());
        assert_layout(&failed, strip, inspector);
        for frame in full_strips(&failed, [310., 510., 760.]) {
            let labels = frame.labels.join(" ");
            assert_eq!(labels.matches("Last observation").count(), 1, "{labels}");
            assert!(
                !labels.contains("Desk panel") && !labels.contains("connected"),
                "{labels}"
            );
        }
    }
}
