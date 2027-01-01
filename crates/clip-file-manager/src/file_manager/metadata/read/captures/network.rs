use super::*;
use chrono::{DateTime, Utc};
use little_clip_core::engineering::packets;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.ext == "har" {
        let h = clip_file_formats::inspection::http_stats(&snapshot(input.file, 16 << 20)?)?;
        out.text(Field::MediaFormat, "HTTP archive");
        out.number(Field::Requests, h.requests);
        out.number(Field::HttpErrors, h.errors);
        if let Some(n) = h.response_bytes {
            out.bytes(Field::BodyBytes, n);
        }
        if let Some(t) = h.start {
            out.timestamp(Field::TrackStart, t);
        }
        if let Some(t) = h.end {
            out.timestamp(Field::TrackEnd, t);
        }
        if let (Some(a), Some(b)) = (h.start, h.end)
            && let Some(us) = (b - a).num_microseconds()
        {
            duration(out, us as f64 / 1e6);
        }
        return Ok(());
    }
    let s =
        packets::inventory(BufReader::new(input.file), input.cancel).map_err(|e| e.to_string())?;
    out.text(Field::MediaFormat, s.format.kind.extension());
    if !s.complete {
        out.number(Field::PrefixFrames, s.packets);
        return Ok(());
    }
    out.number(Field::Packets, s.packets);
    out.number(Field::Endpoints, s.addresses);
    out.number(Field::Flows, s.flows);
    if let Some(n) = s.interface_drops {
        out.number(Field::Dropped, n);
    }
    if let Some(n) = s.system_drops {
        out.number(Field::OsDrops, n);
    }
    out.text(
        Field::Interface,
        list(s.interfaces.iter().filter_map(|i| i.name.as_deref())),
    );
    let labels = s
        .interfaces
        .iter()
        .map(|i| {
            packets::link_name(i.link_type)
                .map_or_else(|| format!("Link {}", i.link_type), str::to_owned)
        })
        .collect::<Vec<_>>();
    out.text(Field::LinkType, list(labels.iter().map(String::as_str)));
    traffic(out, &s);
    Ok(())
}

fn traffic(out: &mut Summary, s: &packets::Inventory) {
    if s.packets == 0 {
        return;
    }
    let p = &s.protocols;
    for (field, count) in [
        (Field::TcpShare, p.tcp),
        (Field::UdpShare, p.udp),
        (Field::IcmpShare, p.icmp),
        (Field::DnsShare, p.dns),
        (Field::HttpShare, p.http),
        (Field::TlsShare, p.tls),
    ] {
        let value = 100. * count as f64 / s.packets as f64;
        out.measurement(field, value, format!("{value:.2}%"));
    }
    let Some([start, end]) = s.time_ns else {
        return;
    };
    for (field, ns) in [(Field::TrackStart, start), (Field::TrackEnd, end)] {
        if let Ok(sec) = i64::try_from(ns.div_euclid(1_000_000_000))
            && let Some(t) =
                DateTime::<Utc>::from_timestamp(sec, ns.rem_euclid(1_000_000_000) as u32)
        {
            out.timestamp(field, t);
        }
    }
    let seconds = (end - start) as f64 / 1e9;
    duration(out, seconds);
    if seconds > 0. && s.timed == s.packets {
        let rate = s.packets as f64 / seconds;
        out.measurement(Field::PacketRate, rate, format!("{rate:.1}"));
        let kbps = 8e-3 * s.captured_bytes as f64 / seconds;
        out.measurement(
            Field::DataRate,
            kbps,
            waveforms::display_value(kbps * 1000., "bit/s"),
        );
    }
}
