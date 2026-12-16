//! Local device address book and explicit Wake-on-LAN requests.
mod book;
mod discover;

use super::{
    AppPalette, Job, Result, Ui,
    chart::{BLUE, GREEN},
    links::{Lan, Links},
};
use crate::tools::view::number_size;
use book::Book;
use egui::{RichText, TextEdit, vec2};
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, UdpSocket},
    time::{SystemTime, UNIX_EPOCH},
};

fn parse_mac(input: &str) -> Result<[u8; 6]> {
    let hex = input.trim().replace([':', '-'], "");
    if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Enter a six-byte MAC address".into());
    }
    let mut bytes = [0u8; 6];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
    }
    if bytes == [0; 6] || bytes[0] & 1 != 0 {
        return Err("Use the target device’s unicast MAC".into());
    }
    Ok(bytes)
}
fn magic_packet(input: &str) -> Result<[u8; 102]> {
    let bytes = parse_mac(input)?;
    let mut packet = [255; 102];
    for block in packet[6..].as_chunks_mut::<6>().0 {
        block.copy_from_slice(&bytes);
    }
    Ok(packet)
}
#[test]
fn magic_packet_repeats_mac_sixteen_times() {
    let packet = magic_packet("02:11:22:33:44:55").unwrap();
    assert_eq!(packet[..6], [255; 6]);
    assert!(
        packet[6..]
            .as_chunks::<6>()
            .0
            .iter()
            .all(|m| *m == [2, 17, 34, 51, 68, 85])
    );
    assert!(magic_packet("not-a-mac").is_err());
}

fn canonical(mac: &str) -> Option<String> {
    let bytes = parse_mac(mac).ok()?;
    Some(
        bytes
            .iter()
            .map(|v| format!("{v:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

#[derive(Clone, Serialize, Deserialize)]
struct Host {
    name: String,
    mac: String,
    ip: String,
    interface: String,
    #[serde(default)]
    subnet: String,
    broadcast: String,
    port: u16,
    check: bool,
}
impl Default for Host {
    fn default() -> Self {
        Self {
            name: String::new(),
            mac: String::new(),
            ip: String::new(),
            interface: String::new(),
            subnet: String::new(),
            broadcast: String::new(),
            port: 9,
            check: false,
        }
    }
}

impl Host {
    fn suggest(lan: &Lan, name: String, ip: Ipv4Addr) -> Self {
        Self {
            name,
            ip: ip.to_string(),
            interface: lan.name.clone(),
            subnet: lan.network.trunc().to_string(),
            ..Default::default()
        }
    }
    fn lan<'a>(&self, lans: &'a [Lan]) -> Option<&'a Lan> {
        let ip = self.ip.trim().parse::<Ipv4Addr>().ok();
        let possible = || {
            lans.iter().filter(|l| {
                self.interface.is_empty()
                    || (l.name == self.interface
                        && (self.subnet.is_empty() || self.subnet == l.network.trunc().to_string()))
            })
        };
        possible()
            .find(|l| ip.is_some_and(|i| l.network.contains(&i)))
            .or_else(|| possible().next())
    }
    fn target(&self, lans: &[Lan]) -> Result<Target> {
        let packet = magic_packet(&self.mac)?;
        let lan = self.lan(lans);
        if lan.is_none() && !self.interface.is_empty() {
            return Err("Select an available LAN interface.".into());
        }
        let destination = if self.broadcast.trim().is_empty() {
            lan.map(|l| l.broadcast).unwrap_or(Ipv4Addr::BROADCAST)
        } else {
            self.broadcast
                .trim()
                .parse()
                .map_err(|_| "Enter a broadcast IPv4 address.")?
        };
        let ip = if self.ip.trim().is_empty() {
            None
        } else {
            Some(
                self.ip
                    .trim()
                    .parse::<Ipv4Addr>()
                    .map_err(|_| "Enter an IPv4 address for the device.")?,
            )
        };
        if self.port == 0 {
            return Err("Choose a nonzero UDP port.".into());
        }
        Ok(Target {
            packet,
            destination,
            source: lan.map_or(Ipv4Addr::UNSPECIFIED, |l| l.network.addr()),
            port: self.port,
            check: ip.filter(|_| self.check),
        })
    }
}
struct Target {
    packet: [u8; 102],
    destination: Ipv4Addr,
    source: Ipv4Addr,
    port: u16,
    check: Option<Ipv4Addr>,
}
impl Target {
    fn send(self) -> Result<Option<Ipv4Addr>> {
        let socket = UdpSocket::bind((self.source, 0)).map_err(|e| e.to_string())?;
        socket
            .set_broadcast(true)
            .and_then(|_| socket.send_to(&self.packet, (self.destination, self.port)))
            .map_err(|e| e.to_string())?;
        Ok(self.check)
    }
}

#[derive(Default)]
pub(in crate::tools) struct Wake {
    book: Option<Book>,
    storage: Job<Book>,
    writer: crate::tools::settings::Writer<Book>,
    inventory: Job<discover::Inventory>,
    edit: Host,
    selected: Option<usize>,
    removing: bool,
    history: Vec<Attempt>,
    notice: Option<String>,
}

struct Attempt {
    description: String,
    mac: String,
    result: Job<String>,
    checking: bool,
}

impl Attempt {
    fn show(&mut self, ui: &mut Ui) {
        self.result.poll(ui);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(&self.description);
            match &self.result.result {
                Some(Ok(status)) => {
                    ui.label(status);
                }
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                None if self.checking => {
                    ui.weak("Sending and checking for a reply…");
                }
                None => {
                    ui.weak("Sending…");
                }
            }
        });
    }
}

