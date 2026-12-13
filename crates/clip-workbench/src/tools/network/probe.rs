//! One outstanding request per target. Linux ping datagrams let the kernel
//! supply the identifier and checksum without raw socket privileges.
use super::{AtomicBool, Duration, Instant, JOBS, Result, Task, Ui, chart::Series, command};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, sync_channel},
    },
};

enum Endpoint {
    Echo(UdpSocket, Vec<u8>),
    Web(ureq::Agent, String),
    Resolver,
}

fn resolve(host: &str, cancel: &AtomicBool) -> Result<IpAddr> {
    if let Ok(ip) = host.parse() {
        return Ok(ip);
    }
    if host.is_empty()
        || host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        return Err("Enter a hostname, IP address or HTTP(S) URL".into());
    }
    command("getent", &["ahosts", "--", host], 4, cancel)?
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("Cannot resolve {host}"))
}

impl Endpoint {
    fn open(target: &str, payload: usize, cancel: &AtomicBool) -> Result<Self> {
        if target.starts_with("https://") || target.starts_with("http://") {
            let config = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(2)))
                .max_redirects(0)
                .max_redirects_will_error(false)
                .http_status_as_error(false)
                .build();
            return Ok(Self::Web(
                ureq::Agent::new_with_config(config),
                target.to_owned(),
            ));
        }
        let ip = resolve(target, cancel)?;
        let prot = if ip.is_ipv4() {
            Protocol::ICMPV4
        } else {
            Protocol::ICMPV6
        };
        let addr = SocketAddr::new(ip, 0);
        let socket = Socket::new(Domain::for_address(addr), Type::DGRAM, Some(prot))
            .map_err(|e| format!("ICMP datagram · {e}. Try an HTTP(S) URL."))?;
        socket.connect(&addr.into()).map_err(|e| e.to_string())?;
        let mut data = vec![0; 8 + payload];
        data[0] = if ip.is_ipv4() { 8 } else { 128 };
        Ok(Self::Echo(socket.into(), data))
    }
    fn measure(&mut self, seq: u16, cancel: &AtomicBool) -> Result<f32> {
        let at = Instant::now();
        match self {
            Self::Web(agent, url) => {
                agent.head(url.as_str()).call().map_err(|e| e.to_string())?;
            }
            Self::Resolver => {
                let response = command(
                    "dig",
                    &[
                        "-r",
                        "+time=1",
                        "+tries=1",
                        "+noall",
                        "+comments",
                        "+stats",
                        ".",
                        "NS",
                    ],
                    3,
                    cancel,
                )?;
                if !response.contains("status: NOERROR") {
                    return Err("Resolver did not return NOERROR".into());
                }
                return response
                    .lines()
                    .find_map(|s| {
                        s.strip_prefix(";; Query time: ")?
                            .split_whitespace()
                            .next()?
                            .parse()
                            .ok()
                    })
                    .ok_or("Missing DNS timing".into());
            }
            Self::Echo(socket, data) => echo(socket, data, seq, at).map_err(|e| e.to_string())?,
        }
        Ok(at.elapsed().as_secs_f32() * 1000.)
    }
}

fn echo(socket: &UdpSocket, data: &mut [u8], seq: u16, at: Instant) -> std::io::Result<()> {
    data[6..8].copy_from_slice(&seq.to_be_bytes());
    socket.send(data)?;
    let mut response = [0; 1500];
    let deadline = at + Duration::from_secs(1);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let n = socket.recv(&mut response)?;
        if n >= 8
            && response[0] == if data[0] == 8 { 0 } else { 129 }
            && response[6..8] == data[6..8]
        {
            return Ok(());
        }
    }
    Err(std::io::ErrorKind::TimedOut.into())
}

