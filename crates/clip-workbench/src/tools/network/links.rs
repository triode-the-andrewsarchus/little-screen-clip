use super::{
    AtomicBool, Duration, Instant, Job, Page, Result, Ui,
    chart::{BLUE, Chart, GREEN, Series, Style},
    command,
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, UdpSocket},
};

use little_clip_core::{
    jobs::task::Task,
    rtnetlink::{Query, Traffic},
};
use std::sync::{atomic::Ordering, mpsc};

const INTERVAL: Duration = Duration::from_millis(100);
const HISTORY: usize = 3000; // Five minutes at 10 Hz.

struct Reading {
    at: Instant,
    devices: Vec<Traffic>,
}
impl Reading {
    fn find(&self, index: u32, name: &[u8]) -> Option<&Traffic> {
        self.devices
            .iter()
            .find(|d| d.index == index && d.name == name)
    }
}

struct Sampler {
    task: Task<Result<()>>,
    readings: mpsc::Receiver<Reading>,
}
impl Sampler {
    fn start(ctx: egui::Context) -> Self {
        let (sender, readings) = mpsc::sync_channel(10);
        let task = Task::start_unbounded(&super::JOBS, move |cancel| {
            let mut next = Instant::now();
            while !cancel.load(Ordering::Relaxed) {
                let devices = Query::traffic().map_err(|e| e.to_string())?;
                let at = Instant::now();
                if let Err(mpsc::TrySendError::Disconnected(_)) =
                    sender.try_send(Reading { at, devices })
                {
                    break;
                }
                ctx.request_repaint();
                next += INTERVAL;
                if next <= at {
                    next = at + INTERVAL;
                }
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            Ok(())
        });
        Self { task, readings }
    }
}

#[derive(Deserialize)]
struct Address {
    local: String,
    prefixlen: u8,
    broadcast: Option<String>,
}
#[derive(Deserialize)]
struct Device {
    ifname: String,
    ifindex: u32,
    operstate: String,
    #[serde(skip)]
    speed: LinkSpeed,
    mtu: u32,
    #[serde(default)]
    address: String,
    #[serde(default)]
    addr_info: Vec<Address>,
}
#[derive(Default, Deserialize)]
struct Route {
    dev: String,
    #[serde(default)]
    gateway: String,
}
#[derive(Default)]
struct Environment {
    route: Route,
    dns: String,
    wifi: String,
}
struct Snapshot {
    at: Instant,
    devices: Vec<Device>,
    env: Environment,
}

fn environment(cancel: &AtomicBool) -> Environment {
    let route = command("ip", &["-j", "route", "show", "default"], 2, cancel)
        .ok()
        .and_then(|s| {
            serde_json::from_str::<Vec<Route>>(&s)
                .ok()?
                .into_iter()
                .next()
        })
        .unwrap_or_default();
    let dns = command("resolvectl", &["dns"], 2, cancel)
        .map(|s| {
            s.lines()
                .filter(|l| !l.ends_with(':'))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let servers = super::resolver::system_servers().ok()?;
            Some(
                servers
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        })
        .unwrap_or_default();
    let wifi = command("iw", &["dev", &route.dev, "link"], 2, cancel)
        .ok()
        .filter(|s| s.contains("Connected to"))
        .unwrap_or_default();
    Environment { route, dns, wifi }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct LinkSpeed {
    current: Option<u32>,
    maximum: Option<u32>,
}

impl LinkSpeed {
    fn label(&self) -> String {
        let rate = |mbps: Option<u32>| mbps.map_or_else(|| "—".into(), super::rate);
        format!("{} / {} max", rate(self.current), rate(self.maximum))
    }
}

// ethtool's wildcard JSON repeats keys inside one object across interfaces.
// Its C-locale text groups fields by interface, sometimes in several sections.
fn link_speeds(output: &str) -> HashMap<&str, LinkSpeed> {
    let mut speeds = HashMap::<&str, LinkSpeed>::new();
    for section in output.split("Settings for ").skip(1) {
        let Some((name, fields)) = section.split_once(":\n") else {
            continue;
        };
        let speed = speeds.entry(name).or_default();
        let mut supported = false;
        for line in fields.lines() {
            let line = line.trim();
            let modes = if let Some((key, value)) = line.split_once(':') {
                supported = key == "Supported link modes";
                if key == "Speed" {
                    speed.current = value
                        .trim()
                        .strip_suffix("Mb/s")
                        .and_then(|v| v.parse().ok())
                        .filter(|&n| n > 0);
                }
                value
            } else {
                line
            };
            if supported {
                let fastest = modes
                    .split_whitespace()
                    .filter_map(|mode| {
                        let (rate, _) = mode.split_once("base")?;
                        rate.parse::<u32>().ok().filter(|&n| n > 0)
                    })
                    .max();
                speed.maximum = speed.maximum.max(fastest);
            }
        }
    }
    speeds
}

fn sample(page: Page, cancel: &AtomicBool) -> Result<Snapshot> {
    let json = command("ip", &["-j", "address", "show"], 3, cancel)?;
    let mut devices: Vec<Device> =
        serde_json::from_str(&json).map_err(|e| format!("Interface data · {e}"))?;
    if matches!(page, Page::Info | Page::Calculators)
        && let Ok(output) = command("ethtool", &["*"], 2, cancel)
    {
        let mut speeds = link_speeds(&output);
        for d in &mut devices {
            d.speed = speeds.remove(d.ifname.as_str()).unwrap_or_default();
            if d.is_down() {
                d.speed.current = None;
            }
        }
    }
    Ok(Snapshot {
        at: Instant::now(),
        devices,
        env: environment(cancel),
    })
}

#[derive(Default)]
struct History {
    rx: Series,
    tx: Series,
}
impl History {
    fn push(&mut self, at: Instant, dt: f32, old: &Traffic, new: &Traffic) {
        for (line, a, b) in [
            (&mut self.rx, old.rx.bytes, new.rx.bytes),
            (&mut self.tx, old.tx.bytes, new.tx.bytes),
        ] {
            let rate = b
                .checked_sub(a)
                .filter(|_| dt > 0. && dt < 4.)
                .map(|d| d as f32 * 8e-6 / dt);
            line.push_back((at, rate));
            if line.len() > HISTORY {
                line.pop_front();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Links {
    pending: Job<Snapshot>,
    events: std::collections::VecDeque<(String, String, String)>,
    facts: std::collections::BTreeMap<String, String>,
    devices: Vec<Device>,
    env: Environment,
    history: HashMap<String, History>,
    selected: String,
    next: Option<Instant>,
    sampler: Option<Sampler>,
    previous: Option<Reading>,
    traffic_error: Option<String>,
    wan: Job<String>,
    total: History,
    wifi: Series,
}
#[derive(Clone, Debug)]
pub(super) struct Lan {
    pub name: String,
    pub network: ipnet::Ipv4Net,
    pub broadcast: Ipv4Addr,
}
impl Links {
    pub fn suspend(&mut self) {
        self.pending.task = None;
        self.next = None;
        self.sampler = None;
        self.previous = None;
        self.traffic_error = None;
        self.wan = Job::default();
    }
    pub fn gateway(&self) -> &str {
        &self.env.route.gateway
    }
    pub(super) fn addresses(&self) -> impl Iterator<Item = (&str, ipnet::IpNet)> {
        self.devices.iter().flat_map(|d| {
            d.addr_info.iter().filter_map(|a| {
                Some((
                    d.ifname.as_str(),
                    ipnet::IpNet::new(a.local.parse().ok()?, a.prefixlen).ok()?,
                ))
            })
        })
    }
    pub(super) fn speeds(&self) -> impl Iterator<Item = (&str, u32)> {
        self.devices
            .iter()
            .filter_map(|d| Some((d.ifname.as_str(), d.speed.current?)))
    }
    pub(super) fn lans(&self) -> Vec<Lan> {
        self.devices
            .iter()
            .filter(|d| !d.is_down())
            .flat_map(|d| {
                d.addr_info.iter().filter_map(|a| {
                    let network = ipnet::Ipv4Net::new(a.local.parse().ok()?, a.prefixlen).ok()?;
                    let broadcast = a.broadcast.as_ref()?.parse().ok()?;
                    (network.prefix_len() < 31 && !network.addr().is_loopback()).then(|| Lan {
                        name: d.ifname.clone(),
                        network,
                        broadcast,
                    })
                })
            })
            .collect()
    }

    pub(super) fn events(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Network changes");
            if ui.button("Clear").clicked() {
                self.events.clear();
            }
        });
        ui.weak("Observed on network pages that refresh interface details. Times indicate when the change was detected.");
        egui::Grid::new("link_events")
            .striped(true)
            .max_col_width(ui.available_width() * 0.55)
            .show(ui, |ui| {
                for (time, label, value) in &self.events {
                    ui.monospace(time);
                    ui.strong(label);
                    ui.label(value);
                    ui.end_row();
                }
            });
    }
    fn observe(&mut self, data: &Snapshot) {
        let mut facts = std::collections::BTreeMap::from([
            (
                "Default route".into(),
                format!("{} via {}", data.env.route.dev, data.env.route.gateway),
            ),
            ("DNS".into(), data.env.dns.clone()),
        ]);
        for d in &data.devices {
            let mut ips = d
                .addr_info
                .iter()
                .map(|a| format!("{}/{}", a.local, a.prefixlen))
                .collect::<Vec<_>>();
            ips.sort();
            facts.insert(
                d.ifname.clone(),
                format!("{}  ·  MTU {}  ·  {}", d.operstate, d.mtu, ips.join("  ")),
            );
        }
        let time = chrono::Local::now().format("%F %T").to_string();
        for (key, value) in &facts {
            if self.facts.get(key) != Some(value) {
                self.events
                    .push_front((time.clone(), key.clone(), value.clone()));
            }
        }
        for key in self.facts.keys().filter(|k| !facts.contains_key(*k)) {
            self.events
                .push_front((time.clone(), key.clone(), "Removed".into()));
        }
        self.facts = facts;
        self.events.truncate(500);
    }
    fn accept(&mut self, mut data: Snapshot) {
        self.observe(&data);
        let env = data.env;
        if env.route.gateway != self.env.route.gateway {
            self.wan = Job::default();
        }
        if env.route.dev != self.env.route.dev {
            self.wifi.clear();
        }
        let strength = env.wifi.lines().find_map(|line| {
            line.trim()
                .strip_prefix("signal:")?
                .split_whitespace()
                .next()?
                .parse::<f32>()
                .ok()
        });
        // Shift to a positive scale for the graph. Labels convert back to dBm.
        self.wifi
            .push_back((data.at, strength.map(|db| (100. + db).clamp(0., 100.))));
        if self.wifi.len() > 60 {
            self.wifi.pop_front();
        }
        self.env = env;
        data.devices.sort_by_key(|d| {
            (
                d.ifname != self.env.route.dev,
                d.is_down(),
                d.operstate != "UP",
                d.ifname == "lo",
            )
        });
        self.history
            .retain(|name, _| data.devices.iter().any(|d| d.ifname == *name));
        if !data.devices.iter().any(|d| d.ifname == self.selected) {
            self.selected = data
                .devices
                .iter()
                .find(|d| d.ifname == self.env.route.dev)
                .or(data.devices.first())
                .map(|d| d.ifname.clone())
                .unwrap_or_default();
        }
        self.devices = data.devices;
    }
    fn record_rates(&mut self, data: Reading) {
        let last = self.previous.replace(data);
        let (Some(last), Some(data)) = (last, &self.previous) else {
            return;
        };
        let mut aggregate = [0f32; 2];
        let mut measured = false;
        for b in &data.devices {
            if let Some(a) = last.find(b.index, &b.name) {
                let name = String::from_utf8_lossy(&b.name);
                let history = self.history.entry(name.into_owned()).or_default();
                history.push(data.at, data.at.duration_since(last.at).as_secs_f32(), a, b);
                if b.name != b"lo"
                    && let (Some((_, Some(rx))), Some((_, Some(tx)))) =
                        (history.rx.back(), history.tx.back())
                {
                    aggregate[0] += rx;
                    aggregate[1] += tx;
                    measured = true;
                }
            }
        }
        for (line, rate) in [&mut self.total.rx, &mut self.total.tx]
            .into_iter()
            .zip(aggregate)
        {
            line.push_back((data.at, measured.then_some(rate)));
            if line.len() > HISTORY {
                line.pop_front();
            }
        }
    }
    pub fn poll(&mut self, ui: &mut Ui, page: Page) {
        if self.pending.poll(ui) {
            match self.pending.result.take() {
                Some(Ok(data)) => self.accept(data),
                error => self.pending.result = error,
            }
        }
        if let Some(Err(e)) = &self.pending.result {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        let now = Instant::now();
        if self.pending.task.is_none() && self.next.is_none_or(|at| now >= at) {
            self.pending.start(move |cancel| sample(page, cancel));
            self.next = Some(now + Duration::from_secs(5));
            self.traffic_error = None;
        }
        if matches!(page, Page::Info | Page::Health | Page::Latency) {
            self.poll_traffic(ui);
        }
        ui.ctx().request_repaint_after(
            self.next
                .unwrap_or(now)
                .saturating_duration_since(now)
                .max(Duration::from_millis(50)),
        );
    }
    fn poll_traffic(&mut self, ui: &mut Ui) {
        if let Some(e) = &self.traffic_error {
            ui.weak(format!("Traffic unavailable · {e}"));
            return;
        }
        let sampler = self
            .sampler
            .get_or_insert_with(|| Sampler::start(ui.ctx().clone()));
        if let Some(result) = sampler.task.poll() {
            self.traffic_error = result.map_err(|e| e.to_string()).and_then(|r| r).err();
            self.sampler = None;
            return;
        }
        while let Ok(data) = self.sampler.as_ref().unwrap().readings.try_recv() {
            self.record_rates(data);
        }
    }
    pub fn select(&mut self, ui: &mut Ui) {
        let current = self.selected.clone();
        egui::ComboBox::from_id_salt("interface")
            .selected_text(&current)
            .show_ui(ui, |ui| {
                for dev in &self.devices {
                    ui.selectable_value(
                        &mut self.selected,
                        dev.ifname.clone(),
                        format!("{} · {}", dev.ifname, dev.operstate),
                    );
                }
            });
    }
    pub fn signal(&self, ui: &mut Ui, chart: &Chart) {
        if !self.env.wifi.is_empty() {
            Chart {
                style: Style::Signal,
                ceiling: 100.,
                ..*chart
            }
            .draw(ui, "dBm", &[("Wi-Fi", GREEN, &self.wifi)]);
        }
    }
    pub fn bandwidth(&self, ui: &mut Ui, chart: &Chart) {
        let empty = History::default();
        let h = self.history.get(&self.selected).unwrap_or(&empty);
        chart.draw(
            ui,
            "Mbps",
            &[("Receive", BLUE, &h.rx), ("Send", GREEN, &h.tx)],
        );
    }
    pub fn load_at(&self, at: Instant) -> Option<f32> {
        let h = self.history.get(&self.selected)?;
        let i = h.rx.partition_point(|(t, _)| *t < at);
        let (end, rx) = h.rx.get(i)?;
        (end.duration_since(at) < Duration::from_secs(2)).then_some((*rx)? + h.tx[i].1?)
    }
    pub fn global(&self, ui: &mut Ui, chart: &Chart) {
        chart.draw(
            ui,
            "Mbps",
            &[
                ("Receive", BLUE, &self.total.rx),
                ("Send", GREEN, &self.total.tx),
            ],
        );
    }

    pub fn info(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Network overview");
            if ui.button("Refresh").clicked() {
                self.next = None;

                self.wan = Job::default();
            }
        });
        self.wan.poll(ui);
        if self.wan.task.is_none() && self.wan.result.is_none() && !self.gateway().is_empty() {
            let gateway = self.gateway().to_owned();
            self.wan.start(move |cancel| wan_address(&gateway, cancel));
        }
        let (address, note) = match &self.wan.result {
            Some(Ok(ip)) => (
                ip.as_str(),
                "Router-reported WAN IPv4. An upstream NAT can change your public IP.",
            ),
            Some(Err(e)) => ("Unavailable", e.as_str()),
            None if self.wan.task.is_some() => ("Looking up…", "Querying the local router"),
            None => ("—", "No IPv4 gateway"),
        };
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            egui::Grid::new("route")
                .min_row_height(22.)
                .striped(true)
                .spacing([20., 6.])
                .show(ui, |ui| {
                    field(ui, "Default interface", &self.env.route.dev);
                    field(ui, "Gateway", self.gateway());
                    ui.weak("WAN IPv4");
                    ui.monospace(address).on_hover_text(note);
                    ui.end_row();
                });
            let ui = &mut cols[1];
            ui.strong("DNS servers");
            if self.env.dns.is_empty() {
                ui.weak("Unavailable");
            }
            for line in self.env.dns.lines() {
                ui.add(egui::Label::new(egui::RichText::new(line).monospace()).truncate())
                    .on_hover_text(line);
            }
        });
        if !self.env.wifi.is_empty() {
            ui.collapsing("Wireless link", |ui| {
                ui.monospace(&self.env.wifi);
            });
        }
        ui.add_space(6.);
        ui.separator();
        let end = Instant::now();
        let columns = if ui.available_width() >= 860. { 2 } else { 1 };
        for group in self.devices.chunks(columns) {
            ui.columns(columns, |cols| {
                for (d, ui) in group.iter().zip(cols) {
                    ui.push_id(d.ifindex, |ui| {
                        egui::Frame::group(ui.style())
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                d.details(ui);
                                if !d.is_down() {
                                    let empty = History::default();
                                    let h = self.history.get(&d.ifname).unwrap_or(&empty);
                                    Chart {
                                        style: Style::Traffic,
                                        end,
                                        seconds: 60.,
                                        height: 90.,
                                        ceiling: 0.,
                                    }
                                    .draw(
                                        ui,
                                        "Mbps",
                                        &[("Rx", BLUE, &h.rx), ("Tx", GREEN, &h.tx)],
                                    );
                                }
                                if let Some(c) = self
                                    .previous
                                    .as_ref()
                                    .and_then(|r| r.find(d.ifindex, d.ifname.as_bytes()))
                                {
                                    ui.collapsing("Interface counters", |ui| counter_table(ui, c));
                                }
                            });
                    });
                }
            });
            ui.add_space(4.);
        }
    }
}