impl Wake {
    pub(super) fn leave(&mut self) {
        self.inventory = Job::default();
        for attempt in &mut self.history {
            attempt.result.cancel();
        }
    }
    fn select(&mut self, host: Host, index: Option<usize>) {
        self.edit = host;
        self.selected = index;
        self.removing = false;
        self.notice = None;
    }
    fn poll(&mut self, ui: &Ui) {
        if self.book.is_none() && self.storage.task.is_none() && self.storage.result.is_none() {
            self.storage.start(|_| Book::load());
        }
        if self.storage.poll(ui)
            && let Some(Ok(loaded)) = self.storage.result.take_if(|result| result.is_ok())
        {
            self.book = Some(loaded);
        }
        if self.inventory.task.is_none() && self.inventory.result.is_none() {
            self.inventory.start(discover::load);
        }
        self.inventory.poll(ui);
    }

    fn ready(&self, host: &Host) -> bool {
        !self
            .history
            .iter()
            .any(|a| a.mac == host.mac && a.result.task.is_some())
    }

    fn transmit(&mut self, host: &Host, target: Target) {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86400;
        let label = if host.name.is_empty() {
            &host.mac
        } else {
            &host.name
        };
        let description = format!(
            "{:02}:{:02}:{:02} UTC   {label}   →   {}:{}",
            t / 3600,
            t / 60 % 60,
            t % 60,
            target.destination,
            target.port
        );
        let checking = target.check.is_some();
        // Reachability checks must not occupy the shared external command queue.
        static WAKE: std::sync::LazyLock<little_clip_core::BackgroundJobs> =
            std::sync::LazyLock::new(|| little_clip_core::BackgroundJobs::new(2, 8));
        let task = super::Task::start_unbounded(&WAKE, move |cancel| {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let Some(ip) = target.send().map_err(|e| format!("Send failed · {e}"))? else {
                return Ok("Packet sent · wake unconfirmed".into());
            };
            Ok(super::probe::check_wake(ip, cancel)
                .unwrap_or_else(|e| format!("Sent · ping unavailable · {e}")))
        });
        self.history.insert(
            0,
            Attempt {
                description,
                mac: host.mac.clone(),
                checking,
                result: Job {
                    task: Some(task),
                    result: None,
                },
            },
        );
        self.history.truncate(8);
    }
    pub(in crate::tools) fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        if let Some(saved) = self.writer.poll(ctx) {
            self.notice = Some(
                if self.removing {
                    self.edit = Host::default();
                    self.selected = None;
                    "Device removed"
                } else {
                    self.selected = saved.hosts.iter().position(|h| h.mac == self.edit.mac);
                    "Device saved"
                }
                .into(),
            );
            self.removing = false;
            self.book = Some(saved);
        }
        self.writer.busy()
    }

    fn store(&mut self, ctx: &egui::Context) {
        let Some(mut book) = self.book.clone() else {
            return;
        };
        self.edit.name = self.edit.name.trim().to_owned();
        if self.removing {
            if let Some(i) = self.selected {
                book.hosts.remove(i);
            }
        } else {
            if book
                .hosts
                .iter()
                .enumerate()
                .any(|(i, h)| Some(i) != self.selected && h.mac == self.edit.mac)
            {
                self.notice = Some("Already saved. Select the existing device to edit it.".into());
                return;
            }
            if let Some(i) = self.selected {
                book.hosts[i] = self.edit.clone();
            } else {
                book.hosts.push(self.edit.clone());
            }
        }
        self.storage.result = None;
        self.writer.start(ctx, move || book.write());
    }
    pub(super) fn show(&mut self, ui: &mut Ui, links: &Links, palette: &AppPalette) {
        self.poll(ui);
        let lans = links.lans();
        super::two_panels(ui, |i, ui| {
            ui.add_enabled_ui(self.storage.task.is_none() && !self.writer.busy(), |ui| {
                if i == 0 {
                    egui::ScrollArea::vertical()
                        .id_salt("wake_library")
                        .auto_shrink([false, true])
                        .show(ui, |ui| self.library(ui, &lans));
                } else {
                    self.editor(ui, &lans, palette);
                }
            });
            if i == 1 {
                self.feedback(ui);
            }
        });
    }
    fn feedback(&mut self, ui: &mut Ui) {
        self.storage.status(ui);
        if let Some(message) = &self.writer.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if (self.storage.result.is_some() || self.writer.error.is_some())
            && ui.button("Reload saved devices").clicked()
        {
            self.writer.error = None;
            self.select(Host::default(), None);
            self.book = None;
            self.storage.result = None;
        }
        if !self.history.is_empty() {
            ui.separator();
            ui.strong("Recent attempts");
            for attempt in &mut self.history {
                attempt.show(ui);
            }
        }
    }
    fn library(&mut self, ui: &mut Ui, lans: &[Lan]) {
        ui.horizontal(|ui| {
            ui.heading("Saved devices");
            if ui.button("+ New").clicked() {
                self.select(Host::default(), None);
            }
        });
        ui.add_space(5.);
        let hosts = self.book.as_ref().map_or(&[][..], |b| b.hosts.as_slice());
        let mut selection = None;
        let mut wake = None;
        if hosts.is_empty() {
            ui.weak("Select a local device or enter a MAC address to save your first device.");
        } else {
            for (i, h) in hosts.iter().enumerate() {
                ui.horizontal(|ui| {
                    let target = h.target(lans);
                    if power_button(ui, "Wake", target.is_ok() && self.ready(h), None)
                        .on_hover_text(
                            target
                                .as_ref()
                                .err()
                                .map_or("Send a magic packet", String::as_str),
                        )
                        .clicked()
                    {
                        wake = Some((h.clone(), target.unwrap()));
                    }
                    if device_row(ui, h, self.selected == Some(i), "Saved").clicked() {
                        selection = Some((h.clone(), Some(i)));
                    }
                });
            }
        }
        if let Some(h) = Self::suggestions(ui, lans, hosts, &mut self.inventory) {
            selection = Some((h, None));
        }
        if let Some((host, index)) = selection {
            self.select(host, index);
        }
        if let Some((host, target)) = wake {
            self.transmit(&host, target);
        }
    }
    fn suggestions(
        ui: &mut Ui,
        lans: &[Lan],
        hosts: &[Host],
        inventory: &mut Job<discover::Inventory>,
    ) -> Option<Host> {
        ui.add_space(8.);
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Local suggestions");
            if ui.button("Refresh").clicked() {
                inventory.start(discover::load);
            }
        });
        ui.weak("SSH aliases and cached neighbors. Select one to review.");
        inventory.status(ui);
        let inventory = inventory.result.as_ref()?.as_ref().ok()?;
        let mut suggestions = inventory.suggestions(lans);
        suggestions.retain(|h| {
            !hosts.iter().any(|v| {
                v.mac == h.mac || (!v.ip.is_empty() && v.ip == h.ip && v.interface == h.interface)
            })
        });
        if suggestions.is_empty() {
            ui.weak("No other devices in the local cache.");
        }
        let mut choice = None;
        for h in suggestions {
            let source = if h.name.is_empty() { "Neighbor" } else { "SSH" };
            if device_row(ui, &h, false, source).clicked() {
                choice = Some(h);
            }
        }
        choice
    }
    fn editor(&mut self, ui: &mut Ui, lans: &[Lan], palette: &AppPalette) {
        ui.heading(if self.selected.is_some() {
            "Edit device"
        } else {
            "Quick wake"
        });
        ui.add_space(8.);
        let changed = editor_fields(ui, &mut self.edit, lans);
        if changed {
            self.notice = None;
            self.removing = false;
        }
        let target = self.edit.target(lans);
        if let Ok(t) = &target {
            ui.horizontal_wrapped(|ui| {
                ui.label("Send to");
                ui.monospace(format!("{}:{}", t.destination, t.port));
                if t.source != Ipv4Addr::UNSPECIFIED {
                    ui.label("from");
                    ui.monospace(t.source.to_string());
                }
            });
        } else if let Err(e) = &target {
            if self.edit.mac.is_empty() {
                ui.weak("Use the wired MAC of a device with Wake-on-LAN enabled.");
            } else {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        ui.add_space(8.);
        self.editor_actions(ui, target, palette);
        if self.removing {
            ui.horizontal(|ui| {
                ui.label("Remove this saved device?");
                if ui.button("Confirm").clicked() {
                    self.store(ui.ctx());
                }
                if ui.button("Cancel").clicked() {
                    self.removing = false;
                }
            });
        }
        if let Some(note) = &self.notice {
            ui.label(note);
        }
    }
    fn editor_actions(&mut self, ui: &mut Ui, target: Result<Target>, palette: &AppPalette) {
        let valid = target.is_ok();
        ui.horizontal_wrapped(|ui| {
            if power_button(
                ui,
                "Wake device",
                valid && self.ready(&self.edit),
                Some(palette),
            )
            .clicked()
            {
                self.transmit(&self.edit.clone(), target.unwrap());
            }
            let can_save = self.book.is_some() && !self.edit.name.trim().is_empty() && valid;
            if ui
                .add_enabled(
                    can_save,
                    egui::Button::new(if self.selected.is_some() {
                        "Save changes"
                    } else {
                        "Save device"
                    }),
                )
                .on_disabled_hover_text("Enter a name and a valid MAC to save.")
                .clicked()
            {
                self.removing = false;
                self.store(ui.ctx());
            }
            if self.selected.is_some() && ui.button("Remove").clicked() {
                self.removing = true;
            }
        });
    }
}

fn editor_fields(ui: &mut Ui, h: &mut Host, lans: &[Lan]) -> bool {
    let mut changed = false;
    let width = (ui.available_width() - 155.).clamp(202., 630.);
    egui::Grid::new("wake-fields")
        .spacing([14., 10.])
        .show(ui, |ui| {
            for (label, value, placeholder) in [
                ("Name", &mut h.name, "Optional for quick wake"),
                ("MAC address", &mut h.mac, "00:11:22:33:44:55"),
                ("Device IPv4", &mut h.ip, "Optional for reachability"),
            ] {
                ui.label(label);
                let field = ui.add(
                    TextEdit::singleline(&mut *value)
                        .desired_width(width)
                        .char_limit(96)
                        .hint_text(placeholder),
                );
                changed |= field.changed();
                if label == "MAC address"
                    && field.lost_focus()
                    && let Some(mac) = canonical(value)
                {
                    *value = mac;
                }
                ui.end_row();
            }
            changed |= network_picker(ui, h, lans, width);
            ui.end_row();
            ui.label("Broadcast IPv4");
            let hint = match h.lan(lans) {
                Some(lan) => lan.broadcast.to_string(),
                None if h.interface.is_empty() => Ipv4Addr::BROADCAST.to_string(),
                None => "Unavailable".into(),
            };
            changed |= ui
                .add(
                    TextEdit::singleline(&mut h.broadcast)
                        .desired_width(width)
                        .hint_text(hint)
                        .char_limit(15),
                )
                .changed();
            ui.end_row();
            let port = ui.label("UDP port");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut h.port)
                        .min_size(number_size(ui, "88888"))
                        .range(1..=65535),
                )
                .labelled_by(port.id)
                .changed();
            ui.end_row();
        });
    ui.add_space(8.);
    changed |= ui
        .add_enabled(
            !h.ip.trim().is_empty(),
            egui::Checkbox::new(&mut h.check, "Check for a ping reply for up to 30 seconds"),
        )
        .on_disabled_hover_text("Enter the device IPv4 address to check reachability.")
        .changed();
    changed
}
fn network_picker(ui: &mut Ui, h: &mut Host, lans: &[Lan], width: f32) -> bool {
    let network = ui.label("Network");
    let selected = h
        .lan(lans)
        .map(|lan| {
            if h.interface.is_empty() {
                format!("Auto · {}", lan_label(lan))
            } else {
                lan_label(lan)
            }
        })
        .unwrap_or_else(|| {
            if h.interface.is_empty() {
                "Default route".into()
            } else {
                format!("{} · unavailable", h.interface)
            }
        });
    let mut changed = false;
    egui::ComboBox::from_id_salt("lan")
        .selected_text(selected)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for l in lans {
                let network = l.network.trunc().to_string();
                let active = h.interface == l.name && h.subnet == network;
                if ui.selectable_label(active, lan_label(l)).clicked() && !active {
                    h.interface = l.name.clone();
                    h.subnet = network;
                    changed = true;
                }
            }
            if ui
                .selectable_label(h.interface.is_empty(), "Automatic")
                .clicked()
            {
                h.interface.clear();
                h.subnet.clear();
                changed = true;
            }
        })
        .response
        .labelled_by(network.id);
    if changed {
        h.broadcast.clear();
    }
    changed
}
fn lan_label(l: &Lan) -> String {
    format!("{}   {}", l.name, l.network.trunc())
}