type Reading = (Instant, Result<f32>);
pub(super) struct Stream {
    pub name: String,
    pub samples: Series,
    pub error: Option<String>,
    pub total: u64,
    pub missed: u64,
    pub failures: std::collections::VecDeque<String>,
    pub max_ms: f32,
    pub max_gap: Duration,
    last_reply: Option<Instant>,
    worker: Option<Task<Result<()>>>,
    rx: Receiver<Reading>,
}
impl Stream {
    pub fn start(target: Option<String>, period: u64, payload: usize) -> Self {
        let (tx, rx) = sync_channel(256);
        let name = target.clone().unwrap_or_else(|| "DNS resolver".into());
        let worker = Task::start_unbounded(&JOBS, move |cancel| {
            let mut endpoint = match target {
                Some(target) => Endpoint::open(&target, payload, cancel)?,
                None => Endpoint::Resolver,
            };
            let mut seq = 0u16;
            while !cancel.load(Ordering::Relaxed) {
                let start = Instant::now();
                seq = seq.wrapping_add(1);
                let value = endpoint.measure(seq, cancel);
                let delay = if value.is_err() {
                    period.max(250)
                } else {
                    period
                };
                if tx.try_send((Instant::now(), value)).is_err() {
                    return Err("Sampling paused because the display fell behind".into());
                }
                let due = start + Duration::from_millis(delay);
                while !cancel.load(Ordering::Relaxed) && Instant::now() < due {
                    std::thread::sleep(
                        due.saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(40)),
                    );
                }
            }
            Ok(())
        });
        Self {
            name,
            samples: Series::new(),
            error: None,
            total: 0,
            missed: 0,
            failures: Default::default(),
            max_ms: 0.,
            max_gap: Duration::ZERO,
            last_reply: None,
            worker: Some(worker),
            rx,
        }
    }
    pub fn stop(&mut self) {
        self.worker = None;
    }
    pub fn running(&self) -> bool {
        self.worker.is_some()
    }
    pub fn poll(&mut self, ui: &Ui) {
        if !self.running() {
            return;
        }
        for (at, v) in self.rx.try_iter() {
            self.total += 1;
            self.missed += u64::from(v.is_err());
            self.error = v.as_ref().err().cloned();
            if let Ok(ms) = v {
                self.max_ms = self.max_ms.max(ms);
                if let Some(last) = self.last_reply.replace(at) {
                    self.max_gap = self.max_gap.max(at.duration_since(last));
                }
            }
            if let Err(reason) = &v {
                let utc = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .saturating_sub(at.elapsed())
                    .as_secs()
                    % 86400;
                self.failures.push_front(format!(
                    "{:02}:{:02}:{:02} UTC   #{}   {}",
                    utc / 3600,
                    utc / 60 % 60,
                    utc % 60,
                    self.total,
                    reason.chars().take(160).collect::<String>()
                ));
                self.failures.truncate(32);
            }
            self.samples.push_back((at, v.ok()));
            while self.samples.len() > 12000 {
                self.samples.pop_front();
            }
        }
        if let Some(out) = self.worker.as_ref().and_then(Task::poll) {
            self.worker = None;
            self.error = out.map_err(|e| e.to_string()).and_then(|r| r).err();
        }
        if self.running() {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
    }
}
#[test]
fn linux_echo_loopback() {
    let cancel = AtomicBool::new(false);
    let Ok(mut probe) = Endpoint::open("127.0.0.1", 32, &cancel) else {
        return;
    };
    assert!(probe.measure(3, &cancel).unwrap() >= 0.);
}

#[test]
fn web_probe_measures_a_local_head_response() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/latency", listener.local_addr().unwrap());
    let cancel = AtomicBool::new(false);
    let mut endpoint = Endpoint::open(&url, 0, &cancel).unwrap();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0; 1024];
        let n = conn.read(&mut buf).unwrap();
        assert!(buf[..n].starts_with(b"HEAD /latency "));
        conn.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    endpoint.measure(1, &cancel).unwrap();
    server.join().unwrap();
}