impl Device {
    fn is_down(&self) -> bool {
        matches!(self.operstate.as_str(), "DOWN" | "LOWERLAYERDOWN")
    }
    fn details(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(&self.ifname);
            let color = if self.operstate == "UP" {
                GREEN
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, format!("● {}", self.operstate));
            ui.weak(format!("MTU {}", self.mtu));
            if self.speed != LinkSpeed::default() {
                ui.strong(self.speed.label()).on_hover_text("Negotiated rate / fastest mode supported by the local adapter. The cable, peer or advertised modes may limit the negotiated rate.");
            } else {
                ui.weak("Link speed —").on_hover_text("No link speed reported. Physical adapters require ethtool and driver support.");
            }
        });
        let width = (ui.available_width() - 100.).max(100.);
        egui::Grid::new(ui.scope_id().with("addresses"))
            .min_row_height(22.)
            .striped(true)
            .max_col_width(width)
            .spacing([20., 5.])
            .show(ui, |ui| {
                field(ui, "MAC", &self.address);
                for (family, v6) in [("IPv4", false), ("IPv6", true)] {
                    let mut matches = self
                        .addr_info
                        .iter()
                        .filter(|a| a.local.contains(':') == v6)
                        .peekable();
                    if matches.peek().is_none() {
                        field(ui, family, "");
                    }
                    for a in matches {
                        ui.weak(family);
                        let text = format!("{}/{}", a.local, a.prefixlen);
                        if ui
                            .add(
                                egui::Label::new(egui::RichText::new(&text).monospace())
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(format!("{text} · Click to copy"))
                            .clicked()
                        {
                            ui.ctx().copy_text(a.local.clone());
                        }
                        ui.end_row();
                    }
                }
            });
        ui.add_space(4.);
    }
}
fn counter_table(ui: &mut Ui, counts: &Traffic) {
    egui::Grid::new(ui.scope_id().with("counters"))
        .min_row_height(22.)
        .striped(true)
        .show(ui, |ui| {
            for text in ["", "Bytes", "Packets", "Errors", "Dropped"] {
                ui.strong(text);
            }
            ui.end_row();
            for (label, c) in [("Rx", &counts.rx), ("Tx", &counts.tx)] {
                ui.label(label);
                for n in [c.bytes, c.packets, c.errors, c.dropped] {
                    ui.monospace(n.to_string());
                }
                ui.end_row();
            }
        });
}
fn field(ui: &mut Ui, key: &str, value: &str) {
    ui.weak(key);
    ui.monospace(if value.is_empty() { "—" } else { value });
    ui.end_row();
}

