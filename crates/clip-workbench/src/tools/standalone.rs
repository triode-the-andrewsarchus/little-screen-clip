//! Native, independently owned tool windows. Only project-related views share
//! navigation. Launching another tool never acquires the popup's instance lock.
use super::{
    Category, Tools, calc_extra,
    finder::catalog::{ENTRIES, Entry},
    science,
};
use crate::{AppConfig, AppPalette, SlotManager, ui_appearance};
use std::sync::{Arc, mpsc::Receiver};

#[derive(Default)]
pub(super) struct Page {
    pub index: usize,
    pub fixed: bool,
}

pub(super) struct Subtools {
    pub parent: &'static str,
    pub labels: &'static [&'static str],
    pub page: fn(&mut Tools) -> &mut Page,
}

pub(super) fn group(name: &str) -> Option<&'static Subtools> {
    science::GROUPS
        .iter()
        .chain(calc_extra::GROUPS)
        .find(|g| g.parent == name)
}

pub(super) fn slug(name: &str) -> String {
    name.replace(['’', '\''], "")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase()
}

fn lookup(name: &str) -> Option<&'static Entry> {
    let id = slug(name);
    let key = match id.as_str() {
        "calculator" | "standard-calculator" => "standard",
        "optics-bench" => "optical-bench",
        "pinout-bench" => "harness-maker",
        "data" => "table",
        _ => &id,
    };
    ENTRIES.iter().find(|t| t.id == key)
}

pub(super) fn spawn(id: &str, input: Option<&str>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let mut command = little_clip_core::CommandRequest::detached(exe)
        .arg("--tool")
        .arg(id);
    if let Some(input) = input {
        command = command.arg("--input").arg(input);
    }
    command
        .launch_handoff()
        .map_err(|err| format!("Could not open a new window · {err}"))
}

impl Tools {
    pub(super) fn select(&mut self, entry: &Entry) {
        if let Some((g, index)) = entry.subpage {
            *(g.page)(self) = Page {
                index,
                fixed: self.standalone,
            };
        }
        let (category, index) = (entry.category, entry.index);
        match category {
            Category::Art => self.art.select(index),
            Category::Networking => self.network.select(index),
            _ => {
                self.selected.insert(category, index);
            }
        }
    }

    pub(super) fn uses_timers(&self) -> bool {
        !self.standalone
            || (self.category == Category::Time
                && self.selected.get(&Category::Time) == Some(&super::time_tools::TIMERS))
    }

    fn current_target(&mut self, category: Category) -> Option<&'static Entry> {
        let index = match category {
            Category::Art => self.art.selected(),
            Category::Networking => self.network.selected(),
            _ => self.selected.get(&category).copied().unwrap_or_default(),
        };
        let mut matches = ENTRIES
            .iter()
            .filter(|t| t.category == category && t.index == index);
        let main = matches.next()?;
        match group(main.name) {
            Some(g) => matches.nth((g.page)(self).index),
            None => Some(main),
        }
    }

    pub(crate) fn new_window_button(&mut self, ui: &mut egui::Ui, category: Category, roomy: bool) {
        let Some(target) = self.current_target(category) else {
            return;
        };
        if ui
            .button(if roomy { "New window ↗" } else { "↗" })
            .on_hover_text(format!("Open a fresh {} window", target.title()))
            .clicked()
        {
            self.launch_error = spawn(&target.id, None).err();
        }
    }
}

struct Launch<'a> {
    target: &'static Entry,
    separate: bool,
    input: Option<&'a str>,
}

impl<'a> Launch<'a> {
    fn parse(args: &'a [String]) -> Result<Self, String> {
        let Some((name, options)) = args.split_first() else {
            return Err("Missing tool name".into());
        };
        let target = lookup(name).ok_or_else(|| format!("Unknown tool ‘{name}’"))?;
        let mut launch = Self {
            target,
            separate: false,
            input: None,
        };
        match options {
            [] => {}
            [option] if option == "--separate-previews" && target.id == "optical-bench" => {
                launch.separate = true
            }
            [option, input]
                if option == "--input"
                    && matches!(target.id.as_str(), "word-lookup" | "standard" | "color-lab") =>
            {
                launch.input = Some(input)
            }
            _ => return Err(format!("Invalid options for {}", target.name)),
        }
        Ok(launch)
    }

