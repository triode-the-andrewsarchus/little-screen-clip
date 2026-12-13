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
            use std::io::Read;
            let mut s = String::new();
            little_clip_core::kernel_interface::open_content(
                std::path::Path::new("/etc/resolv.conf"),
                true,
            )
            .ok()?
            .take(65536)
            .read_to_string(&mut s)
            .ok()?;
            Some(
                s.lines()
                    .filter(|l| l.trim_start().starts_with("nameserver"))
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
    wifi: Series,
}
impl Links {
    pub fn suspend(&mut self) {
        self.pending.task = None;
        self.next = None;
        self.details = None;
        self.wan.task = None;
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
        if let Some(last) = &self.last {
            for dev in &data.devices {
                let old = last
                    .devices
                    .iter()
                    .find(|d| d.ifindex == dev.ifindex && d.ifname == dev.ifname);
                if let (Some(a), Some(b)) = (old.and_then(|d| d.stats64.as_ref()), &dev.stats64) {
                    self.history.entry(dev.ifname.clone()).or_default().push(
                        data.at,
                        data.at.duration_since(last.at).as_secs_f32(),
                        a,
                        b,
                    );
                }
            }
        }
        self.last = Some(data);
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
        let delay = if matches!(page, Page::Info | Page::Wake) {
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
        if self.selected == self.env.route.dev && !self.env.wifi.is_empty() {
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
    pub fn traffic(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Interface traffic");
            self.select(ui);
            ui.weak("Last 2 minutes · 1 second samples");
        });
        self.bandwidth(
            ui,
            &Chart {
                end: Instant::now(),
                seconds: 120.,
                height: 205.,
                style: Style::Traffic,
                ceiling: 0.,
            },
        );
        ui.separator();
        ui.strong("Counters since interface start");
        egui::Grid::new("traffic_totals")
            .striped(true)
            .spacing([20., 6.])
            .show(ui, |ui| {
                for text in [
                    "Interface",
                    "Direction",
                    "Bytes",
                    "Packets",
                    "Errors",
                    "Dropped",
                ] {
                    ui.strong(text);
                }
                ui.end_row();
                if let Some(last) = &self.last {
                    for d in &last.devices {
                        let Some(counts) = &d.stats64 else { continue };
                        for (dir, c) in [("Receive", &counts.rx), ("Send", &counts.tx)] {
                            ui.selectable_value(&mut self.selected, d.ifname.clone(), &d.ifname);
                            ui.label(dir);
                            for n in [c.bytes, c.packets, c.errors, c.dropped] {
                                ui.monospace(n.to_string());
                            }
                            ui.end_row();
                        }
                    }
                }
            });
    }
    pub fn info(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Network details");
            if ui.button("Refresh").clicked() {
                self.next = None;
                self.details = None;
            }
            if self.pending.task.is_some() {
                ui.spinner();
            }
        });
        self.wan.poll(ui);
        egui::Grid::new("net_details")
            .spacing([20., 8.])
            .show(ui, |ui| {
                field(ui, "Default interface", &self.env.route.dev);
                field(ui, "Gateway", self.gateway());
                field(ui, "DNS servers", &self.env.dns);
                if !self.env.wifi.is_empty() {
                    field(ui, "Wi-Fi", self.env.wifi.trim());
                }
                ui.strong("WAN IPv4");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.wan.task.is_none() && !self.gateway().is_empty(),
                            egui::Button::new("Ask router"),
                        )
                        .clicked()
                    {
                        let gateway = self.gateway().to_owned();
                        self.wan.start(move |cancel| wan_address(&gateway, cancel));
                    }
                    if let Some(Ok(ip)) = &self.wan.result {
                        ui.monospace(ip);
                    } else if self.wan.result.is_none() {
                        ui.weak("Local router only · no public IP service");
                    }
                    self.wan.status(ui);
                });
                ui.end_row();
            });
        ui.separator();
        for d in self.devices() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&d.ifname);
                ui.weak(format!("{}   ·   MTU {}", d.operstate, d.mtu));
                if !d.address.is_empty() && d.ifname != "lo" {
                    ui.monospace(format!("MAC  {}", d.address));
                }
            });
            ui.horizontal_wrapped(|ui| {
                for a in &d.addr_info {
                    let label = format!("{}/{}", a.local, a.prefixlen);
                    if ui.button(label).on_hover_text("Copy address").clicked() {
                        ui.ctx().copy_text(a.local.clone());
                    }
                }
            });
            ui.separator();
        }
    }
}
fn field(ui: &mut Ui, key: &str, value: &str) {
    ui.strong(key);
    ui.monospace(if value.is_empty() {
        "Unavailable"
    } else {
        value
    });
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
    Ok(format!(
        "{ip}  ·  router reported, may be behind another NAT"
    ))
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
