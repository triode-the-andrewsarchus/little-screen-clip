//! Shared framing, serialization and blocking worker transport for desktop IPC.
use super::{IpcRequest, IpcResponse, MAX_IPC_REQUEST_BYTES, RuntimeDirectory};

// Match the largest existing desktop reader (Shelf inventory). Callers can
// impose tighter limits on individual replies, such as hydrated slot data.
pub const MAX_REPLY_BYTES: u64 = 96 * 1024 * 1024;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Sends one bounded, synchronous IPC request from a worker.
pub fn request(
    request: &IpcRequest,
    timeout: Option<Duration>,
    max_bytes: u64,
    max_request_bytes: usize,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    request_on_send(request, timeout, max_bytes, max_request_bytes, || {})
}

/// Calls `on_send` after preparation succeeds, immediately before writing to the socket.
/// Once this hook runs, a missing reply cannot rule out daemon ownership.
pub fn request_on_send(
    request: &IpcRequest,
    timeout: Option<Duration>,
    max_bytes: u64,
    max_request_bytes: usize,
    on_send: impl FnOnce(),
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let mut encoded = encode_request(request, max_request_bytes)?;
    let runtime = RuntimeDirectory::open()?;
    let mut stream = UnixStream::connect(runtime.socket_path())?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    if let IpcRequest::PushImage { bytes, mime, hand } = request
        && !supports_base64(&mut stream, max_request_bytes)?
    {
        let legacy = Legacy::PushImage {
            bytes,
            mime,
            hand: *hand,
        };
        encoded = BoundedRequest::encode(&legacy, max_request_bytes)?.bytes;
    }
    on_send();
    stream.write_all(&encoded)?;
    read_response(BufReader::new(stream), max_bytes)
}

// Negotiate on the same connection before the ownership handoff. Legacy
// daemons reject the read-only probe and accept the subsequent array frame.
fn supports_base64(
    stream: &mut UnixStream,
    limit: usize,
) -> Result<bool, Box<dyn std::error::Error>> {
    stream.write_all(&encode_request(&IpcRequest::GetCapabilities, limit)?)?;
    match read_response(BufReader::new(stream), 4096)? {
        IpcResponse::Capabilities { base64_images, .. } => Ok(base64_images),
        IpcResponse::Error { .. } => Ok(false),
        _ => Err("Unexpected daemon capability response".into()),
    }
}

fn read_response(
    reader: impl BufRead,
    max_bytes: u64,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let limit = max_bytes.min(MAX_REPLY_BYTES);
    let mut line = Vec::new();
    reader.take(limit + 1).read_until(b'\n', &mut line)?;
    decode_response(&line, limit)
}

/// Validates one complete reply for both synchronous and asynchronous clients.
pub fn decode_response(line: &[u8], limit: u64) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let count = line.len();
    if count == 0 {
        return Err("Daemon closed connection without responding".into());
    }
    if count as u64 > limit {
        return Err(format!("Daemon response exceeds the {limit}-byte limit").into());
    }
    if !line.ends_with(b"\n") {
        return Err("Daemon closed connection before completing its response".into());
    }
    Ok(serde_json::from_slice(line)?)
}

#[derive(serde::Serialize)]
enum Legacy<'a> {
    PushImage {
        bytes: &'a [u8],
        mime: &'a str,
        hand: crate::HandSide,
    },
}

/// Encodes a bounded newline-terminated frame without writing a partial request.
pub fn encode_request(
    request: &IpcRequest,
    limit: usize,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(BoundedRequest::encode(request, limit)?.bytes)
}

struct BoundedRequest {
    bytes: Vec<u8>,
    limit: usize,
}

impl BoundedRequest {
    fn encode(
        request: &impl serde::Serialize,
        limit: usize,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut frame = Self {
            bytes: Vec::new(),
            limit: limit.min(MAX_IPC_REQUEST_BYTES),
        };
        serde_json::to_writer(&mut frame, request)?;
        frame.write_all(b"\n")?;
        Ok(frame)
    }
}