fn device_row(ui: &mut Ui, h: &Host, selected: bool, source: &str) -> egui::Response {
    let label = if h.name.is_empty() { &h.ip } else { &h.name };
    let detail = if h.mac.is_empty() {
        "MAC needed"
    } else {
        &h.mac
    };
    let ip = if h.name.is_empty() { "" } else { &h.ip };
    let size = vec2(ui.available_width(), 59.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let fill = if selected {
        BLUE.gamma_multiply(0.18)
    } else if response.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        ui.visuals().faint_bg_color
    };
    ui.painter().rect_filled(rect, 5., fill);
    if selected {
        ui.painter()
            .rect_stroke(rect, 5., (1.5, BLUE), egui::StrokeKind::Inside);
    }
    let content = rect.shrink2(vec2(10., 5.));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let ui = &mut child;
    ui.style_mut().interaction.selectable_labels = false;
    ui.spacing_mut().item_spacing.y = 2.;
    ui.spacing_mut().interact_size.y = 20.;
    ui.horizontal(|ui| {
        let width = (content.width() - if ip.is_empty() { 0. } else { 155. }).max(60.);
        ui.allocate_ui(vec2(width, 20.), |ui| {
            ui.add(
                egui::Label::new(RichText::new(label).strong())
                    .truncate()
                    .sense(egui::Sense::hover()),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(ip)
                        .monospace()
                        .color(crate::tools::view::trace_color(ui, BLUE)),
                )
                .sense(egui::Sense::hover()),
            );
        });
    });
    let caption = format!(
        "{detail}  ·  {}  ·  {source}",
        if h.interface.is_empty() {
            "Auto"
        } else {
            &h.interface
        }
    );
    ui.add(
        egui::Label::new(RichText::new(caption).monospace().size(14.))
            .truncate()
            .sense(egui::Sense::hover()),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn power_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    palette: Option<&AppPalette>,
) -> egui::Response {
    let text = format!("⏻  {label}");
    match palette {
        Some(p) => ui.add_enabled(
            enabled,
            clip_ui::buttons::ButtonRole::Primary.button(text, p),
        ),
        None => ui.add_enabled(
            enabled,
            egui::Button::new(
                RichText::new(text).color(crate::tools::view::trace_color(ui, GREEN)),
            ),
        ),
    }
}

