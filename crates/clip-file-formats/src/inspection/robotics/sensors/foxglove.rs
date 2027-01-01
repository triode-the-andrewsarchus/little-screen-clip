//! Read selected fields from the published Foxglove protobuf schemas. Borrow
//! payloads and limit the number of repeated fields, including nested ones.
use super::{
    Packet,
    cloud::Layout,
    image::{Pixels, compressed},
};
use crate::inspection::profile::ProtoMessage as Message;

fn parse(data: &[u8]) -> Option<Message<'_>> {
    Message::bounded(data, 512).ok()
}
fn text<'a>(m: &Message<'a>, tag: u32) -> Option<&'a str> {
    let b = m.one(tag).unwrap_or_default();
    if b.len() > 4096 {
        return None;
    }
    std::str::from_utf8(b).ok()
}
fn number(m: &Message<'_>, tag: u32) -> Option<u32> {
    u32::try_from(m.num(tag).unwrap_or_default()).ok()
}
fn double(m: &Message<'_>, tag: u32) -> f64 {
    f64::from_bits(m.num(tag).unwrap_or_default())
}

pub(super) fn decode(name: &str, bytes: &[u8], edge: u32) -> Option<Packet> {
    let m = parse(bytes)?;
    let mut p = Packet::default();
    match name {
        "RawImage" | "CompressedImage" => camera(name, &m, &mut p, edge)?,
        "PointCloud" => points(&m, &mut p, edge)?,
        "FrameTransform" => transform(&m, &mut p)?,
        "FrameTransforms" => {
            for child in m.all(1).take(16) {
                transform(&parse(child)?, &mut p)?;
            }
        }
        _ => measures(name, &m, &mut p)?,
    }
    stamp(name, &m, &mut p);
    Some(p)
}

fn stamp(name: &str, m: &Message<'_>, p: &mut Packet) {
    if !matches!(name, "FrameTransforms" | "JointState") {
        let stamp = if name == "LocationFix" { 6 } else { 1 };
        if let Some(t) = m.one(stamp).and_then(parse) {
            let s = t.num(1).unwrap_or_default();
            p.stamp = s
                .checked_mul(1_000_000_000)
                .and_then(|v| v.checked_add(t.num(2).unwrap_or_default()));
        }
    }
}
fn camera(name: &str, m: &Message<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    match name {
        "CompressedImage" => {
            p.note(text(m, 4)?);
            compressed(p, m.one(2)?, text(m, 3)?, edge)?;
        }
        "RawImage" => {
            p.note(text(m, 7)?);
            Pixels {
                size: [number(m, 2)?, number(m, 3)?],
                encoding: text(m, 4)?,
                little: true,
                step: number(m, 5)?,
                data: m.one(6)?,
            }
            .read(p, edge)?;
        }
        _ => return None,
    }
    Some(())
}

fn measures(name: &str, m: &Message<'_>, p: &mut Packet) -> Option<()> {
    match name {
        "LocationFix" => {
            p.note(text(m, 7)?);
            for (key, name) in [
                (1, "Latitude (°)"),
                (2, "Longitude (°)"),
                (3, "Altitude (m)"),
            ] {
                p.field(name, double(m, key));
            }
        }
        "CameraCalibration" => {
            p.note(text(m, 9)?);
            p.field("Width", number(m, 2)?);
            p.field("Height", number(m, 3)?);
            p.note(text(m, 4)?);
        }
        "PoseInFrame" | "Odometry" => pose(name, m, p)?,
        "JointState" => {
            p.note(text(m, 1)?);
            for (key, label) in [
                (2, "Position"),
                (3, "Velocity"),
                (4, "Acceleration"),
                (5, "Effort"),
            ] {
                if let Some(n) = m.num(key) {
                    p.field(label, f64::from_bits(n));
                }
            }
        }
        "Log" => {
            p.note(text(m, 4)?);
            p.note(text(m, 3)?);
        }
        _ => return None,
    }
    Some(())
}

fn points(m: &Message<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    p.note(text(m, 2)?);
    let mut layout = Layout::default();
    layout.stride = number(m, 4)?;
    for field in m.all(5).take(128) {
        let f = parse(field)?;
        let kind = number(&f, 3)?;
        // Signed and unsigned integer entries are reversed from ROS PointField.
        let kind = match kind {
            1 | 3 | 5 => kind + 1,
            2 | 4 | 6 => kind - 1,
            7..=9 => kind,
            _ => continue,
        };
        layout.add(text(&f, 1)?, number(&f, 2)?, kind as u8);
    }
    let data = m.one(6)?;
    let row = u32::try_from(data.len()).ok()?;
    layout.read(data, [row.checked_div(layout.stride)?, 1, row], p, edge)
}
fn transform(m: &Message<'_>, p: &mut Packet) -> Option<()> {
    let child = text(m, 3)?;
    p.note(&format!("{} → {child}", text(m, 2)?));
    vector(p, child, m.one(4)?, false)?;
    vector(p, child, m.one(5)?, true)
}
fn vector(p: &mut Packet, name: &str, bytes: &[u8], rotation: bool) -> Option<()> {
    let m = parse(bytes)?;
    let prefix = if rotation { "q" } else { "" };
    for (key, axis) in [(1, "x"), (2, "y"), (3, "z"), (4, "w")]
        .into_iter()
        .take(if rotation { 4 } else { 3 })
    {
        p.field(format!("{name} {prefix}{axis}"), double(&m, key));
    }
    Some(())
}

fn pose(name: &str, m: &Message<'_>, p: &mut Packet) -> Option<()> {
    let label = text(m, 2)?;
    let pose = parse(m.one(if name == "Odometry" { 4 } else { 3 })?)?;
    vector(p, label, pose.one(1)?, false)?;
    vector(p, label, pose.one(2)?, true)?;
    Some(())
}