impl Write for BoundedRequest {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other(format!(
                "IPC request exceeds the {}-byte limit. Place this content as a file instead.",
                self.limit
            )));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) mod image_bytes {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Base64(String),
        Legacy(Vec<u8>),
    }

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        if bytes.len() > super::MAX_IPC_REQUEST_BYTES * 3 / 4 {
            return Err(serde::ser::Error::custom(
                "IPC request exceeds the image byte limit",
            ));
        }
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        match Wire::deserialize(deserializer)? {
            Wire::Legacy(bytes) => Ok(bytes),
            Wire::Base64(text) => STANDARD.decode(text).map_err(serde::de::Error::custom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_image_roundtrips_and_legacy_arrays_remain_readable() {
        let request = IpcRequest::PushImage {
            bytes: vec![255; 280 * 1024],
            mime: "image/png".into(),
            hand: crate::HandSide::Left,
        };
        let frame = encode_request(&request, MAX_IPC_REQUEST_BYTES).unwrap();
        assert!(frame.len() < 400 * 1024);
        let IpcRequest::PushImage { bytes, .. } = serde_json::from_slice(&frame).unwrap() else {
            panic!()
        };
        assert_eq!(bytes, vec![255; 280 * 1024]);
        let old = br#"{"PushImage":{"bytes":[0,137,255],"mime":"image/png"}}"#;
        let IpcRequest::PushImage { bytes, .. } = serde_json::from_slice(old).unwrap() else {
            panic!()
        };
        assert_eq!(bytes, [0, 137, 255]);
        let invalid = br#"{"PushImage":{"bytes":"**","mime":"image/png"}}"#;
        assert!(serde_json::from_slice::<IpcRequest>(invalid).is_err());
    }
    #[test]
    fn negotiation_only_selects_compact_encoding_with_explicit_support() {
        for (response, expected) in [
            (
                IpcResponse::Capabilities {
                    version: 1,
                    base64_images: true,
                },
                true,
            ),
            (
                IpcResponse::Capabilities {
                    version: 1,
                    base64_images: false,
                },
                false,
            ),
            (
                IpcResponse::Error {
                    error: "Unknown command".into(),
                },
                false,
            ),
        ] {
            let (mut client, mut daemon) = UnixStream::pair().unwrap();
            serde_json::to_writer(&daemon, &response).unwrap();
            daemon.write_all(b"\n").unwrap();
            assert_eq!(supports_base64(&mut client, 1024).unwrap(), expected);
            let mut probe = String::new();
            BufReader::new(daemon).read_line(&mut probe).unwrap();
            assert!(matches!(
                serde_json::from_str(&probe),
                Ok(IpcRequest::GetCapabilities)
            ));
        }
    }

    #[test]
    fn request_limit_includes_newline_before_handoff() {
        let request = IpcRequest::GetState;
        let body = serde_json::to_vec(&request).unwrap();
        let frame = BoundedRequest::encode(&request, body.len() + 1).unwrap();
        assert_eq!(frame.bytes, [body.as_slice(), b"\n"].concat());
        let sent = std::cell::Cell::new(false);
        let error = request_on_send(&request, None, MAX_REPLY_BYTES, body.len(), || {
            sent.set(true)
        })
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{}-byte limit", body.len()))
        );
        assert!(!sent.get());
    }

    #[test]
    fn desktop_reader_requires_one_complete_bounded_reply() {
        let line = b"{\"Success\":{\"message\":\"ok\"}}\n";
        let limit = line.len() as u64;
        assert!(matches!(
            read_response(&line[..], limit).unwrap(),
            IpcResponse::Success { .. }
        ));
        assert!(read_response(&line[..], limit - 1).is_err());
        assert!(read_response(&line[..line.len() - 1], limit).is_err());
        assert!(
            read_response(&b""[..], limit)
                .unwrap_err()
                .to_string()
                .contains("without responding")
        );
    }
}
