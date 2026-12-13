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
    job: Job<String>,
    reverse: bool,
    started: Option<Instant>,
}
impl Speed {
    pub fn stop(&mut self) {
        if self.job.task.take().is_some() {
            self.job.result = Some(Err("Test stopped".into()));
        }
    }
    pub fn show(&mut self, ui: &mut Ui, config: &WorkbenchConfig) {
        ui.heading("LAN speed");
        self.job.poll(ui);
        let Some(address) = config
            .lan_speed_target
            .as_deref()
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .filter(|a| a.port() != 0)
        else {
            ui.label("Disabled. Set lan_speed_target under [workbench] in config.toml to the iperf3 server’s IP and port, then reopen.");
            ui.monospace("lan_speed_target = \"192.0.2.10:5201\"");
            return;
        };
        ui.monospace(format!("iperf3   ·   {address}   ·   TCP   ·   5 seconds"));
        if let Some(alias) = &config.lan_speed_ssh {
            ui.label(format!(
                "SSH to {alias} starts a temporary one-client listener for this test."
            ));
        }
        ui.weak("This can briefly saturate the link. Leaving this tool stops the test.");
        ui.horizontal(|ui| {
            if self.job.task.is_some() {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
                if let Some(start) = self.started {
                    ui.label(format!("Running   {:.1} s", start.elapsed().as_secs_f32()));
                }
            } else {
                ui.selectable_value(&mut self.reverse, false, "Upload");
                ui.selectable_value(&mut self.reverse, true, "Download");
                if ui.button("Run test").clicked() {
                    let alias = config.lan_speed_ssh.clone();
                    let reverse = self.reverse;
                    self.job.result = None;
                    self.started = Some(Instant::now());
                    self.job
                        .start(move |c| measure(address, alias.as_deref(), reverse, c));
                }
            }
        });
        self.job.status(ui);
        if let Some(Ok(text)) = &self.job.result {
            ui.separator();
            ui.monospace(text);
        }
    }
}
fn measure(
    address: SocketAddr,
    alias: Option<&str>,
    reverse: bool,
    cancel: &AtomicBool,
) -> Result<String> {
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
        speed_report(&json, reverse)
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
    client: impl FnOnce() -> Result<String>,
) -> Result<String> {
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
fn speed_report(text: &str, reverse: bool) -> Result<String> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let end = &json["end"];
    let rate = end["sum_received"]["bits_per_second"]
        .as_f64()
        .ok_or("No receiver throughput reported")?;
    let mut report = format!(
        "{}   {:.2} Mbps   ·   {:.2} MB/s\n",
        if reverse { "Download" } else { "Upload" },
        rate / 1e6,
        rate / 8e6
    );
    if let Some(count) = end["sum_sent"]["retransmits"].as_u64() {
        report.push_str(&format!("Retransmissions   {count}\n"));
    }
    for row in json["intervals"].as_array().into_iter().flatten() {
        let sum = &row["sum"];
        if let (Some(end), Some(bps)) = (sum["end"].as_f64(), sum["bits_per_second"].as_f64()) {
            report.push_str(&format!("\n{end:5.2} s    {:9.2} Mbps", bps / 1e6));
        }
    }
    Ok(report)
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
        true,
    )
    .unwrap();
    assert!(report.contains("Download   8.00 Mbps   ·   1.00 MB/s"));
    assert!(report.contains("Retransmissions   2"));
}
