use super::{
    AtomicBool, CommandRequest, Duration, Instant, Job, Result, Ui, WorkbenchConfig, command,
    links::Links,
};
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{atomic::Ordering, mpsc},
};

#[derive(Default)]
pub(super) struct Wake {
    mac: String,
    address: String,
    job: Job<String>,
}
fn magic_packet(input: &str) -> Result<[u8; 102]> {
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
    let mut packet = [255; 102];
    for block in packet[6..].as_chunks_mut::<6>().0 {
        block.copy_from_slice(&bytes);
    }
    Ok(packet)
}
fn send_wake(mac: &str, address: &str) -> Result<String> {
    let packet = magic_packet(mac)?;
    let destination = address
        .parse::<Ipv4Addr>()
        .map_err(|_| "Enter a broadcast IPv4 address")?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    socket
        .set_broadcast(true)
        .and_then(|_| socket.send_to(&packet, (destination, 9)))
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Magic packet sent to {destination} for {mac}. Wake-up is not confirmed."
    ))
}
impl Wake {
    pub fn show(&mut self, ui: &mut Ui, links: &mut Links) {
        ui.heading("Wake-on-LAN");
        self.job.poll(ui);
        ui.label("Enter the wired MAC of a device configured to wake from the local network.");
        ui.horizontal(|ui| {
            ui.label("Broadcast subnet");
            links.select(ui);
        });
        let broadcast = links.broadcast().unwrap_or("255.255.255.255");
        egui::Grid::new("wake").min_col_width(225.).show(ui, |ui| {
            ui.label("Destination MAC");
            ui.add(egui::TextEdit::singleline(&mut self.mac).hint_text("00:11:22:33:44:55"));
            ui.end_row();
            ui.label("Broadcast IPv4");
            ui.add(egui::TextEdit::singleline(&mut self.address).hint_text(broadcast));
            ui.end_row();
        });
        if ui
            .add_enabled(
                self.job.task.is_none(),
                egui::Button::new("Send magic packet"),
            )
            .clicked()
        {
            let mac = self.mac.trim().to_owned();
            let ip = if self.address.trim().is_empty() {
                broadcast
            } else {
                self.address.trim()
            }
            .to_owned();
            self.job.result = None;
            self.job.start(move |_| send_wake(&mac, &ip));
        }
        self.job.status(ui);
        if let Some(Ok(msg)) = &self.job.result {
            ui.label(msg);
        }
    }
}

#[derive(Default)]
pub(super) struct Speed {
    entered: bool,
    phase: Option<(usize, Instant)>,
    jobs: [Job<Report>; 2],
}
struct Report {
    mbps: f64,
    retransmits: Option<u64>,
    intervals: Vec<(f64, f64)>,
}
impl Speed {
    pub fn leave(&mut self) {
        self.stop();
        self.entered = false;
    }
    fn stop(&mut self) {
        if let Some((i, _)) = self.phase.take() {
            self.jobs[i].task = None;
            self.jobs[i].result = Some(Err("Stopped".into()));
        }
    }
    fn run(&mut self, i: usize, address: SocketAddr, config: &WorkbenchConfig) {
        let alias = config.lan_speed_ssh.clone();
        self.phase = Some((i, Instant::now()));
        self.jobs[i].start(move |cancel| measure(address, alias.as_deref(), i == 1, cancel));
    }
    pub fn show(&mut self, ui: &mut Ui, config: &WorkbenchConfig) {
        let Some(address) = config
            .lan_speed_target
            .as_deref()
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .filter(|a| a.port() != 0)
        else {
            ui.heading("LAN speed");
            ui.label("Disabled. Set lan_speed_target under [workbench] in config.toml to the iperf3 server’s IP and port, then reopen.");
            ui.monospace("lan_speed_target = \"192.0.2.10:5201\"");
            return;
        };
        if let Some((i, _)) = self.phase
            && self.jobs[i].poll(ui)
        {
            self.phase = None;
            if i == 0 {
                self.run(1, address, config);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("LAN speed");
            ui.monospace(address.to_string());
            ui.weak("iperf3  ·  TCP  ·  5 seconds each");
            if self.phase.is_some() {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
            } else if self.entered && ui.button("Test again").clicked() {
                self.entered = false;
            }
        });
        if !self.entered {
            self.entered = true;
            self.jobs = Default::default();
            self.run(0, address, config);
        }
        ui.weak("Upload runs first, then download. Leaving this tab stops the test.");
        if let Some(alias) = &config.lan_speed_ssh {
            ui.weak(format!("Temporary listener via SSH to {alias}"));
        }
        ui.add_space(10.);
        let peak = self
            .jobs
            .iter()
            .filter_map(|j| j.result.as_ref()?.as_ref().ok())
            .flat_map(|r| r.intervals.iter().map(|(_, v)| *v))
            .fold(0.01_f64, f64::max);
        ui.columns(2, |cols| {
            for (i, (name, color)) in [
                ("↑  Upload", super::chart::GREEN),
                ("↓  Download", super::chart::BLUE),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut cols[i];
                egui::Frame::group(ui.style())
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(242.);
                        ui.label(egui::RichText::new(name).color(color).size(18.).strong());
                        ui.add_space(8.);
                        match &self.jobs[i].result {
                            Some(Ok(report)) => report.show(ui, color, peak),
                            Some(Err(e)) => {
                                ui.colored_label(ui.visuals().error_fg_color, e);
                            }
                            None => self.progress(ui, i),
                        }
                    });
            }
        });
    }

    fn progress(&self, ui: &mut Ui, i: usize) {
        if let Some((phase, start)) = self.phase {
            if phase == i {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "Measuring   {:.1} s",
                        start.elapsed().as_secs_f32()
                    ));
                });
                return;
            }
            ui.weak("Waiting for upload");
        } else {
            ui.weak("Not run");
        }
    }
}
impl Report {
    fn show(&self, ui: &mut Ui, color: egui::Color32, peak: f64) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{:.2}", self.mbps))
                    .size(32.)
                    .strong(),
            );
            ui.weak("Mbps");
        });
        ui.label(format!(
            "{:.2} MB/s   ·   {} retransmissions",
            self.mbps / 8.,
            self.retransmits.map_or("—".into(), |v| v.to_string())
        ));
        ui.separator();
        for &(t, rate) in &self.intervals {
            ui.horizontal(|ui| {
                ui.monospace(format!("{t:.1} s"));
                let (r, _) = ui.allocate_exact_size(
                    egui::vec2((ui.available_width() - 110.).max(20.), 12.),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(r, 3., ui.visuals().extreme_bg_color);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        r.min,
                        egui::vec2(r.width() * (rate / peak) as f32, r.height()),
                    ),
                    3.,
                    color,
                );
                ui.monospace(format!("{rate:.2}"));
            });
        }
    }
}
fn measure(
    address: SocketAddr,
    alias: Option<&str>,
    reverse: bool,
    cancel: &AtomicBool,
) -> Result<Report> {
    let client = || {
        let host = address.ip().to_string();
        let port = address.port().to_string();
        let mut args = vec![
            "-c",
            &host,
            "-p",
            &port,
            "--connect-timeout",
            "2000",
            "-J",
            "-t",
            "5",
        ];
        if reverse {
            args.push("-R");
        }
        let json = command("iperf3", &args, 12, cancel)?;
        speed_report(&json)
    };
    let Some(alias) = alias else { return client() };
    let ssh = listener(address, alias)?;
    with_listener(ssh, cancel, client)
}