    fn configure(&self, tools: &mut Tools) {
        let entry = self.target;
        tools.standalone = true;
        tools.category = entry.category;
        tools.select(entry);
        if self.separate {
            tools.science.separate_previews();
        }
        if let Some(input) = self.input {
            match self.target.id.as_str() {
                "word-lookup" => tools.words.visit(input),
                "standard" => tools.calculator.insert_constant(input.to_owned()),
                "color-lab" => tools.art.receive_color(input),
                _ => {}
            }
        }
    }
}

impl Entry {
    fn title(&self) -> &'static str {
        match self.category {
            Category::Data => "Data",
            Category::Calculator if self.name == "Standard" => "Standard calculator",
            Category::Networking if self.name == "Calculators" => "Network calculators",
            _ => self.name,
        }
    }
}

pub(crate) fn list() {
    for target in ENTRIES.iter() {
        println!(
            "{:26} {} / {}",
            target.id,
            target.section.split(" [").next().unwrap_or_default(),
            target.name
        );
    }
    println!("data                       Data / All tabs");
}

/// Use the normal popup and tab routing with an in-memory clipboard. The
/// documentation host runs this process in a private desktop-free namespace.
#[cfg(feature = "docs")]
pub(crate) fn example(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [id] = args else {
        return Err("Expected one screen ID".into());
    };
    let ctx = egui::Context::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    let mut app = crate::WorkbenchApp::new(
        ctx.clone(),
        false,
        false,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        id == "components",
        id == "node-flows",
        id == "auto-actions",
    );
    app.example = true;
    app.config.geography.prompt_on_open = false;
    if id == "antenna-coverage" {
        app.tools.globe = Some(Box::new(clip_studios::geography::Viewer::radio_example(
            app.config.clone(),
        )));
    }
    app.state_loaded = true;
    if id != "quick-palette" {
        app.rolling_audio_strip = None;
    }
    let slots = Arc::make_mut(&mut app.state);
    for value in [
        "Harbor",
        "Pier 4",
        "#39b6a4",
        "Departures\n06:30  Inlet\n07:00  Cove",
    ] {
        slots.push_left(little_clip_core::ClipItem::from_text(value));
    }
    for value in ["North", "2026-01-02", "Arrival\n07:25  Inlet"] {
        slots.push_right(little_clip_core::ClipItem::from_text(value));
    }
    match id.as_str() {
        "finder" => app.tools.finder.toggle(),
        "quick-palette" | "auto-actions" | "node-flows" | "components" => {}
        "diff" => app.open_diff_viewer(),
        "binary-diff" => app.open_binary_diff_viewer(),
        _ => {
            let entry = lookup(id).ok_or("Unknown tool")?;
            app.view = crate::WorkbenchView::Tools(entry.category);
            app.tools.select(entry);
        }
    }
    ui_appearance::apply_visuals(&ctx, &app.ui_palette);
    let mut frame = eframe::Frame::_new_kittest();
    let paint = |ui: &mut egui::Ui| {
        if let Some(globe) = &mut app.tools.globe {
            globe.poll_background(&ctx);
        }
        app.poll_palette_ops(&ctx);
        app.tick_viewer(&ctx);
        eframe::App::ui(&mut app, ui, &mut frame);
    };
    if matches!(id.as_str(), "globe-and-solar-system" | "antenna-coverage") {
        clip_studios::geography::serve(&ctx, paint, |_| (), |(), _| {})
    } else {
        clip_docs::serve(&ctx, clip_docs::Viewport::Screen, paint)
    }
}

pub(super) fn viewport(title: &str, id: &str) -> egui::ViewportBuilder {
    let builder = egui::ViewportBuilder::default()
        .with_app_id(format!("little-clip-tool-{id}"))
        .with_title(title)
        .with_decorations(true)
        .with_resizable(true)
        .with_min_inner_size([640., 400.]);
    if little_clip_core::detect_session_kind() == little_clip_core::SessionKind::Wayland {
        builder
    } else {
        builder.with_inner_size([1280., 800.])
    }
}

