use super::*;
use egui_extras::Column;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use std::{
    collections::BTreeMap,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
};

const DURATION: Duration = Duration::from_secs(6);
type Services = BTreeMap<String, Service>;

#[derive(Clone)]
struct Service {
    instance: String,
    kind: String,
    endpoint: String,
    addresses: String,
}

impl Service {
    fn cells(&self) -> [&str; 4] {
        [&self.instance, &self.kind, &self.endpoint, &self.addresses]
    }

    fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || self
                .cells()
                .iter()
                .any(|text| text.to_lowercase().contains(q))
    }
}

#[derive(Default)]
pub(super) struct Browser {
    job: Job<Services>,
    filter: String,
    updates: Option<(Instant, Receiver<Services>)>,
    stopped: bool,
}

fn browse(cancel: &AtomicBool, preview: SyncSender<Services>) -> Result<Services> {
    let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let result = collect(&daemon, cancel, preview);
    let _ = daemon.shutdown();
    result
}

fn collect(
    daemon: &ServiceDaemon,
    cancel: &AtomicBool,
    preview: SyncSender<Services>,
) -> Result<Services> {
    let types = daemon
        .browse("_services._dns-sd._udp.local.")
        .map_err(|e| e.to_string())?;
    let mut streams = BTreeMap::new();
    let mut found = Services::new();
    let end = Instant::now() + DURATION;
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
        let mut changed = false;
        for stream in streams.values() {
            for event in stream.try_iter().take(64) {
                changed |= update(&mut found, event);
            }
        }
        if changed {
            let _ = preview.try_send(found.clone());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(found)
}

fn update(found: &mut Services, event: ServiceEvent) -> bool {
    match event {
        ServiceEvent::ServiceResolved(info)
            if found.len() < 500 || found.contains_key(info.get_fullname()) =>
        {
            let mut ips = info
                .get_addresses()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            ips.sort();
            let name = info.get_fullname();
            let instance = name
                .strip_suffix(&info.ty_domain)
                .unwrap_or(name)
                .trim_end_matches('.')
                .replace("\\.", ".")
                .replace("\\\\", "\\");
            let kind = info.ty_domain.trim_end_matches(".local.").to_owned();
            let endpoint = format!(
                "{}:{}",
                info.get_hostname().trim_end_matches('.'),
                info.get_port()
            );
            found.insert(
                name.to_owned(),
                Service {
                    instance,
                    kind,
                    endpoint,
                    addresses: ips.join(", "),
                },
            );
            true
        }
        ServiceEvent::ServiceRemoved(_, name) => found.remove(&name).is_some(),
        _ => false,
    }
}

impl Browser {
    pub(super) fn stop(&mut self) {
        if self.job.task.take().is_some() {
            self.stopped = true;
            self.updates = None;
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        if self.job.poll(ui) {
            self.updates = None;
        }
        ui.horizontal_wrapped(|ui| {
            if self.job.task.is_some() {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
            } else if view::primary(ui, "Browse services", true) {
                self.stopped = false;
                self.job.result = None;
                let (tx, rx) = sync_channel(1);
                self.updates = Some((Instant::now(), rx));
                self.job.start(move |cancel| browse(cancel, tx));
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .desired_width((335_f32).min((ui.available_width() - 72.).max(80.)))
                    .hint_text("Name, service, host, port or address"),
            );
            view::clear_text(ui, &mut self.filter);
            if let Some((started, rx)) = &self.updates {
                if let Ok(partial) = rx.try_recv() {
                    self.job.result = Some(Ok(partial));
                }
                let fraction = (started.elapsed().as_secs_f32() / DURATION.as_secs_f32()).min(1.);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(180.)
                        .text("Listening…"),
                );
            }
            if self.stopped {
                ui.weak("Stopped");
            }
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.controls(ui);
        ui.add_space(7.);
        match &self.job.result {
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            Some(Ok(all)) if !all.is_empty() => self.results(ui, all),
            Some(Ok(_)) if self.updates.is_none() => view::notice(
                ui,
                crate::Icon::Plug,
                "No services received",
                "Only devices advertising through multicast DNS appear here.",
            ),
            _ if self.updates.is_some() => view::notice(
                ui,
                crate::Icon::Signal,
                "Listening for services",
                "Results appear as local devices announce them.",
            ),
            _ => view::notice(
                ui,
                crate::Icon::Plug,
                "Local services",
                "Browse mDNS advertisements for six seconds without connecting to the devices.",
            ),
        }
    }

    fn results(&self, ui: &mut Ui, all: &Services) {
        let q = self.filter.trim().to_lowercase();
        let rows: Vec<_> = all.values().filter(|s| s.matches(&q)).collect();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} of {} services", rows.len(), all.len()));
            if !q.is_empty() && rows.is_empty() {
                ui.weak("No matches for this filter");
            }
            view::copy_action(ui, "Copy table", !rows.is_empty(), || {
                rows.iter()
                    .map(|s| s.cells().join("\t"))
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            ui.weak("Click any cell to copy");
        });
        let w = ui.available_width();
        table(
            ui,
            ["Name", "Service type", "Host and port", "Addresses"],
            [
                Column::initial(w * 0.25),
                Column::initial(w * 0.18),
                Column::initial(w * 0.26),
                Column::remainder(),
            ],
            &rows,
            Service::cells,
        );
    }
}

#[test]
fn advertised_services_filter_by_type_port_and_host() {
    let s = Service {
        instance: "Player".into(),
        kind: "_example._tcp".into(),
        endpoint: "Music.local:6600".into(),
        addresses: "::1".into(),
    };
    for q in ["player", "_tcp", "6600", "music", "::1"] {
        assert!(s.matches(q));
    }
    assert!(!s.matches("printer"));
}

#[test]
fn filtered_services_update_in_place_and_copy_only_the_visible_rows() {
    use egui_kittest::{Harness, kittest::Queryable};
    use mdns_sd::ServiceInfo;

    let service = |name, port| {
        ServiceInfo::new(
            "_example._tcp.local.",
            name,
            "music.local.",
            "192.0.2.12",
            port,
            None,
        )
        .unwrap()
        .as_resolved_service()
    };
    let mut all = Services::new();
    let player = service("Studio 2.1", 6600);
    for info in [
        service("Other", 4300),
        service("Studio 2.1", 5500),
        player.clone(),
    ] {
        update(&mut all, ServiceEvent::ServiceResolved(Box::new(info)));
    }
    assert_eq!(all.len(), 2);
    let mut browser = Browser::default();
    browser.job.result = Some(Ok(all));
    browser.filter = " STUDIO ".into();
    let mut h = Harness::builder()
        .with_size([942., 450.])
        .build_ui_state(|ui, state| state.show(ui), browser);
    h.get_by_label("1 of 2 services");
    h.get_by_label("Copy table").click();
    h.step();
    assert_eq!(
        clip_ui::test_support::copied_text(&h.output().platform_output),
        "Studio 2.1\t_example._tcp\tmusic.local:6600\t192.0.2.12"
    );
    let Some(Ok(all)) = &mut h.state_mut().job.result else {
        unreachable!()
    };
    assert!(update(
        all,
        ServiceEvent::ServiceRemoved(player.ty_domain, player.fullname)
    ));
    h.run();
    h.get_by_label("No matches for this filter");
    h.state_mut().filter.clear();
    h.run();
    h.get_by_label("Other");
}
