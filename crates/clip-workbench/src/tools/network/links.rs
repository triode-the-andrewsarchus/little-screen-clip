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

#[derive(Default, Deserialize)]
struct Counter {
    bytes: u64,
    packets: u64,
    errors: u64,
    dropped: u64,
}
#[derive(Default, Deserialize)]
struct Counts {
    rx: Counter,
    tx: Counter,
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
    mtu: u32,
    #[serde(default)]
    address: String,
    #[serde(default)]
    addr_info: Vec<Address>,
    #[serde(alias = "stats")]
    stats64: Option<Counts>,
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
    env: Option<Environment>,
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

fn sample(details: bool, cancel: &AtomicBool) -> Result<Snapshot> {
    let json = command("ip", &["-j", "-s", "address", "show"], 3, cancel)?;
    let devices = serde_json::from_str(&json).map_err(|e| format!("Interface data · {e}"))?;
    Ok(Snapshot {
        at: Instant::now(),
        devices,
        env: details.then(|| environment(cancel)),
    })
}

#[derive(Default)]
struct History {
    rx: Series,
    tx: Series,
}
impl History {
    fn push(&mut self, at: Instant, dt: f32, old: &Counts, new: &Counts) {
        for (line, a, b) in [
            (&mut self.rx, old.rx.bytes, new.rx.bytes),
            (&mut self.tx, old.tx.bytes, new.tx.bytes),
        ] {
            let rate = b
                .checked_sub(a)
                .filter(|_| dt > 0. && dt < 4.)
                .map(|d| d as f32 * 8e-6 / dt);
            line.push_back((at, rate));
            if line.len() > 300 {
                line.pop_front();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Links {
    pending: Job<Snapshot>,
    last: Option<Snapshot>,
    env: Environment,
    history: HashMap<String, History>,
    selected: String,
    next: Option<Instant>,
    details: Option<Instant>,
    wan: Job<String>,
    total: History,
    wifi: Series,
}
impl Links {
    pub fn suspend(&mut self) {
        self.pending.task = None;
        self.next = None;
        self.details = None;
        self.wan = Job::default();
    }
    pub fn gateway(&self) -> &str {
        &self.env.route.gateway
    }
    pub fn broadcast(&self) -> Option<&str> {
        self.devices()
            .iter()
            .find(|d| d.ifname == self.selected)?
            .addr_info
            .iter()
            .find_map(|a| a.broadcast.as_deref())
    }
    fn devices(&self) -> &[Device] {
        self.last.as_ref().map_or(&[], |s| &s.devices)
    }
    fn accept(&mut self, mut data: Snapshot) {
        if let Some(env) = data.env.take() {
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
        }
        data.devices.sort_by_key(|d| {
            (
                d.ifname != self.env.route.dev,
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
        self.record_rates(&data);
        self.last = Some(data);
    }
    fn record_rates(&mut self, data: &Snapshot) {
        let Some(last) = &self.last else { return };
        let mut aggregate = [0f32; 2];
        let mut measured = false;
        for dev in &data.devices {
            let old = last
                .devices
                .iter()
                .find(|d| d.ifindex == dev.ifindex && d.ifname == dev.ifname);
            if let (Some(a), Some(b)) = (old.and_then(|d| d.stats64.as_ref()), &dev.stats64) {
                let history = self.history.entry(dev.ifname.clone()).or_default();
                history.push(data.at, data.at.duration_since(last.at).as_secs_f32(), a, b);
                if dev.ifname != "lo"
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
            if line.len() > 300 {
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
        let delay = if matches!(page, Page::Wake) {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(1)
        };
        if self.pending.task.is_none() && self.next.is_none_or(|at| now >= at) {
            let details = self.details.is_none_or(|at| now >= at);
            if details {
                self.details = Some(now + Duration::from_secs(5));
            }
            self.pending.start(move |c| sample(details, c));
            self.next = Some(now + delay);
        }
        ui.ctx().request_repaint_after(
            self.next
                .unwrap_or(now)
                .saturating_duration_since(now)
                .max(Duration::from_millis(50)),
        );
    }
    pub fn select(&mut self, ui: &mut Ui) {
        let current = self.selected.clone();
        egui::ComboBox::from_id_salt("interface")
            .selected_text(&current)
            .show_ui(ui, |ui| {
                if let Some(last) = &self.last {
                    for dev in &last.devices {
                        ui.selectable_value(
                            &mut self.selected,
                            dev.ifname.clone(),
                            format!("{} · {}", dev.ifname, dev.operstate),
                        );
                    }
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
                self.details = None;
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
        for group in self.devices().chunks(columns) {
            ui.columns(columns, |cols| {
                for (d, ui) in group.iter().zip(cols) {
                    ui.push_id(d.ifindex, |ui| {
                        egui::Frame::group(ui.style())
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                d.details(ui);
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
                                if let Some(c) = &d.stats64 {
                                    ui.collapsing("Interface counters", |ui| c.table(ui));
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
    fn details(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading(&self.ifname);
            let color = if self.operstate == "UP" {
                GREEN
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, format!("● {}", self.operstate));
            ui.weak(format!("MTU {}", self.mtu));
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
impl Counts {
    fn table(&self, ui: &mut Ui) {
        egui::Grid::new(ui.scope_id().with("counters"))
            .min_row_height(22.)
            .striped(true)
            .show(ui, |ui| {
                for text in ["", "Bytes", "Packets", "Errors", "Dropped"] {
                    ui.strong(text);
                }
                ui.end_row();
                for (label, c) in [("Rx", &self.rx), ("Tx", &self.tx)] {
                    ui.label(label);
                    for n in [c.bytes, c.packets, c.errors, c.dropped] {
                        ui.monospace(n.to_string());
                    }
                    ui.end_row();
                }
            });
    }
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
    let n = Counts {
        rx: Counter {
            bytes: 250000,
            ..Default::default()
        },
        ..Default::default()
    };
    h.push(Instant::now(), 2., &Counts::default(), &n);
    assert_eq!(h.rx[0].1, Some(1.));
    h.push(Instant::now(), 1., &n, &Counts::default());
    assert_eq!(h.rx[1].1, None);
}
