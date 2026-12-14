use super::*;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use std::collections::BTreeMap;
type Services = BTreeMap<String, String>;
#[derive(Default)]
pub(super) struct Browser {
    job: Job<Services>,
    filter: String,
}
fn browse(cancel: &AtomicBool) -> Result<Services> {
    let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let result = collect(&daemon, cancel);
    let _ = daemon.shutdown();
    result
}
fn collect(daemon: &ServiceDaemon, cancel: &AtomicBool) -> Result<Services> {
    let types = daemon
        .browse("_services._dns-sd._udp.local.")
        .map_err(|e| e.to_string())?;
    let mut streams = BTreeMap::new();
    let mut found = Services::new();
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
        for event in types.try_iter().take(50) {
            if let ServiceEvent::ServiceFound(_, kind) = event
                && streams.len() < 64
                && !streams.contains_key(&kind)
                && let Ok(stream) = daemon.browse(&kind)
            {
                streams.insert(kind, stream);
            }
        }
        for stream in streams.values() {
            for event in stream.try_iter().take(64) {
                match event {
                    ServiceEvent::ServiceResolved(info) if found.len() < 500 => {
                        found.insert(
                            info.get_fullname().to_string(),
                            format!(
                                "{}:{}   {}",
                                info.get_hostname(),
                                info.get_port(),
                                info.get_addresses()
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        );
                    }
                    ServiceEvent::ServiceRemoved(_, name) => {
                        found.remove(&name);
                    }
                    _ => {}
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(found)
}
impl Browser {
    pub(super) fn stop(&mut self) {
        self.job.task = None;
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.job.task.is_some() {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
            } else if ui.button("Browse services").clicked() {
                self.job.start(browse);
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter).hint_text("Filter name or address"),
            );
            self.job.poll(ui);
            self.job.status(ui);
        });
        ui.weak("Queries local mDNS advertisements for six seconds. No connection is made to advertised services.");
        if let Some(Ok(rows)) = &self.job.result {
            ui.heading(format!("{} advertised services", rows.len()));
            let q = self.filter.to_lowercase();
            for (name, addr) in rows {
                if name.to_lowercase().contains(&q) || addr.to_lowercase().contains(&q) {
                    ui.separator();
                    ui.strong(name);
                    ui.monospace(addr);
                }
            }
        }
    }
}
