//! User-level network diagnostics. All external commands and probes run off the UI thread.
mod calc;
mod chart;
mod dns;
mod events;
mod inspect;
mod lan;
mod links;
mod monitor;
mod probe;
mod resolver;
mod services;
mod wake;
mod web;
pub(crate) use web::run_network_probe;

use super::view;
use crate::{
    AppPalette,
    ui_tabs::{Tab, TabBar},
};
use egui::Ui;
use little_clip_core::{
    BackgroundJobs, config::WorkbenchConfig, jobs::task::Task, process::CommandRequest,
};
use std::{
    sync::{LazyLock, atomic::AtomicBool},
    time::{Duration, Instant},
};

// The traffic sampler and up to three simultaneous health probes run until
// cancelled. Keep them off the shared pool used for finite requests.
static STREAMS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(4, 12));
static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::External, 3, 12));
type Result<T> = std::result::Result<T, String>;

struct Job<T> {
    task: Option<Task<Result<T>>>,
    result: Option<Result<T>>,
}
impl<T> Default for Job<T> {
    fn default() -> Self {
        Self {
            task: None,
            result: None,
        }
    }
}
impl<T: Send + 'static> Job<T> {
    fn start(&mut self, f: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static) {
        self.task = Some(Task::start_unbounded(&JOBS, f));
    }
    fn cancel(&mut self) {
        if self.task.take().is_some() {
            self.result = Some(Err("Stopped when leaving this tool".into()));
        }
    }
    fn poll(&mut self, ui: &Ui) -> bool {
        let Some(task) = &self.task else { return false };
        if let Some(result) = task.poll() {
            self.result = Some(result.map_err(|e| e.to_string()).and_then(|r| r));
            self.task = None;
            true
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            false
        }
    }
    fn status(&self, ui: &mut Ui) {
        if self.task.is_some() {
            ui.spinner();
        }
        if let Some(Err(e)) = &self.result {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }
}

fn command(program: &str, args: &[&str], seconds: u64, cancel: &AtomicBool) -> Result<String> {
    let out = CommandRequest::new(program)
        .args(args.iter().copied())
        .env("LC_ALL", "C")
        .die_with_parent()
        .timeout(Duration::from_secs(seconds))
        .max_output_bytes(2 * 1024 * 1024)
        .run_cancellable(cancel)
        .map_err(|e| format!("{program} · {e}"))?;
    if out.stdout_truncated {
        return Err(format!("{program} output exceeded 2 MiB"));
    }
    if !out.status.success() {
        let msg = if out.stderr.is_empty() {
            out.stdout_lossy()
        } else {
            out.stderr_lossy()
        };
        return Err(format!(
            "{program} · {} · {}",
            out.status,
            msg.trim().chars().take(400).collect::<String>()
        ));
    }
    Ok(out.stdout_lossy())
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    #[default]
    Info,
    Health,
    Latency,
    Ping,
    Connections,
    Dns,
    Speed,
    Calculators,
    Wake,
    Http,
    Tls,
    Url,
    Services,
    Events,
    Wifi,
}