fn listener(address: SocketAddr, alias: &str) -> Result<CommandRequest> {
    if alias.is_empty()
        || alias.starts_with('-')
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("Use a simple SSH host alias in lan_speed_ssh".into());
    }
    // Only parsed numeric IP and port values enter the remote command.
    let remote = format!(
        "exec env LC_ALL=C timeout 18s iperf3 -s -1 --forceflush -B {} -p {} >&2",
        address.ip(),
        address.port()
    );
    let ssh = CommandRequest::new("ssh")
        .args([
            "-T",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oConnectTimeout=4",
            alias,
            &remote,
        ])
        .timeout(Duration::from_secs(24))
        .die_with_parent()
        .max_output_bytes(8192);
    Ok(ssh)
}

fn with_listener(
    ssh: CommandRequest,
    cancel: &AtomicBool,
    client: impl FnOnce() -> Result<Report>,
) -> Result<Report> {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut buffer = String::new();
        let observer = move |chunk: &[u8]| {
            if buffer.len() < 8192 {
                buffer.push_str(&String::from_utf8_lossy(chunk));
                if buffer.contains("Server listening on") {
                    let _ = tx.try_send(());
                }
            }
        };
        let server = scope.spawn(|| ssh.run_cancellable_observing_stderr(&stop, observer));
        let ready = Instant::now();
        let result = loop {
            if cancel.load(Ordering::Relaxed) || ready.elapsed() > Duration::from_secs(7) {
                break Err("Timed out waiting for the temporary listener".into());
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(()) => break client(),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Err("SSH listener could not start".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        stop.store(true, Ordering::Relaxed);
        let outcome = server.join().map_err(|_| "Listener worker failed")?;
        if let Ok(out) = outcome
            && !out.status.success()
            && result.is_err()
        {
            return Err(out.stderr_lossy());
        }
        result
    })
}
fn speed_report(text: &str) -> Result<Report> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let end = &json["end"];
    let rate = end["sum_received"]["bits_per_second"]
        .as_f64()
        .ok_or("No receiver throughput reported")?;
    let intervals = json["intervals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let sum = &row["sum"];
            Some((sum["end"].as_f64()?, sum["bits_per_second"].as_f64()? / 1e6))
        })
        .collect();
    Ok(Report {
        mbps: rate / 1e6,
        retransmits: end["sum_sent"]["retransmits"].as_u64(),
        intervals,
    })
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

#[test]
fn listener_requires_an_alias_and_reports_receiver_throughput() {
    let addr = "192.0.2.1:5201".parse().unwrap();
    for alias in ["", "-V", "bad alias", "bad;alias"] {
        assert!(listener(addr, alias).is_err());
    }
    let report = speed_report(
        r#"{"end":{"sum_received":{"bits_per_second":8000000},"sum_sent":{"retransmits":2}}}"#,
    )
    .unwrap();
    assert_eq!(report.mbps, 8.0);
    assert_eq!(report.retransmits, Some(2));
}
