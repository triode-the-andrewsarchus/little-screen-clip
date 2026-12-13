//! Passive suggestions only. Never invoke ssh, expand directives or probe a host.
use super::{Host, Lan, Result, canonical};
use crate::tools::network::{AtomicBool, command};
use serde::Deserialize;
use std::{collections::BTreeMap, net::Ipv4Addr};

#[derive(Deserialize)]
struct Neighbor {
    dst: Ipv4Addr,
    dev: String,
    lladdr: Option<String>,
    #[serde(default)]
    state: Vec<String>,
}

pub(super) fn load(cancel: &AtomicBool) -> Result<Inventory> {
    let config = std::env::home_dir()
        .and_then(|home| {
            little_clip_core::file_source::read_file_snapshot(
                &home.join(".ssh/config"),
                1024 * 1024,
            )
            .ok()
        })
        .unwrap_or_default();
    let json = command("ip", &["-j", "-4", "neigh", "show"], 2, cancel)?;
    Ok(Inventory {
        names: aliases(&String::from_utf8_lossy(&config)),
        neighbors: serde_json::from_str(&json).map_err(|e| e.to_string())?,
    })
}

fn aliases(config: &str) -> BTreeMap<Ipv4Addr, String> {
    let mut names = BTreeMap::new();
    let mut alias = None;
    for line in config.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, args)) = line.split_once([' ', '\t', '=']) else {
            continue;
        };
        let first = args
            .trim_start_matches([' ', '\t', '='])
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('"');
        match key.to_ascii_lowercase().as_str() {
            "match" => alias = None,
            "host" => {
                alias =
                    (!first.is_empty() && !first.contains(['*', '?', '!', '%'])).then_some(first)
            }
            "hostname" => {
                if let (Some(name), Ok(ip)) = (alias.take(), first.parse::<Ipv4Addr>()) {
                    names.entry(ip).or_insert_with(|| name.to_owned());
                }
            }
            _ => {}
        }
    }
    names
}

pub(super) struct Inventory {
    names: BTreeMap<Ipv4Addr, String>,
    neighbors: Vec<Neighbor>,
}

fn local(lan: &Lan, ip: Ipv4Addr) -> bool {
    lan.network.contains(&ip)
        && ip != lan.network.network()
        && ip != lan.broadcast
        && ip != lan.network.addr()
        && !ip.is_loopback()
        && !ip.is_multicast()
        && !ip.is_unspecified()
}
impl Inventory {
    pub(super) fn suggestions(&self, lans: &[Lan]) -> Vec<Host> {
        let mut hosts = BTreeMap::new();
        for lan in lans {
            for (&ip, name) in &self.names {
                if local(lan, ip) {
                    hosts.insert((lan.name.clone(), ip), Host::suggest(lan, name.clone(), ip));
                }
            }
            for n in self
                .neighbors
                .iter()
                .filter(|n| n.dev == lan.name && local(lan, n.dst))
            {
                let Some(mac) = n.lladdr.as_deref().and_then(canonical) else {
                    continue;
                };
                if n.state
                    .iter()
                    .any(|s| matches!(s.as_str(), "FAILED" | "INCOMPLETE" | "NOARP"))
                {
                    continue;
                }
                let host = hosts
                    .entry((lan.name.clone(), n.dst))
                    .or_insert_with(|| Host::suggest(lan, String::new(), n.dst));
                host.mac = mac;
            }
        }
        let mut result: Vec<_> = hosts.into_values().collect();
        result.sort_by_key(|h| (h.name.is_empty(), h.mac.is_empty()));
        result
    }
}

#[test]
fn aliases_match_only_on_link_neighbors_and_leave_missing_macs_empty() {
    let inv=Inventory{
        names:aliases("Host nas\n HostName 192.168.1.2\nHost other\n Hostname=192.168.1.3\nHost remote\n HostName 100.64.5.1\nHost *\n HostName 192.168.1.4\nMatch exec ignored\n HostName 192.168.1.6"),
        neighbors:serde_json::from_str(r#"[{"dev":"eth0","dst":"192.168.1.2","lladdr":"02:11:22:33:44:55"},{"dev":"vpn","dst":"192.168.1.3","lladdr":"02:11:22:33:44:66"}]"#).unwrap()
    };
    let found = inv.suggestions(&[Lan {
        name: "eth0".into(),
        network: "192.168.1.8/24".parse().unwrap(),
        broadcast: "192.168.1.255".parse().unwrap(),
    }]);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].name, "nas");
    assert_eq!(found[0].mac, "02:11:22:33:44:55");
    assert!(found[1].mac.is_empty());
}
