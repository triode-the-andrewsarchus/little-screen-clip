use super::{events::Trace, *};
use serde::Deserialize;
use serde_json::Value;

pub(super) fn recognizes(head: &[u8]) -> bool {
    let s = String::from_utf8_lossy(head);
    let s = s.trim_start_matches('\u{feff}').trim_start();
    (s.starts_with('[') || s.starts_with('{') && s.contains("\"traceEvents\""))
        && s.contains("\"ph\"")
        && s.contains("\"ts\"")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Event {
    ph: String,
    ts: Option<f64>,
    dur: Option<f64>,
    name: String,
    cat: String,
    pid: Value,
    tid: Value,
}
fn track(e: &Event) -> Arc<str> {
    label(&format!("PID {} · TID {}", e.pid, e.tid))
}

// Stream the event array without materializing arbitrary arguments, stack
// frame tables or unrelated top-level metadata.
struct Records<'a> {
    trace: &'a mut Trace,
    token: &'a AtomicBool,
}
impl<'de> serde::de::DeserializeSeed<'de> for Records<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}
impl<'de> serde::de::Visitor<'de> for Records<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a trace event list")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(
        self,
        mut m: A,
    ) -> std::result::Result<(), A::Error> {
        while let Some(k) = m.next_key::<String>()? {
            if k == "traceEvents" {
                m.next_value_seed(Records {
                    trace: self.trace,
                    token: self.token,
                })?;
            } else {
                m.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        Ok(())
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        self,
        mut s: A,
    ) -> std::result::Result<(), A::Error> {
        while let Some(e) = s.next_element::<Event>()? {
            check(self.token).map_err(serde::de::Error::custom)?;
            if self.trace.full() {
                self.trace.partial = true;
                while s.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                break;
            }
            let Some(t) = e.ts else { continue };
            let track = track(&e);
            let name = label(&e.name);
            match e.ph.as_str() {
                "B" => self.trace.begin(track, name, t),
                "E" => self.trace.end(track, t),
                "X" if e.dur.is_some() => {
                    self.trace
                        .push(track, name, t, e.dur, label(&e.cat).to_string())
                }
                "i" | "I" | "R" | "C" => self.trace.push(
                    track,
                    name,
                    t,
                    None,
                    format!("{} · {}", e.ph, label(&e.cat)),
                ),
                "M" => (),
                _ => self.trace.partial = true,
            }
        }
        Ok(())
    }
}
pub(super) fn parse(data: &[u8], token: &AtomicBool) -> Result<Report> {
    let mut trace = Trace::default();
    let mut de =
        serde_json::Deserializer::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data));
    serde::Deserializer::deserialize_any(
        &mut de,
        Records {
            trace: &mut trace,
            token,
        },
    )
    .map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    trace.finish("Chrome trace", "µs", token)
}