#[test]
fn targets_keep_the_selected_subnet_and_require_an_explicit_ping_opt_in() {
    let lan = Lan {
        name: "eth0".into(),
        network: "192.168.2.2/24".parse().unwrap(),
        broadcast: "192.168.2.255".parse().unwrap(),
    };
    let mut h = Host::suggest(&lan, "NAS".into(), "192.168.2.7".parse().unwrap());
    assert!(h.target(std::slice::from_ref(&lan)).is_err());
    h.mac = "02-cc-22-33-44-55".into();
    assert_eq!(canonical(&h.mac).unwrap(), "02:CC:22:33:44:55");
    assert!(h.target(&[]).is_err());
    let target = h.target(std::slice::from_ref(&lan)).unwrap();
    assert_eq!(target.destination, lan.broadcast);
    assert_eq!(target.source, lan.network.addr());
    assert_eq!(target.port, 9);
    assert_eq!(target.check, None);
    h.check = true;
    h.port = 7;
    let target = h.target(&[lan]).unwrap();
    assert_eq!(target.check.unwrap().to_string(), h.ip);
    assert_eq!(target.port, 7);
}
#[test]
fn loopback_receives_only_one_complete_wake_packet_on_custom_port() {
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    receiver
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .unwrap();
    let h = Host {
        mac: "02:03:04:05:06:07".into(),
        broadcast: "127.0.0.1".into(),
        port: receiver.local_addr().unwrap().port(),
        ..Default::default()
    };
    h.target(&[]).unwrap().send().unwrap();
    let mut packet = [0; 103];
    assert_eq!(receiver.recv(&mut packet).unwrap(), 102);
    assert_eq!(packet[..102], magic_packet(&h.mac).unwrap());
    receiver.set_nonblocking(true).unwrap();
    assert_eq!(
        receiver.recv(&mut packet).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