#[derive(Default)]
pub(super) struct Network {
    web: web::Web,
    services: services::Browser,
    page: Page,
    links: links::Links,
    monitors: [monitor::Monitor; 3],
    connections: inspect::Connections,
    dns: dns::Dns,
    speed: lan::Speed,
    pub(super) wake: wake::Wake,
    calculators: calc::Calculators,
}
const PAGES: [(Page, &str); 15] = {
    use Page::*;
    [
        (Info, "Quick info"),
        (Health, "Health"),
        (Latency, "Latency"),
        (Ping, "Ping"),
        (Connections, "Connections"),
        (Dns, "DNS"),
        (Speed, "LAN speed"),
        (Calculators, "Calculators"),
        (Wake, "Wake-on-LAN"),
        (Http, "HTTP"),
        (Tls, "TLS"),
        (Url, "URL"),
        (Services, "Services"),
        (Events, "Events"),
        (Wifi, "Wi-Fi"),
    ]
};
impl Network {
    pub(super) fn labels() -> Vec<&'static str> {
        PAGES.map(|(_, name)| name).to_vec()
    }
    pub(super) fn select(&mut self, i: usize) {
        self.suspend();
        self.page = PAGES[i].0;
    }

    pub fn suspend(&mut self) {
        for monitor in &mut self.monitors {
            monitor.stop();
        }
        self.speed.leave();
        self.wake.leave();
        self.dns.leave();
        self.web.leave();
        self.links.suspend();
        self.connections.suspend();
        self.services.stop();
    }
    pub(super) fn selected(&self) -> usize {
        PAGES
            .iter()
            .position(|(page, _)| *page == self.page)
            .unwrap_or_default()
    }
    pub(super) fn tool_tabs(&mut self, ui: &mut Ui, palette: &AppPalette) {
        use Page::*;
        let mut tabs = PAGES.map(|(page, name)| Tab::new(page, name));
        if !Tab::row_fits(ui, &tabs) {
            tabs = PAGES.map(|(page, name)| {
                Tab::new(page, name).short_label(match page {
                    Info => "Info",
                    Connections => "Sockets",
                    Speed => "LAN",
                    Calculators => "Calc",
                    Wake => "WoL",
                    _ => name,
                })
            });
        }
        if let Some(page) = TabBar::new("network_tool", self.page, &tabs, palette).show(ui) {
            self.suspend();
            self.page = page;
        }
        ui.add_space(3.);
    }
    pub fn show(&mut self, ui: &mut Ui, palette: &AppPalette, config: &WorkbenchConfig) {
        use Page::*;
        if matches!(
            self.page,
            Info | Health | Latency | Ping | Wake | Calculators | Events
        ) {
            self.links.poll(ui, self.page, self.monitors[1].frozen());
        }
        egui::ScrollArea::vertical()
            .id_salt(("net", self.page as usize))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match self.page {
                    Http => self.web.http(ui),
                    Tls => self.web.tls(ui),
                    Url => self.web.url(ui),
                    Services => self.services.show(ui),
                    Events => self.links.log.show(ui),
                    // TODO: validate on a real adapter before enabling Wi-Fi tools.
                    Wifi => view::notice(
                        ui,
                        crate::Icon::Signal,
                        "Wi-Fi diagnostics",
                        "Planned for a future update",
                    ),
                    Info => self.links.info(ui),
                    Health => self.monitors[0].show(ui, Health, &mut self.links),
                    Latency => self.monitors[1].show(ui, Latency, &mut self.links),
                    Ping => self.monitors[2].show(ui, Ping, &mut self.links),
                    Connections => self.connections.show(ui),
                    Dns => self.dns.show(ui),
                    Speed => self.speed.show(ui, config),
                    Calculators => self.calculators.show(ui, &self.links),
                    Wake => self.wake.show(ui, &self.links, palette),
                }
            });
    }
}

fn metrics(ui: &mut Ui, values: &[(&str, Option<String>)]) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(10)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.columns(values.len(), |cols| {
                for (col, (label, value)) in cols.iter_mut().zip(values) {
                    col.weak(*label);
                    col.label(
                        egui::RichText::new(value.as_deref().unwrap_or("—"))
                            .strong()
                            .size(18.),
                    );
                }
            });
        });
}

fn two_panels(ui: &mut Ui, mut contents: impl FnMut(usize, &mut Ui)) {
    let mut panel = |i, ui: &mut Ui| {
        ui.push_id(i, |ui| {
            egui::Frame::group(ui.style())
                .inner_margin(14)
                .corner_radius(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    contents(i, ui);
                });
        });
    };
    if ui.available_width() >= 900. {
        ui.columns(2, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                panel(i, col);
            }
        });
    } else {
        panel(0, ui);
        ui.add_space(6.);
        panel(1, ui);
    }
}

fn rate(mbps: u32) -> String {
    if mbps < 1000 {
        format!("{mbps} Mbps")
    } else {
        format!("{} Gbps", mbps as f64 / 1000.)
    }
}

/// Resizable, virtualized local results. Copy uses the original value even
/// when a long address or a process name has to be abbreviated on screen.
fn table<'a, T, const N: usize>(
    ui: &mut Ui,
    headers: [&str; N],
    columns: [egui_extras::Column; N],
    rows: &[&'a T],
    cells: impl Fn(&'a T) -> [&'a str; N],
) {
    let height = (ui.clip_rect().bottom() - ui.cursor().top() - 30.).max(126.);
    let mut table = egui_extras::TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .max_scroll_height(height);
    for column in columns {
        table = table.column(column.clip(true));
    }
    table
        .header(26., |mut header| {
            for title in headers {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(28., rows.len(), |mut row| {
                for value in cells(rows[row.index()]) {
                    row.col(|ui| {
                        if value.is_empty() {
                            ui.weak("—");
                            return;
                        }
                        let r = ui
                            .add(
                                egui::Label::new(value.replace(['\r', '\n'], "  "))
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::Copy);
                        if r.clicked() {
                            ui.ctx().copy_text(value.to_owned());
                            ui.data_mut(|d| d.insert_temp(r.id, Instant::now()));
                            ui.ctx().request_repaint_after(Duration::from_secs(1));
                        }
                        let copied = ui
                            .data(|d| d.get_temp::<Instant>(r.id))
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(1));
                        r.on_hover_text(if copied { "Copied" } else { value });
                    });
                }
            })
        });
}
