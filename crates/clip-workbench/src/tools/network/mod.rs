//! User-level network diagnostics. All external commands and probes run off the UI thread.
mod calc;
mod chart;
mod inspect;
mod lan;
mod links;
mod monitor;
mod probe;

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

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(6, 12));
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
    Blip,
    Ping,
    Traffic,
    Connections,
    Dns,
    Speed,
    Calculators,
    Wake,
}

#[derive(Default)]
pub(super) struct Network {
    page: Page,
    links: links::Links,
    monitors: [monitor::Monitor; 3],
    connections: inspect::Connections,
    dns: inspect::Dns,
    speed: lan::Speed,
    wake: lan::Wake,
    calculators: calc::Calculators,
}
impl Network {
    pub fn suspend(&mut self) {
        for monitor in &mut self.monitors {
            monitor.stop();
        }
        self.speed.stop();
        self.links.suspend();
        self.connections.suspend();
    }
    pub fn show(&mut self, ui: &mut Ui, palette: &AppPalette, config: &WorkbenchConfig) {
        use Page::*;
        let tabs = [
            Tab::new(Info, "Quick info"),
            Tab::new(Health, "Health"),
            Tab::new(Blip, "Blip"),
            Tab::new(Ping, "Ping"),
            Tab::new(Traffic, "Traffic"),
            Tab::new(Connections, "Connections"),
            Tab::new(Dns, "DNS"),
            Tab::new(Speed, "LAN speed"),
            Tab::new(Calculators, "Calculators"),
            Tab::new(Wake, "Wake-on-LAN"),
        ];
        if let Some(page) = TabBar::new("network_tool", self.page, &tabs, palette).show(ui) {
            self.suspend();
            self.page = page;
        }
        ui.separator();
        if matches!(self.page, Info | Health | Blip | Ping | Traffic | Wake) {
            self.links.poll(ui, self.page);
        }
        egui::ScrollArea::vertical()
            .id_salt(("net", self.page as usize))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match self.page {
                    Info => self.links.info(ui),
                    Health => self.monitors[0].show(ui, Health, &mut self.links),
                    Blip => self.monitors[1].show(ui, Blip, &mut self.links),
                    Ping => self.monitors[2].show(ui, Ping, &mut self.links),
                    Traffic => self.links.traffic(ui),
                    Connections => self.connections.show(ui),
                    Dns => self.dns.show(ui),
                    Speed => self.speed.show(ui, config),
                    Calculators => self.calculators.show(ui),
                    Wake => self.wake.show(ui, &mut self.links),
                }
            });
    }
}
