//! Bounded DNS transactions shared by lookup and health. The resolver address
//! belongs to each reply so a fallback never gets attributed to the first server.
use super::{AtomicBool, Duration, Instant, Result};
use hickory_proto::{
    op::{Message, MessageType, Query, ResponseCode},
    rr::{Name, RecordType},
};
use std::{
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, UdpSocket},
    sync::atomic::Ordering,
};
const WAIT: Duration = Duration::from_secs(2);

pub(super) struct Reply {
    pub message: Message,
    pub server: SocketAddr,
    pub elapsed: Duration,
    pub tcp: bool,
}

pub fn system_servers() -> Result<Vec<IpAddr>> {
    let mut config = String::new();
    little_clip_core::kernel_interface::open_content(
        std::path::Path::new("/etc/resolv.conf"),
        true,
    )
    .and_then(|f| f.take(65536).read_to_string(&mut config))
    .map_err(|e| e.to_string())?;
    let servers: Vec<_> = config
        .lines()
        .filter_map(|l| {
            let mut fields = l.split_whitespace();
            if fields.next()? != "nameserver" {
                return None;
            }
            fields.next()?.parse().ok()
        })
        .take(3)
        .collect();
    if servers.is_empty() {
        return Err("No nameserver in /etc/resolv.conf".into());
    }
    Ok(servers)
}
pub fn servers(value: &str) -> Result<Vec<IpAddr>> {
    if value.is_empty() {
        return system_servers();
    }
    value
        .parse()
        .map(|ip| vec![ip])
        .map_err(|_| "Enter an IPv4 or IPv6 resolver address".into())
}
pub fn name(text: &str, kind: RecordType) -> Result<Name> {
    if kind == RecordType::PTR {
        return text
            .parse::<IpAddr>()
            .map(Name::from)
            .map_err(|_| "PTR needs an IP address".into());
    }
    if text.is_empty() || text.contains(char::is_whitespace) {
        return Err("Enter a DNS name".into());
    }
    // A wire question always ends in the root label, even for input without a final dot.
    let mut parsed = Name::from_utf8(text).map_err(|e| e.to_string())?;
    parsed.set_fqdn(true);
    Ok(parsed)
}

pub fn lookup(
    name: Name,
    kind: RecordType,
    servers: &[IpAddr],
    cancel: &AtomicBool,
) -> Result<Reply> {
    let mut request = Message::query();
    request.metadata.recursion_desired = true;
    request.queries.push(Query::query(name, kind));
    let bytes = request.to_vec().map_err(|e| e.to_string())?;
    let mut last = Err("No DNS server available".into());
    for &ip in servers {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        last =
            exchange(&request, &bytes, SocketAddr::new(ip, 53)).map_err(|e| format!("{ip} · {e}"));
        if last.as_ref().is_ok_and(|r| {
            !matches!(
                r.message.metadata.response_code,
                ResponseCode::ServFail | ResponseCode::Refused
            )
        }) {
            break;
        }
    }
    last
}
pub fn latency(cancel: &AtomicBool) -> Result<f32> {
    let reply = lookup(Name::root(), RecordType::NS, &system_servers()?, cancel)?;
    if reply.message.metadata.response_code != ResponseCode::NoError {
        return Err(reply.message.metadata.response_code.to_string());
    }
    Ok(reply.elapsed.as_secs_f32() * 1000.)
}

fn exchange(request: &Message, bytes: &[u8], server: SocketAddr) -> std::io::Result<Reply> {
    let socket = UdpSocket::bind(if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })?;
    socket.connect(server)?;
    socket.set_read_timeout(Some(WAIT))?;
    let start = Instant::now();
    socket.send(bytes)?;
    let mut buf = [0; 65535];
    let n = socket.recv(&mut buf)?;
    let mut message = validated(request, &buf[..n])?;
    let tcp = message.metadata.truncation;
    if tcp {
        message = retry_tcp(server, bytes, request, &mut buf)?;
        if message.metadata.truncation {
            return Err(std::io::Error::other("Truncated TCP response"));
        }
    }
    Ok(Reply {
        message,
        server,
        elapsed: start.elapsed(),
        tcp,
    })
}
fn retry_tcp(
    server: SocketAddr,
    bytes: &[u8],
    request: &Message,
    buf: &mut [u8],
) -> std::io::Result<Message> {
    let mut stream = TcpStream::connect_timeout(&server, WAIT)?;
    stream.set_write_timeout(Some(WAIT))?;
    stream.write_all(&(bytes.len() as u16).to_be_bytes())?;
    stream.write_all(bytes)?;
    let deadline = Instant::now() + WAIT;
    read_until(&mut stream, &mut buf[..2], deadline)?;
    let len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    read_until(&mut stream, &mut buf[..len], deadline)?;
    validated(request, &buf[..len])
}
fn read_until(stream: &mut TcpStream, mut bytes: &mut [u8], end: Instant) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let left = end
            .checked_duration_since(Instant::now())
            .ok_or(std::io::ErrorKind::TimedOut)?;
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(bytes)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        bytes = &mut bytes[n..];
    }
    Ok(())
}
fn validated(request: &Message, bytes: &[u8]) -> std::io::Result<Message> {
    let reply = Message::from_vec(bytes).map_err(std::io::Error::other)?;
    if reply.metadata.message_type != MessageType::Response
        || reply.metadata.id != request.metadata.id
        || reply.queries != request.queries
        || reply.metadata.op_code != request.metadata.op_code
    {
        return Err(std::io::Error::other("Mismatched DNS response"));
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_names_before_matching_responses() {
        for ty in [RecordType::A, RecordType::AAAA] {
            let mut req = Message::query();
            req.queries
                .push(Query::query(name("example.com", ty).unwrap(), ty));
            let mut reply = Message::from_vec(&req.to_vec().unwrap()).unwrap();
            reply.metadata.message_type = MessageType::Response;
            assert!(validated(&req, &reply.to_vec().unwrap()).is_ok());
            reply.metadata.id ^= 1;
            assert!(validated(&req, &reply.to_vec().unwrap()).is_err());
        }
    }

    #[test]
    fn ptr_uses_reverse_address_and_rejects_invalid_input() {
        assert_eq!(
            name("192.0.2.1", RecordType::PTR).unwrap().to_string(),
            "1.2.0.192.in-addr.arpa."
        );
        assert!(name("example.org", RecordType::PTR).is_err());
        assert!(name("not a domain", RecordType::A).is_err());
        assert!(servers("not an IP").is_err());
    }
}