pub(crate) fn run(args: &[String]) -> Result<(), eframe::Error> {
    let launch = Launch::parse(args).unwrap_or_else(|e| {
        eprintln!("{e}. Use --list-tools to see available windows.");
        std::process::exit(2)
    });
    let title = launch.target.title();
    let options = eframe::NativeOptions {
        viewport: viewport(title, &launch.target.id)
            .with_transparent(launch.target.category == Category::Art),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            crate::ui_ext::configure_workbench_style(ctx);
            let config = AppConfig::load();
            let palette = ui_appearance::palette(config.workbench.appearance);
            ui_appearance::apply_visuals(ctx, &palette);
            let mut tools = Tools::default();
            launch.configure(&mut tools);
            tools.attach(cc);
            let state_rx = matches!(
                tools.category,
                Category::Language
                    | Category::Developer
                    | Category::Art
                    | Category::Data
                    | Category::Science
            )
            .then(|| crate::state_sync::spawn_state_poller(ctx.clone()));
            Ok(Box::new(ToolApp {
                tools,
                config,
                palette,
                state_rx,
                state: None,
                runtime: crate::install_vectors(cc),
            }))
        }),
    )
}

struct ToolApp {
    tools: Tools,
    config: AppConfig,
    palette: AppPalette,
    state_rx: Option<Receiver<Result<Arc<SlotManager>, String>>>,
    state: Option<Arc<SlotManager>>,
    runtime: Option<clip_ui::vectors::Runtime>,
}

impl eframe::App for ToolApp {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.tools.release_gpu(gl);
        crate::release_vectors(&mut self.runtime, gl);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.tools.closing(ctx, false);
        self.tools.poll_files(ctx, Some(self.tools.category));
        if let Some(rx) = &self.state_rx {
            for state in rx.try_iter().flatten() {
                self.state = Some(state);
            }
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        if self.tools.art.overlay(root.ctx()) {
            return;
        }
        root.set_style(root.ctx().global_style());
        self.tools.tick(root);
        egui::CentralPanel::default().show(root, |ui| {
            ui.visuals_mut().override_text_color = None;
            self.tools.show(
                self.tools.category,
                ui,
                &self.palette,
                &self.config,
                self.state.as_deref(),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_an_unambiguous_launch_id_and_routes_to_the_right_view() {
        let mut tools = Tools::default();
        for entry in ENTRIES.iter() {
            assert!(!entry.id.is_empty());
            let target = lookup(&entry.id).unwrap();
            assert!(std::ptr::eq(target, entry), "duplicate ID {}", entry.id);
            let launch = Launch {
                target,
                separate: false,
                input: None,
            };
            launch.configure(&mut tools);
            assert_eq!(tools.category, entry.category);
            if group(entry.name).is_none() {
                assert_eq!(tools.current_target(entry.category).unwrap().id, entry.id);
            }
            assert_eq!(tools.uses_timers(), entry.name == "Timers");
        }
    }

    #[test]
    fn individual_lens_tools_lock_only_the_subpage_and_share_the_bench_option() {
        for (index, id) in [
            "lens-distortion",
            "focus-depth-of-field",
            "optical-bench",
            "diffraction",
        ]
        .iter()
        .enumerate()
        {
            let args = [id.to_string(), "--separate-previews".into()];
            let single = Launch::parse(&args[..1]).unwrap();
            let mut tools = Tools::default();
            single.configure(&mut tools);
            let page = (group("Optics").unwrap().page)(&mut tools);
            assert_eq!(page.index, index);
            assert!(page.fixed);
            assert_eq!(Launch::parse(&args).is_ok(), index == 2);
        }
        assert!(Launch::parse(&[]).is_err());
        assert!(Launch::parse(&["missing".into()]).is_err());
        assert_eq!(lookup("data").unwrap().category, Category::Data);
        assert_eq!(lookup("Standard calculator").unwrap().name, "Standard");
    }

    #[test]
    fn independent_viewports_allow_normal_window_management() {
        let v = viewport("Standard calculator", "standard");
        assert_eq!(v.app_id.as_deref(), Some("little-clip-tool-standard"));
        assert_eq!(v.resizable, Some(true));
        assert_eq!(v.decorations, Some(true));
        assert!(v.max_inner_size.is_none());
        assert!(v.window_level.is_none());
    }

    #[test]
    fn map_and_radio_launch_ids_are_independent_of_hardware_order() {
        for (id, section, index) in [
            ("globe-and-solar-system", Category::Maps, 0),
            ("antenna-coverage", Category::Radio, 0),
            ("hackrf", Category::Radio, 1),
            ("webcam", Category::Hardware, 1),
            ("harness-maker", Category::Hardware, 2),
            ("pinout-bench", Category::Hardware, 2),
        ] {
            let entry = lookup(id).unwrap();
            assert_eq!((entry.category, entry.index), (section, index));
        }
    }
}