fn wan_address(gateway: &str, cancel: &AtomicBool) -> Result<String> {
    let gateway = gateway.parse::<Ipv4Addr>().map_err(|_| "No IPv4 gateway")?;
    let ip = nat_pmp(gateway)
        .or_else(|| {
            let reply = command("upnpc", &["-s"], 6, cancel).ok()?;
            reply.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("ExternalIPAddress = ")?
                    .trim()
                    .parse()
                    .ok()
            })
        })
        .ok_or("Unavailable · router did not report a WAN address via NAT-PMP or UPnP")?;
    Ok(ip.to_string())
}
fn nat_pmp(gateway: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((gateway, 5351)).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(600)))
        .ok()?;
    socket.send(&[0, 0]).ok()?;
    let mut b = [0; 16];
    if socket.recv(&mut b).ok()? != 12 || b[..4] != [0, 128, 0, 0] {
        return None;
    }
    Some(Ipv4Addr::new(b[8], b[9], b[10], b[11]))
}
#[test]
fn rates_use_elapsed_time_and_handle_resets() {
    let mut h = History::default();
    use little_clip_core::rtnetlink::Counter;
    let n = Traffic {
        rx: Counter {
            bytes: 250000,
            ..Default::default()
        },
        ..Default::default()
    };
    h.push(Instant::now(), 2., &Traffic::default(), &n);
    assert_eq!(h.rx[0].1, Some(1.));
    h.push(Instant::now(), 1., &n, &Traffic::default());
    assert_eq!(h.rx[1].1, None);
}

