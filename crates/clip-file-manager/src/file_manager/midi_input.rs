//! Shared hotplug reconciliation; callers own routing and bounded event delivery.
use std::collections::{HashMap, HashSet};

pub(super) type Connections = HashMap<String, midir::MidiInputConnection<()>>;

#[derive(Default)]
pub(super) struct RefreshOutcome {
    pub removed: bool,
    pub error: Option<String>,
}

/// Reports disappearing inputs independently from connection failures.
pub(super) fn refresh(
    connections: &mut Connections,
    name: &str,
    callback: impl Fn(&[u8]) + Clone + Send + 'static,
) -> RefreshOutcome {
    let inventory = match midir::MidiInput::new(name) {
        Ok(inventory) => inventory,
        Err(error) => {
            return RefreshOutcome {
                error: Some(error.to_string()),
                ..Default::default()
            };
        }
    };
    // Optional device-name prefix also confines private acceptance to its owned source.
    let prefix = std::env::var("LITTLE_CLIP_MIDI_INPUT_PREFIX").ok();
    let ports: Vec<_> = inventory
        .ports()
        .into_iter()
        .filter(|port| {
            prefix.as_ref().is_none_or(|prefix| {
                inventory
                    .port_name(port)
                    .is_ok_and(|name| name.starts_with(prefix))
            })
        })
        .map(|port| (port.id(), port))
        .collect();
    reconcile(connections, ports, |port| {
        let mut input = midir::MidiInput::new(name).map_err(|error| error.to_string())?;
        input.ignore(midir::Ignore::All);
        let callback = callback.clone();
        input
            .connect(&port, name, move |_, bytes, _| callback(bytes), ())
            .map_err(|error| error.to_string())
    })
}

fn reconcile<Port, Connection>(
    connections: &mut HashMap<String, Connection>,
    ports: Vec<(String, Port)>,
    mut connect: impl FnMut(Port) -> Result<Connection, String>,
) -> RefreshOutcome {
    let ids: HashSet<_> = ports.iter().map(|(id, _)| id.as_str()).collect();
    let old = connections.len();
    connections.retain(|id, _| ids.contains(id.as_str()));
    let removed = old != connections.len();
    let mut errors = Vec::new();
    for (id, port) in ports {
        if let std::collections::hash_map::Entry::Vacant(entry) = connections.entry(id) {
            match connect(port) {
                Ok(connection) => {
                    entry.insert(connection);
                }
                Err(error) => errors.push(error),
            }
        }
    }
    RefreshOutcome {
        removed,
        error: (!errors.is_empty()).then(|| errors.join("; ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_new_ports_preserve_existing_connections_and_report_actual_removal() {
        let mut connections = HashMap::from([("working".to_owned(), 42)]);
        let actual_ports = || {
            vec![
                ("working".into(), "working"),
                ("busy".into(), "busy"),
                ("new".into(), "new"),
            ]
        };
        let connect = |port| match port {
            "busy" => Err("busy port".into()),
            "new" => Ok(7),
            _ => panic!("Existing connection was reopened"),
        };
        let stable = reconcile(&mut connections, actual_ports(), connect);
        assert!(!stable.removed);
        assert_eq!(stable.error.as_deref(), Some("busy port"));
        assert_eq!(connections["working"], 42);
        assert_eq!(connections["new"], 7);

        let absent = reconcile(
            &mut connections,
            actual_ports()
                .into_iter()
                .filter(|(_, port)| *port != "working")
                .collect(),
            connect,
        );
        assert!(absent.removed);
        assert_eq!(absent.error.as_deref(), Some("busy port"));
        assert_eq!(connections, HashMap::from([("new".to_owned(), 7)]));
    }
}
