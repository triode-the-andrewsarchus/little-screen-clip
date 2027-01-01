//! Decode common payloads without evaluating schemas supplied by a file.
mod cloud;
mod foxglove;
mod image;
mod motion;
mod ros;
use super::{Frame, ImageThumbnail, Point, wire::Wire};

#[derive(Default)]
pub(super) struct Packet {
    pub stamp: Option<u64>,
    pub fields: Vec<(String, f64)>,
    pub detail: String,
    pub frame: Option<Frame>,
}

impl Packet {
    fn field(&mut self, name: impl Into<String>, v: impl Into<f64>) {
        let number = v.into();
        if number.is_finite() && self.fields.len() < 128 {
            self.fields.push((name.into(), number))
        }
    }
    fn note(&mut self, text: &str) {
        if text.is_empty() || self.detail.len() > 768 {
            return;
        }
        if !self.detail.is_empty() {
            self.detail.push_str(" · ")
        }
        self.detail.extend(text.chars().take(512));
    }
    fn points(&mut self, points: Vec<Point>) {
        if !points.is_empty() {
            self.frame = Some(Frame::Points(points))
        }
    }
}

pub(super) fn decode(schema: &str, encoding: &str, bytes: &[u8], edge: u32) -> Packet {
    let name = schema.rsplit(['/', '.']).next().unwrap_or_default();
    let packet = match encoding {
        "ros1" => ros::decode(schema, Wire::plain(bytes), edge),
        "cdr" => Wire::cdr(bytes).and_then(|r| ros::decode(schema, r, edge)),
        "protobuf" if schema.starts_with("foxglove.") => foxglove::decode(name, bytes, edge),
        "json" if bytes.len() <= 65536 => json(bytes),
        _ => None,
    };
    packet.unwrap_or_else(|| {
        let mut packet = Packet::default();
        let n = bytes.len().min(32);
        packet.detail = format!("{} bytes · {:02X?}", bytes.len(), &bytes[..n]);
        packet
    })
}

fn json(bytes: &[u8]) -> Option<Packet> {
    let value = serde_json::from_slice(bytes).ok()?;
    let mut packet = Packet::default();
    collect(&mut packet, "", &value, 0);
    if packet.fields.is_empty() && packet.detail.is_empty() {
        return None;
    }
    Some(packet)
}
fn collect(p: &mut Packet, key: &str, v: &serde_json::Value, depth: usize) {
    if depth >= 6 || key.len() > 128 || p.fields.len() >= 64 {
        return;
    }
    match v {
        serde_json::Value::Object(o) => {
            for (name, item) in o.iter().take(64) {
                let path = if key.is_empty() {
                    name.clone()
                } else {
                    format!("{key}.{name}")
                };
                collect(p, &path, item, depth + 1);
            }
        }
        serde_json::Value::Array(a) => {
            for (index, item) in a.iter().take(12).enumerate() {
                collect(p, &format!("{key}[{index}]"), item, depth + 1);
            }
        }
        serde_json::Value::Number(n) => {
            if let Some(v) = n.as_f64() {
                p.field(if key.is_empty() { "value" } else { key }, v)
            }
        }
        serde_json::Value::Bool(v) => p.field(key, u8::from(*v)),
        serde_json::Value::String(text) => p.note(text),
        _ => {}
    }
}