#[test]
fn link_modes_keep_local_maximum_separate_from_negotiated_and_advertised() {
    let speeds = link_speeds(
        "Settings for eth0:
    Supported link modes: 10baseT/Half 100baseT/Full
                           2500baseT/Full 1000baseT/Full
    Advertised link modes: 100baseT/Full
    Link partner advertised link modes: 10000baseT/Full
    Speed: 100Mb/s
Settings for eth1:
    Supported link modes: 56000baseSR4/Full 10000baseKX4/Full
    Speed: Unknown!
Settings for eth0:
    Link detected: yes
Settings for tun0:
    Supported link modes: Not reported
    Speed: Unknown!
",
    );
    assert_eq!(speeds["eth0"].label(), "100 Mbps / 2.5 Gbps max");
    assert_eq!(speeds["eth1"].label(), "— / 56 Gbps max");
    assert_eq!(speeds["tun0"], LinkSpeed::default());
}

#[test]
fn only_down_interfaces_hide_traffic() {
    let mut d: Device =
        serde_json::from_str(r#"{"ifname":"test","ifindex":3,"operstate":"DOWN","mtu":1500}"#)
            .unwrap();
    assert!(d.is_down());
    for state in ["LOWERLAYERDOWN", "UNKNOWN", "UP", "DORMANT"] {
        d.operstate = state.into();
        assert_eq!(d.is_down(), state == "LOWERLAYERDOWN");
    }
}
