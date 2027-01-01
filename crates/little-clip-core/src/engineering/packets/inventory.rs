//! Passive statistics over bounded packet prefixes. Never retain payloads,
//! display addresses or resolve names for a directory listing.
use super::*;
use std::{collections::HashSet, net::IpAddr};

/// Aggregate facts from a packet capture. Counts cover only the prefix
/// unless `complete` is true. Protocol layers can overlap.
pub struct Inventory {
    pub format: Format,
    pub interfaces: Vec<Interface>,
    pub complete: bool,
    pub packets: u64,
    pub captured_bytes: u64,
    pub time_ns: Option<[i128; 2]>,
    pub timed: u64,
    pub addresses: usize,
    pub flows: usize,
    pub interface_drops: Option<u64>,
    pub system_drops: Option<u64>,
    pub protocols: Protocols,
}

#[derive(Default)]
pub struct Protocols {
    pub tcp: u64,
    pub udp: u64,
    pub icmp: u64,
    pub dns: u64,
    pub http: u64,
    pub tls: u64,
}

#[derive(Default)]
struct Traffic {
    bytes: u64,
    timed: u64,
    time_ns: Option<[i128; 2]>,
    addresses: HashSet<IpAddr>,
    flows: HashSet<ConversationKey>,
    protocols: Protocols,
}

impl Traffic {
    fn add(&mut self, h: PacketHeader, bytes: &[u8]) {
        self.bytes += u64::from(h.captured_len);
        if let Some(ns) = h.time.map(|t| t.unix_nanoseconds()) {
            self.timed += 1;
            let bounds = self.time_ns.get_or_insert([ns; 2]);
            bounds[0] = bounds[0].min(ns);
            bounds[1] = bounds[1].max(ns);
        }
        let (fields, positions) = protocol::describe(h.link_type, bytes);
        for endpoint in [fields.source, fields.destination].into_iter().flatten() {
            let ip = match endpoint {
                Endpoint::V4(ip) => IpAddr::V4(ip),
                Endpoint::V6(ip) => IpAddr::V6(ip),
                Endpoint::Ethernet(_) => continue,
            };
            self.addresses.insert(ip);
        }
        if let Some((key, _)) = ConversationKey::identify(fields) {
            self.flows.insert(key);
        }
        self.protocols.add(fields, positions, bytes);
    }
}

impl Protocols {
    fn add(&mut self, fields: ProtocolFields, positions: protocol::Locations, bytes: &[u8]) {
        self.dns += u64::from(fields.protocol == Protocol::Dns);
        self.icmp += u64::from(matches!(fields.protocol, Protocol::Icmp | Protocol::Icmpv6));
        let Some((kind, range)) = positions.transport else {
            return;
        };
        match kind {
            17 => self.udp += 1,
            6 => {
                self.tcp += 1;
                if let Some(payload) = bytes.get(range).and_then(tcp_payload) {
                    self.http += u64::from(is_http(payload));
                    self.tls += u64::from(matches!(payload, [20..=24, 3, 0..=4, _, _, ..]));
                }
            }
            _ => {}
        }
    }
}

fn tcp_payload(segment: &[u8]) -> Option<&[u8]> {
    let start = usize::from(*segment.get(12)? >> 4) * 4;
    if start < 20 {
        return None;
    }
    segment.get(start..)
}

fn is_http(bytes: &[u8]) -> bool {
    [
        b"HTTP/1.".as_slice(),
        b"GET ",
        b"PUT ",
        b"POST ",
        b"PATCH ",
        b"CONNECT ",
        b"HEAD ",
        b"OPTIONS ",
        b"DELETE ",
        b"TRACE ",
        b"PRI * HTTP/2.0",
    ]
    .iter()
    .any(|prefix| bytes.starts_with(prefix))
}

/// Scans up to 16 MiB of decoded capture data or 100,000 packets. Only the
/// first 512 bytes of each frame are inspected, even for compressed input.
///
/// # Errors
/// Returns an error on malformed data, read failure or cancellation.
pub fn inventory(input: impl BufRead + Seek, cancel: &AtomicBool) -> Result<Inventory, Error> {
    let mut r = Reader::open(input)?;
    r.source.limit = Some(16 << 20);
    if let Container::Ng(ng) = &mut r.container {
        ng.drops = Some(Default::default());
    }
    let mut traffic = Traffic::default();
    let mut bytes = Vec::new();
    let complete = loop {
        match r.next(PROTOCOL_BYTES, &mut bytes, cancel) {
            Ok(Some(row)) if r.row <= 100_000 => traffic.add(row.header, &bytes),
            Ok(Some(_)) | Err(Error::PrefixLimit) => break false,
            Ok(None) => break true,
            Err(e) => return Err(e),
        }
    };
    let interfaces: Vec<_> = r.interfaces().cloned().collect();
    let mut result = Inventory {
        format: r.format(),
        complete,
        interfaces,
        packets: r.row.min(100_000),
        captured_bytes: traffic.bytes,
        timed: traffic.timed,
        time_ns: traffic.time_ns,
        addresses: traffic.addresses.len(),
        flows: traffic.flows.len(),
        protocols: traffic.protocols,
        interface_drops: None,
        system_drops: None,
    };
    if let Container::Ng(ng) = r.container
        && let Some(drops) = ng.drops
        && !result.interfaces.is_empty()
    {
        let total = |field: fn(&ng::Drops) -> Option<u64>| {
            result
                .interfaces
                .iter()
                .try_fold(0u64, |sum, i| sum.checked_add(field(drops.get(&i.id)?)?))
        };
        result.interface_drops = total(|d| d.interface);
        result.system_drops = total(|d| d.system);
    }
    Ok(result)
}
