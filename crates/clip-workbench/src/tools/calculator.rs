//! Standard calculator. The tape owns immutable input snapshots and worker replies.
mod builtins;
mod check;
pub(super) mod datetime;
pub(super) mod expression;
mod latex;
pub(super) mod modifiers;
mod panel;
mod plot;
pub(super) mod units;
mod workers;
use super::{AppPalette, Ui, hex_to_c32};
use check::{Check, Vote};
use clip_studios::diagram_preview::{LiveEquationState, Preview};
use egui::{Key, RichText, ScrollArea};
use expression::{Input, PlotTarget, Scope};
use workers::ENGINES;
use workers::{Answer, State, Worker};
type Result<T> = std::result::Result<T, String>;

struct CachedAnalysis {
    prompt: String,
    mode: latex::InputMode,
    scope_version: u64,
    unit_version: u64,
    analysis: latex::Analysis,
    numeric_val: Option<f64>,
}

struct CachedPlain {
    prompt: String,
    scope_version: u64,
    unit_version: u64,
    date_format: datetime::DateFormat,
    interpretation: expression::PlainInterpretation,
}

#[derive(Default)]
pub(super) struct Calculator {
    panel: panel::Panel,
    syntax_open: bool,
    followup: Option<usize>,
    prompt: String,
    input_mode: latex::InputMode,
    prompt_preview: Preview,
    cached_analysis: Option<CachedAnalysis>,
    cached_plain: Option<CachedPlain>,
    scope: Scope,
    scope_version: u64,
    binding_row: std::collections::HashMap<String, usize>,
    plot_generation: u64,
    tape: Vec<Row>,
    selected: usize,
    history: Option<usize>,
    workers: Option<[Worker; 3]>,
    error: Option<String>,
    focus: bool,
    scroll_to_latest: bool,
    toolbar_controls_width: f32,
    latex_preview_content_height: f32,
}
struct Row {
    text: String,
    input_latex: Option<String>,
    input: Input,
    graph: Option<plot::Graph>,
    states: Vec<State>,
    vote: Vote,
    input_preview: Preview,
    preview: Preview,
}
impl Row {
    fn latex_command_prefix(&self) -> Option<String> {
        match self.input.target {
            PlotTarget::Overlay(Some(id)) => Some(format!("onplot #{id}")),
            PlotTarget::Overlay(None) => Some("onplot".into()),
            PlotTarget::New
                if matches!(
                    self.input.expr.0.as_str(),
                    "plot" | "plot_parametric" | "plot_polar" | "plot3d"
                ) =>
            {
                Some("plot".into())
            }
            PlotTarget::New
                if self.input.expr.0 == "solve"
                    && self
                        .text
                        .trim_start()
                        .to_ascii_lowercase()
                        .starts_with("solve") =>
            {
                Some("solve".into())
            }
            PlotTarget::New => None,
        }
    }
    fn pending(&self) -> bool {
        self.states.iter().any(|s| matches!(s, State::Pending(_)))
    }
    fn answers(&self) -> impl Iterator<Item = &Answer> {
        self.states.iter().filter_map(State::answer)
    }
    fn reference(&self) -> Option<String> {
        if self.input.expr.0 == "solve"
            && (self.input.unit_output.is_some() || !self.input.post.constraints.is_empty())
        {
            return self.answers().find_map(|a| a.solution_source.clone());
        }
        // Keep exact input for arithmetic. For plotting computed functions, use
        // the first engine result that fits the local real expression language.
        if let Some(source) = &self.input.quantity_source {
            return Some(source.clone());
        }
        let original = &self.input.expr;
        if matches!(
            original.0.as_str(),
            "integral" | "integrate" | "derivative" | "diff" | "factor" | "expand" | "simplify"
        ) && let Some(result) = self
            .answers()
            .filter_map(|a| expression::parse(&a.plain).ok())
            .find(|e| check::value(e, original.variable(), 0.71).is_some())
        {
            return Some(result.source());
        }
        Some(original.source())
    }
    fn questionable(&self) -> bool {
        self.answers()
            .any(|a| !a.warning.is_empty() || matches!(a.check, Check::Mismatch | Check::Unstable))
            || matches!(
                self.vote,
                Vote::Split(..) | Vote::Different | Vote::Conflict
            )
    }
    fn primary_result(&self) -> Option<&State> {
        primary_state(&self.states, self.vote, self.questionable())
    }
    fn status(&self) -> String {
        if self.graph.is_some() || self.input.func_binding.is_some() {
            return String::new();
        }
        if self.pending() {
            return "Calculating…".into();
        }
        match self.vote {
            Vote::Different => "All three disagree".into(),
            Vote::Split(i, j) => format!(
                "2 of 3 agree · {} + {}",
                ENGINES[i].name(),
                ENGINES[j].name()
            ),
            Vote::Conflict => "Engines disagree".into(),
            _ if self.questionable() => "Review result".into(),
            Vote::Agreed => String::new(),
            Vote::Unknown => "Compare results".into(),
            Vote::Single if self.states.len() == 1 && self.input.expr.0 == "date" => {
                "Calendar".into()
            }
            Vote::Single => "Only one result available".into(),
            Vote::Empty => "No result".into(),
        }
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        for state in &mut self.states {
            changed |= state.poll();
        }
        if changed {
            self.vote = check::vote(&self.states);
        }
        changed && !self.pending()
    }
    fn comparison_lines(&self, ui: &mut Ui) {
        for (idx, state) in self.states.iter().enumerate() {
            if let Some(answer) = state.answer() {
                let name = ENGINES[idx].name();
                let decimal = answer
                    .approximation
                    .as_deref()
                    .map(|v| format!("   ≈ {v}"))
                    .unwrap_or_default();
                let line = RichText::new(format!("{name}   {}{decimal}", answer.plain)).monospace();
                let majority = matches!(self.vote, Vote::Split(i, j) if idx == i || idx == j);
                ui.horizontal_wrapped(|ui| {
                    ui.label(if majority { line.strong() } else { line });
                    if matches!(answer.check, Check::Mismatch | Check::Unstable) {
                        ui.colored_label(ui.visuals().warn_fg_color, answer.check.label())
                            .on_hover_text(check::method(&self.input.expr));
                    }
                    if !answer.warning.is_empty() {
                        ui.colored_label(ui.visuals().warn_fg_color, &answer.warning);
                    }
                });
            }
        }
    }
    fn card(
        &mut self,
        ui: &mut Ui,
        id: usize,
        selected: bool,
        format: panel::Format,
        plot_generation: u64,
    ) -> bool {
        let mut clicked = false;
        let input_tex = self.input_latex.as_deref().filter(|tex| tex.len() <= 2048);
        let command_prefix = input_tex.and_then(|_| self.latex_command_prefix());
        ui.horizontal_wrapped(|ui| {
            clicked = ui
                .selectable_label(selected, format!("#{id}"))
                .on_hover_text("Inspect this calculation")
                .clicked();
            if input_tex.is_some() {
                if let Some(prefix) = &command_prefix {
                    ui.weak(prefix);
                }
            } else {
                clicked |= ui
                    .add(
                        egui::Label::new(RichText::new(&self.text).monospace())
                            .sense(egui::Sense::click()),
                    )
                    .clicked();
            }
            let status = self.status();
            if self.vote == Vote::Different {
                ui.colored_label(ui.visuals().error_fg_color, status);
            } else if self.questionable() {
                ui.colored_label(ui.visuals().warn_fg_color, status);
            } else if !status.is_empty() {
                ui.weak(status);
            }
        });
        let visible = ui
            .clip_rect()
            .expand(160.)
            .y_range()
            .contains(ui.cursor().top());
        if !visible {
            self.input_preview.suspend();
            self.preview.suspend();
        }
        let mut rendered_input = false;
        if let Some(tex) = input_tex {
            let input_response = visible
                .then(|| {
                    ui.push_id("input_equation", |ui| {
                        self.input_preview.show_equation(ui, tex)
                    })
                    .inner
                })
                .flatten();
            if let Some(response) = input_response {
                clicked |= response.clicked();
                rendered_input = true;
            } else {
                clicked |= ui
                    .add(
                        egui::Label::new(RichText::new(&self.text).monospace())
                            .sense(egui::Sense::click()),
                    )
                    .clicked();
            }
        }
        if let Some(g) = &mut self.graph {
            g.show(ui, id, plot_generation);
            return clicked;
        }
        if let Some((name, def)) = &self.input.func_binding {
            ui.weak(format!("Defined {name}({})", def.params.join(", ")));
            return clicked;
        }
        if self.questionable() || self.vote == Vote::Unknown {
            self.comparison_lines(ui);
        } else if let Some(a) =
            primary_state(&self.states, self.vote, self.questionable()).and_then(State::answer)
        {
            ui.horizontal_wrapped(|ui| {
                if rendered_input {
                    ui.label(RichText::new("=").size(19.).weak());
                }
                if !a.latex.as_deref().is_some_and(|tex| {
                    tex.len() <= 2048 && visible && self.preview.show_equation(ui, tex).is_some()
                }) {
                    ui.label(RichText::new(&a.plain).size(21.));
                }
                if let Some(decimal) = format.decimal(a) {
                    ui.label(
                        RichText::new(format!("≈ {decimal}"))
                            .size(19.)
                            .color(ui.visuals().hyperlink_color),
                    );
                }
            });
        } else if !self.pending() {
            ui.weak("Select this row for details.");
        }
        if let Some(warn) = self
            .input
            .unit_output
            .as_ref()
            .and_then(|u| u.warning.as_deref())
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, warn);
            });
        }
        clicked
    }
}

impl Calculator {
    pub(super) fn poll_save(&mut self, ctx: &egui::Context) -> bool {
        self.panel.poll_save(ctx)
    }
    pub(super) fn insert_constant(&mut self, value: String) {
        let mut prompt = std::mem::take(&mut self.prompt);
        let mut at = prompt.len();
        let text = if latex::effective_is_latex(&prompt, self.input_mode) {
            let (_, close) = latex::split_delimiters(prompt.trim());
            at = prompt.trim_end().len() - close.len();
            match value.as_str() {
                "pi" => r"\pi",
                "((1+sqrt(5))/2)" => r"\frac{1+\sqrt{5}}{2}",
                other => other,
            }
        } else {
            &value
        };
        prompt.insert_str(at, text);
        self.fill(prompt);
    }
    fn overlay_source(
        &self,
        target: Option<usize>,
    ) -> Result<(usize, &plot::Graph, &expression::Expr)> {
        let (idx, row) = if let Some(id) = target {
            let index = id.checked_sub(1).ok_or("Plot numbers start at #1.")?;
            let row = self
                .tape
                .get(index)
                .ok_or_else(|| format!("No calculation #{id}."))?;
            (index, row)
        } else {
            self.tape
                .iter()
                .enumerate()
                .rev()
                .find(|(_, r)| r.graph.is_some())
                .ok_or("Create a plot first, for example plot sin(x).")?
        };
        let graph = row
            .graph
            .as_ref()
            .ok_or_else(|| format!("#{} is not a plot.", idx + 1))?;
        if graph.overlay_prefix().is_none() {
            return Err("Surface plots do not support overlays.".into());
        }
        let bounds = row
            .input
            .expr
            .1
            .last()
            .filter(|e| e.0 == "list" && e.1.len() == 3)
            .ok_or("This plot has no reusable range.")?;
        Ok((idx, graph, bounds))
    }

    fn analyze_latex(&self) -> latex::Analysis {
        latex::analyze_with_overlay(&self.prompt, &self.scope, |target| {
            self.overlay_source(target)
                .map(|(_, _, bounds)| Some(bounds))
        })
    }

    fn plain_overlay(&self, body: &str) -> Result<Input> {
        let (target, function) = plot::overlay_args(body)?;
        let (idx, _, bounds) = self.overlay_source(target)?;
        let mut input = self.scope.compile_overlay(function, bounds)?;
        input.target = PlotTarget::Overlay(target);
        input.lowered = format!("Plot #{} + {function}", idx + 1);
        Ok(input)
    }

    fn overlay(&self, input: &mut Input, target: Option<usize>) -> Result<plot::Graph> {
        let (idx, source, _) = self.overlay_source(target)?;
        let mut graph = source.clone();
        if !matches!(
            input.expr.0.as_str(),
            "plot" | "plot_parametric" | "plot_polar" | "plot3d"
        ) {
            return Err("Enter one function to add to the plot.".into());
        }
        graph.add(&input.expr)?;
        input.lowered = format!("Plot #{} + {}", idx + 1, input.expr.1[0].source());
        Ok(graph)
    }
    fn submit(&mut self) -> Result<()> {
        if !latex::effective_is_latex(&self.prompt, self.input_mode)
            && let Some(date_res) = datetime::try_eval(&self.prompt, self.panel.date_format())
        {
            let ev = date_res?;
            let mut ans = Answer::default();
            ans.plain = ev.result.clone();
            ans.latex = Some(format!(r"\text{{{}}}", ev.result));
            ans.check = Check::Passed;
            self.scroll_to_latest = true;
            self.selected = self.tape.len();
            self.tape.push(Row {
                text: std::mem::take(&mut self.prompt),
                input_latex: None,
                input: Input {
                    lowered: ev.expanded,
                    ..Input::new(expression::Expr("date".into(), vec![]))
                },
                graph: None,
                states: vec![State::Done(ans)],
                vote: Vote::Single,
                input_preview: Preview::default(),
                preview: Preview::default(),
            });
            self.panel.record(self.tape.last().unwrap());
            self.cached_analysis = None;
            self.cached_plain = None;
            self.prompt_preview = Preview::default();
            self.latex_preview_content_height = 0.0;
            self.history = None;
            self.focus = true;
            return Ok(());
        }
        let mut states = vec![];
        let (mut input, input_latex) = if latex::effective_is_latex(&self.prompt, self.input_mode) {
            let analysis = self.analyze_latex();
            if !analysis.diagnostics.is_empty() {
                return Err(format_diagnostics(&analysis.diagnostics));
            }
            let raw_tex = (!analysis.raw_tex.is_empty() && analysis.raw_tex.len() <= 2048)
                .then_some(analysis.raw_tex);
            let compiled = analysis
                .compiled
                .ok_or_else(|| "Incomplete LaTeX expression".to_owned())?;
            (compiled, raw_tex)
        } else if let Some(body) = plot::overlay_command(&self.prompt) {
            (self.plain_overlay(body)?, None)
        } else {
            (self.scope.compile(&self.prompt)?, None)
        };
        let pending_func_def = input.func_binding.clone();
        if matches!(input.expr.0.as_str(), "N" | "n")
            && input.expr.1.len() == 1
            && self.panel.format.precision_digits != 15
        {
            input.expr.1.push(expression::Expr(
                self.panel.format.precision_digits.to_string(),
                Vec::new(),
            ));
        }
        let graph = if pending_func_def.is_some() {
            None
        } else {
            match input.target {
                PlotTarget::Overlay(target) => Some(self.overlay(&mut input, target)?),
                PlotTarget::New
                    if matches!(
                        input.expr.0.as_str(),
                        "plot" | "plot_parametric" | "plot_polar" | "plot3d"
                    ) =>
                {
                    Some(plot::Graph::new(&input.expr)?)
                }
                PlotTarget::New => {
                    let workers = self
                        .workers
                        .get_or_insert_with(|| ENGINES.map(Worker::start));
                    states.extend(workers.iter().map(|w| {
                        w.submit(&input.expr, input.unit_output.clone(), input.post.clone())
                    }));
                    None
                }
            }
        };
        let input_preview = if input_latex.is_some() {
            std::mem::take(&mut self.prompt_preview)
        } else {
            Preview::default()
        };
        let row_idx = self.tape.len() + 1;
        self.scroll_to_latest = true;
        self.selected = self.tape.len();
        self.tape.push(Row {
            text: std::mem::take(&mut self.prompt),
            input_latex,
            input,
            graph,
            states,
            vote: Vote::Empty,
            input_preview,
            preview: Default::default(),
        });
        if let Some((name, def)) = pending_func_def {
            self.scope.refs.insert(row_idx, def.body.source());
            self.scope.funcs.insert(name, def);
            self.scope_version = self.scope_version.wrapping_add(1);
            if let Some(row) = self.tape.last() {
                self.panel.record(row);
            }
        } else if let Some(row) = self.tape.last().filter(|r| r.graph.is_some()) {
            self.panel.record(row);
        }
        self.cached_analysis = None;
        self.cached_plain = None;
        self.prompt_preview = Preview::default();
        self.latex_preview_content_height = 0.0;
        self.history = None;
        self.focus = true;
        Ok(())
    }
    fn poll(&mut self, ui: &Ui) {
        for (idx, row) in self.tape.iter_mut().enumerate() {
            let done = row.poll();
            if done {
                self.panel.record(row);
            }
            if done
                && !row.questionable()
                && row.answers().next().is_some()
                && let Some(source) = row.reference()
            {
                self.scope.refs.insert(idx + 1, source.clone());
                if let Some(name) = &row.input.binding
                    && self.binding_row.get(name).is_none_or(|&prev| idx >= prev)
                {
                    self.binding_row.insert(name.clone(), idx);
                    self.scope.vars.insert(name.clone(), source);
                }
                self.scope_version = self.scope_version.wrapping_add(1);
            }
            if row.pending() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
    }
    fn fill(&mut self, text: String) {
        self.prompt = text;
        self.error = None;
        self.cached_analysis = None;
        self.cached_plain = None;
        self.prompt_preview = Preview::default();
        self.latex_preview_content_height = 0.0;
        self.history = None;
        self.focus = true;
    }
    fn current_analysis(&mut self) -> &CachedAnalysis {
        let scope_version = self.scope_version;
        let unit_version = units::unit_version();
        let stale = self.cached_analysis.as_ref().is_none_or(|c| {
            c.prompt != self.prompt
                || c.mode != self.input_mode
                || c.scope_version != scope_version
                || c.unit_version != unit_version
        });
        if stale {
            let analysis = self.analyze_latex();
            let numeric_val = analysis.compiled.as_ref().and_then(Input::preview_value);
            self.cached_analysis = Some(CachedAnalysis {
                prompt: self.prompt.clone(),
                mode: self.input_mode,
                scope_version,
                unit_version,
                analysis,
                numeric_val,
            });
        }
        self.cached_analysis.as_ref().unwrap()
    }
    fn mode_label(&self) -> &'static str {
        match self.input_mode {
            latex::InputMode::Auto => "Auto",
            latex::InputMode::Latex => "LaTeX",
            latex::InputMode::Plain => "Plain",
        }
    }
    fn cycle_input_mode(&mut self) {
        self.input_mode = match self.input_mode {
            latex::InputMode::Auto => latex::InputMode::Latex,
            latex::InputMode::Latex => latex::InputMode::Plain,
            latex::InputMode::Plain => latex::InputMode::Auto,
        };
    }
    fn clear_tape(&mut self) {
        *self = Self {
            panel: std::mem::take(&mut self.panel),
            input_mode: self.input_mode,
            toolbar_controls_width: self.toolbar_controls_width,
            plot_generation: self.plot_generation.wrapping_add(1),
            ..Default::default()
        };
    }
    fn toolbar(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal(|ui| {
            let reserved = if self.toolbar_controls_width > 0.0 {
                self.toolbar_controls_width + ui.spacing().item_spacing.x
            } else {
                340.0
            };
            let input_width = (ui.available_width() - reserved).max(60.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.prompt)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Expression, LaTeX, command or #row")
                    .desired_width(input_width),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if self.focus
                || (self.tape.is_empty()
                    && !self.panel.open
                    && !egui::Popup::is_any_open(ui.ctx())
                    && ui.memory(|m| m.focused().is_none()))
            {
                edit.request_focus();
                self.focus = false;
            }
            if edit.changed() {
                self.cached_analysis = None;
                self.cached_plain = None;
                self.prompt_preview = Preview::default();
                self.latex_preview_content_height = 0.0;
                self.history = None;
                self.error = None;
            }
            if edit.has_focus() && !self.tape.is_empty() {
                self.recall(ui)
            }
            let mut calculate = false;
            let mut clear_clicked = false;
            let controls = ui.horizontal(|ui| {
                calculate = ui
                    .add(clip_ui::buttons::ButtonRole::Primary.button("Calculate", palette))
                    .clicked();
                let mode_btn = ui
                    .add(egui::Button::new(self.mode_label()).min_size(egui::vec2(56., 0.)))
                    .on_hover_text("Input mode: Auto detects LaTeX, or force LaTeX / Plain");
                if mode_btn.clicked() {
                    self.cycle_input_mode();
                }
                if ui.toggle_value(&mut self.panel.open, "Tools").clicked() {
                    self.syntax_open = false;
                }
                if ui.toggle_value(&mut self.syntax_open, "Syntax").clicked() {
                    self.panel.open = false;
                }
                clear_clicked = ui
                    .add_enabled(!self.tape.is_empty(), egui::Button::new("Clear tape"))
                    .clicked();
            });
            let measured = controls.response.rect.width();
            if (measured - self.toolbar_controls_width).abs() > 1.0 {
                self.toolbar_controls_width = measured;
                ui.ctx().request_repaint();
            }
            if calculate || enter {
                self.error = self.submit().err();
                edit.request_focus();
            }
            if clear_clicked {
                self.clear_tape();
                edit.request_focus();
            }
        });
    }
    fn recall(&mut self, ui: &Ui) {
        let len = self.tape.len();
        let i = self.history.unwrap_or(len);
        let next = if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
            i.saturating_sub(1)
        } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
            (i + 1).min(len)
        } else {
            return;
        };
        self.history = Some(next);
        self.error = None;
        self.prompt = self
            .tape
            .get(next)
            .map(|r| r.text.clone())
            .unwrap_or_default();
    }
    fn live_latex_preview(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let format = self.panel.format;
        let input_mode = self.input_mode;
        let has_diags = !self.current_analysis().analysis.diagnostics.is_empty();
        let border = if has_diags {
            ui.visuals().error_fg_color
        } else {
            hex_to_c32(&palette.chrome_border)
        };
        let frame = egui::Frame::new()
            .fill(hex_to_c32(&palette.colors.surface_recessed))
            .stroke(egui::Stroke::new(1., border))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .outer_margin(egui::Margin::symmetric(0, 4));
        let frame_vertical = frame.total_margin().sum().y;
        let available_height = ui.available_height().max(0.0);
        let max_panel_height = (available_height * 0.55)
            .clamp(140.0, 360.0)
            .min(available_height);
        let max_content_height = (max_panel_height - frame_vertical).max(0.0);
        let desired_content = if self.latex_preview_content_height > 0.0 {
            self.latex_preview_content_height
        } else {
            56.0
        }
        .min(max_content_height);
        let target_outer = (desired_content.ceil() + frame_vertical).min(max_panel_height);
        egui::Panel::bottom("calculator_latex_preview")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(target_outer)
            .frame(frame)
            .show(ui, |ui| {
                let scroll_out = ScrollArea::vertical()
                    .id_salt("calculator_latex_preview_scroll")
                    .max_height(max_content_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let cached = self.current_analysis();
                        let display_tex = cached.analysis.display_tex.clone();
                        let diags = cached.analysis.diagnostics.clone();
                        let compiled_source =
                            cached.analysis.compiled.as_ref().map(|c| c.lowered.clone());
                        let unit_warning = cached
                            .analysis
                            .compiled
                            .as_ref()
                            .and_then(|c| c.unit_output.as_ref())
                            .and_then(|u| u.warning.clone());
                        let numeric_val = cached.numeric_val;
                        let first_kind = diags.first().map(|d| d.kind);

                        ui.horizontal_wrapped(|ui| {
                            ui.weak(if input_mode == latex::InputMode::Auto {
                                "LaTeX (auto)"
                            } else {
                                "LaTeX"
                            });
                            if let Some(kind) = first_kind {
                                let (label, color) = match kind {
                                    latex::DiagnosticKind::Ambiguous => {
                                        ("⚠ Ambiguous LaTeX", ui.visuals().error_fg_color)
                                    }
                                    latex::DiagnosticKind::Incomplete => {
                                        ("Incomplete LaTeX", ui.visuals().warn_fg_color)
                                    }
                                    latex::DiagnosticKind::Unsupported => {
                                        ("⚠ Unsupported LaTeX", ui.visuals().error_fg_color)
                                    }
                                };
                                ui.colored_label(color, RichText::new(label).strong());
                            } else if let Some(lowered) = &compiled_source {
                                let preview_str = if lowered.chars().count() > 72 {
                                    format!("{}…", lowered.chars().take(72).collect::<String>())
                                } else {
                                    lowered.clone()
                                };
                                ui.weak(format!("→ {preview_str}"));
                                if let Some(v) = numeric_val {
                                    ui.label(
                                        RichText::new(format!("≈ {}", format.render(v)))
                                            .color(ui.visuals().hyperlink_color),
                                    );
                                }
                            }
                        });

                        let eq_state = ui
                            .vertical(|ui| {
                                ui.set_min_height(32.0);
                                self.prompt_preview.show_live_equation(ui, &display_tex)
                            })
                            .inner;
                        if matches!(
                            eq_state,
                            LiveEquationState::Error | LiveEquationState::Stale { error: true }
                        ) && diags.is_empty()
                        {
                            ui.weak("Incomplete LaTeX…");
                        }
                        if diags.is_empty()
                            && let Some(warn) = &unit_warning
                        {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(ui.visuals().warn_fg_color, warn);
                            });
                        }
                        for diag in diags.iter().take(2) {
                            let color = match diag.kind {
                                latex::DiagnosticKind::Incomplete => ui.visuals().warn_fg_color,
                                latex::DiagnosticKind::Ambiguous
                                | latex::DiagnosticKind::Unsupported => ui.visuals().error_fg_color,
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(color, &diag.message);
                                if let Some(hint) = &diag.hint {
                                    ui.weak(format!("· {hint}"));
                                }
                            });
                        }
                    });
                let measured = scroll_out.content_size.y;
                if measured.is_finite()
                    && measured > 0.0
                    && (measured - self.latex_preview_content_height).abs() > 0.5
                {
                    self.latex_preview_content_height = measured;
                    ui.ctx().request_repaint();
                }
            });
    }
    fn current_plain_interpretation(&mut self) -> &expression::PlainInterpretation {
        let df = self.panel.date_format();
        let unit_version = units::unit_version();
        let valid = self.cached_plain.as_ref().is_some_and(|c| {
            c.prompt == self.prompt
                && c.scope_version == self.scope_version
                && c.unit_version == unit_version
                && c.date_format == df
        });
        if !valid {
            let interpretation = if let Some(date_res) = datetime::try_eval(&self.prompt, df) {
                match date_res {
                    Ok(ev) => expression::PlainInterpretation {
                        expanded: Some(format!("{} → {}", ev.expanded, ev.result)),
                        notes: ev.notes,
                        ..Default::default()
                    },
                    Err(e) => expression::PlainInterpretation {
                        notes: vec![format!("Date ({})", df.label())],
                        error: Some(e),
                        ..Default::default()
                    },
                }
            } else if let Some(body) = plot::overlay_command(&self.prompt) {
                match self.plain_overlay(body) {
                    Ok(input) => expression::PlainInterpretation {
                        expanded: Some(input.lowered),
                        ..Default::default()
                    },
                    Err(e) => expression::PlainInterpretation {
                        error: Some(e),
                        incomplete: body.is_empty() || body.trim_end().ends_with([',', '(']),
                        ..Default::default()
                    },
                }
            } else {
                self.scope.interpret_plain(&self.prompt)
            };
            self.cached_plain = Some(CachedPlain {
                prompt: self.prompt.clone(),
                scope_version: self.scope_version,
                unit_version,
                date_format: df,
                interpretation,
            });
        }
        &self.cached_plain.as_ref().unwrap().interpretation
    }
    fn live_plain_preview(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if self.prompt.trim().is_empty() {
            return;
        }
        let format = self.panel.format;
        let interp = self.current_plain_interpretation().clone();
        if interp.expanded.is_none() && interp.error.is_none() && interp.approx.is_none() {
            return;
        }
        let border = if interp.error.is_some() && !interp.incomplete {
            ui.visuals().error_fg_color
        } else if interp.warning.is_some() {
            ui.visuals().warn_fg_color
        } else {
            hex_to_c32(&palette.chrome_border)
        };
        let frame = egui::Frame::new()
            .fill(hex_to_c32(&palette.colors.surface_recessed))
            .stroke(egui::Stroke::new(1., border))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .outer_margin(egui::Margin::symmetric(0, 4));
        egui::Panel::bottom("calculator_plain_preview")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(expanded) = &interp.expanded {
                        let preview_str = if expanded.chars().count() > 140 {
                            format!("{}…", expanded.chars().take(140).collect::<String>())
                        } else {
                            expanded.clone()
                        };
                        ui.monospace(preview_str);
                    }
                    if let Some(v) = interp.approx {
                        ui.label(
                            RichText::new(format!("≈ {}", format.render(v)))
                                .color(ui.visuals().hyperlink_color),
                        );
                    }
                });
                if !interp.notes.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(interp.notes.join(" · "));
                    });
                }
                if let Some(warn) = &interp.warning {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, warn);
                    });
                }
                if let Some(err) = &interp.error {
                    if interp.incomplete {
                        ui.colored_label(ui.visuals().warn_fg_color, "Incomplete expression…");
                    } else {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    }
                }
            });
    }
    pub fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        self.panel.start_load(ui.ctx());
        self.poll(ui);
        egui::Panel::bottom("calculator_input")
            .resizable(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 5)))
            .exact_size(ui.spacing().interact_size.y + 10.)
            .show(ui, |ui| self.toolbar(ui, palette));
        let show_latex_preview = !self.prompt.trim().is_empty()
            && latex::effective_is_latex(&self.prompt, self.input_mode);
        if show_latex_preview {
            self.live_latex_preview(ui, palette);
        } else {
            self.prompt_preview = Preview::default();
            self.latex_preview_content_height = 0.0;
        }
        if self.syntax_open {
            Self::syntax(ui);
            ui.separator();
        }
        if self.panel.open {
            if let Some(text) = self.panel.show(ui, &self.tape) {
                if self.panel.inserting() {
                    self.insert_constant(text);
                } else {
                    self.fill(text)
                }
            }
            ui.separator();
        }
        if !show_latex_preview {
            self.live_plain_preview(ui, palette);
        }
        let suppress_submit_error =
            show_latex_preview && !self.current_analysis().analysis.diagnostics.is_empty();
        if !suppress_submit_error && let Some(err) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        self.tape_ui(ui, palette);
    }
    fn tape_ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ScrollArea::vertical()
            .id_salt("tape")
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.tape.is_empty() {
                    if !self.panel.open && !self.syntax_open {
                        welcome(ui);
                    }
                    return;
                }
                if std::mem::take(&mut self.scroll_to_latest) {
                    ui.scroll_to_cursor(Some(egui::Align::TOP));
                }
                for i in (0..self.tape.len()).rev() {
                    ui.push_id(i, |ui| {
                        let selected = i == self.selected;
                        let fill = if selected {
                            &palette.colors.surface_panel
                        } else {
                            &palette.colors.surface_recessed
                        };
                        let card = egui::Frame::new()
                            .inner_margin(10)
                            .corner_radius(6)
                            .fill(hex_to_c32(fill))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let clicked = self.tape[i].card(
                                    ui,
                                    i + 1,
                                    selected,
                                    self.panel.format,
                                    self.plot_generation,
                                );
                                if selected {
                                    self.details(ui);
                                }
                                clicked
                            });
                        if card.inner
                            || (!selected
                                && self.tape[i].graph.is_none()
                                && card.response.interact(egui::Sense::click()).clicked())
                        {
                            self.selected = i;
                        }
                    });
                }
            });
    }
    fn details(&mut self, ui: &mut Ui) {
        let id = self.selected + 1;
        let row = &self.tape[self.selected];
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 27.;
            if ui.button("Edit").clicked() {
                next = Some(row.text.clone());
            }
            if let Some(prefix) = row.graph.as_ref().and_then(plot::Graph::overlay_prefix)
                && ui.button("Add curve").clicked()
            {
                next = Some(format!("onplot #{id}, {prefix}"));
            }
            if let Some(result) = row.primary_result() {
                copy_buttons(ui, result);
            }
            if self.scope.refs.entries().contains_key(&id)
                && ui
                    .selectable_label(self.followup == Some(id), "Use result")
                    .clicked()
            {
                self.followup = (self.followup != Some(id)).then_some(id);
            }
        });
        if self.followup == Some(id) {
            next = followup(ui, id, row.input.expr.variable(), self.input_mode).or(next);
        }
        if row.states.len() == ENGINES.len()
            && (row.questionable() || shared_result(&row.states).is_none())
        {
            egui::CollapsingHeader::new("Engine results").show(ui, |ui| {
                for (engine, state) in ENGINES.into_iter().zip(&row.states) {
                    engine_details(ui, engine.name(), state);
                }
            });
        }
        if let Some(s) = next {
            self.followup = None;
            self.fill(s)
        }
    }
    fn syntax(ui: &mut Ui) {
        let columns = if ui.available_width() >= 820. { 2 } else { 1 };
        let body = ui.available_height();
        ScrollArea::vertical()
            .id_salt("math_reference")
            .max_height(body * 0.48)
            .show(ui, |ui| {
                ui.columns(columns, |cols| {
                    super::view::syntax_guide(
                        &mut cols[0],
                        "Expressions",
                        &[
                            ("(3 + 4)^2 / 7", "Powers and arithmetic"),
                            ("f(x, y) = sqrt(x^2 + y^2)", "Define a function"),
                            ("10 km to mi", "Convert units"),
                            ("sin(30°)", "Degrees, otherwise radians"),
                            ("det [1 2; 3 4]", "Matrix determinant"),
                            ("factor x^4 - 1", "Factor a polynomial"),
                            ("solve x^2 - 1 = 0 for x", "Find roots"),
                            (
                                "x^2 + y where x = 3, y = 4",
                                "Local values for one calculation",
                            ),
                            ("x^2 = 4 where x > 0", "Keep positive real roots"),
                            ("255 to hex", "Write an integer in hexadecimal"),
                            ("360 to factors", "Prime factors"),
                            ("1.75 h to mixed", "Hours and minutes"),
                            ("pi rad to dms", "Degrees, minutes and seconds"),
                            ("m_e * c^2 to MeV", "Use physical constants"),
                            ("100/2 + 10%", "Add 10% of the quotient"),
                            ("0xFF & 0x0F", "Bitwise AND"),
                            ("2027-01-01 - 2026-12-29", "Days between dates"),
                            ("2026-12-29 + 45 days", "Calendar arithmetic"),
                            ("N(pi, 50)", "Arbitrary-precision decimal"),
                        ],
                    );
                    super::view::syntax_guide(
                        &mut cols[columns - 1],
                        "Calculus, ODEs and plots",
                        &[
                            ("diff sin(x^2) wrt x", "Differentiate"),
                            ("integral sin(x), x=0..pi", "Integrate over an interval"),
                            ("sin'(0)", "Evaluate a derivative at a point"),
                            (
                                "dsolve(y'' + y = 0, y(0)=1, y'(0)=0)",
                                "Solve an initial value problem",
                            ),
                            ("plot a*sin(b*x)", "Plot with adjustable parameters"),
                            ("plot sin(x), x=0..10", "Set a domain"),
                            ("plot (cos(t), sin(t)), t=0..2*pi", "2D parametric curve"),
                            ("plot polar 1 + cos(theta)", "Polar curve"),
                            ("plot r = 1, theta=0..pi", "Polar curve over half a turn"),
                            ("plot3d sin(x)*cos(y)", "Rotate a surface"),
                            ("plot z = x^2 - y^2, y=-2..2", "Set one surface range"),
                            ("onplot cos(x)", "Add to the last plot"),
                            ("onplot #2, x^2", "Add to plot 2"),
                        ],
                    );
                });
                super::view::syntax_guide(
                    ui,
                    "Statistics, finance and number theory",
                    &[
                        ("median([1,3,2])", "Median of a list"),
                        ("stdev([2,4,8])", "Sample standard deviation"),
                        ("quantile([1,2,4,5], 0.25)", "First quartile"),
                        ("corr([1,2,3],[2,4,6])", "Correlation"),
                        ("linreg([1,2,3],[3,5,7])", "Linear regression"),
                        ("normcdf(1.96)", "Normal cumulative probability"),
                        ("binomcdf(1,4,0.5)", "At most one success in four trials"),
                        ("poissonpdf(2,4)", "Poisson probability of two events"),
                        ("pmt(0.005,36,1000)", "Periodic payment"),
                        ("npv(0.05,[100,200,300])", "Net present value"),
                        ("comb(6,2)", "Combinations"),
                        ("isprime(97)", "Test primality"),
                        ("modinv(3,11)", "Modular inverse"),
                    ],
                );
                super::view::syntax_guide(
                    ui,
                    "LaTeX input (auto-detected)",
                    &[
                        (r"\frac{25}{7}\,\mathrm{ms} \to s", "Fractional quantity"),
                        (
                            r"\sqrt[3]{8} + \binom{6}{2}",
                            "Root and binomial coefficient",
                        ),
                        (r"\sum_{i=1}^5 i^2", "Sum of squares"),
                        (r"\prod_{i=1}^5 i", "Product"),
                        (r"\lim_{x\to 0^+} \frac{|x|}{x}", "One-sided limit"),
                        (r"\int_0^1 x\,dx", "Definite integral"),
                        (
                            r"\iint_{[0,1]\times[0,1]} x\,y\,dx\,dy",
                            "Integral over a box",
                        ),
                        (r"\oint_{|z|=1} \frac{1}{z}\,dz", "Circle contour integral"),
                        (
                            r"\begin{cases} x^2 & x \ge 0 \\ -x & \text{otherwise} \end{cases}",
                            "Piecewise function",
                        ),
                        (r"\bigcup_{i=1}^3 \{i\}", "Indexed union"),
                        (
                            r"\bigoplus_{i=1}^2 \begin{pmatrix}1&0\\0&i\end{pmatrix}",
                            "Direct sum",
                        ),
                        (
                            r"\bigotimes_{i=1}^2 \begin{pmatrix}1&0\\0&i\end{pmatrix}",
                            "Tensor product",
                        ),
                    ],
                );
            });
    }
}

fn format_diagnostics(diags: &[latex::Diagnostic]) -> String {
    diags
        .iter()
        .take(2)
        .map(|d| match &d.hint {
            Some(h) => format!("{} ({h})", d.message),
            None => d.message.clone(),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}
fn primary_state(states: &[State], vote: Vote, questionable: bool) -> Option<&State> {
    if questionable || !matches!(vote, Vote::Agreed | Vote::Single) {
        return None;
    }
    shared_result(states).or_else(|| states.iter().find(|state| state.answer().is_some()))
}

// Numerical agreement alone does not imply identical clipboard text.
fn shared_result(states: &[State]) -> Option<&State> {
    let [first, second, third] = states else {
        return None;
    };
    let a = first.answer()?;
    for other in [second.answer()?, third.answer()?] {
        if a.plain != other.plain
            || a.approximation != other.approximation
            || a.warning != other.warning
            || a.check != other.check
        {
            return None;
        }
    }
    Some(
        states
            .iter()
            .find(|s| s.answer().is_some_and(|a| a.latex.is_some()))
            .unwrap_or(first),
    )
}

#[derive(Clone, Copy)]
enum FollowupAction {
    InsertReference,
    Factor,
    Plot,
    Differentiate,
    Integrate,
}

fn format_latex_var(variable: &str) -> String {
    const GREEK: &[&str] = &[
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
        "lambda", "mu", "nu", "xi", "omicron", "rho", "sigma", "tau", "upsilon", "phi", "chi",
        "psi", "omega", "Delta", "Theta", "Lambda", "Xi", "Sigma", "Upsilon", "Phi", "Psi",
        "Omega",
    ];
    let digit_idx = variable.find(|c: char| c.is_ascii_digit());
    let (base, sub) = match digit_idx {
        Some(i) => (&variable[..i], Some(&variable[i..])),
        None => (variable, None),
    };
    let base_tex = if GREEK.contains(&base) {
        format!("\\{base}")
    } else {
        base.to_owned()
    };
    match sub {
        Some(s) => format!("{base_tex}_{{{s}}}"),
        None => base_tex,
    }
}

fn format_followup(
    id: usize,
    variable: &str,
    mode: latex::InputMode,
    action: FollowupAction,
) -> String {
    if mode == latex::InputMode::Latex {
        let var = format_latex_var(variable);
        return match action {
            FollowupAction::InsertReference => format!("#{id}"),
            FollowupAction::Factor => format!("factor(#{id})"),
            FollowupAction::Plot => format!("plot #{id}, {var}=-\\pi..\\pi"),
            FollowupAction::Differentiate => format!("\\frac{{d}}{{d {var}}}\\left(#{id}\\right)"),
            FollowupAction::Integrate => format!("\\int #{id}\\,d {var}"),
        };
    }
    match action {
        FollowupAction::InsertReference => format!("#{id}"),
        FollowupAction::Factor => format!("factor #{id}"),
        FollowupAction::Plot => format!("plot #{id}, {variable}=-pi..pi"),
        FollowupAction::Differentiate => format!("diff #{id} wrt {variable}"),
        FollowupAction::Integrate => format!("integral #{id} wrt {variable}"),
    }
}

fn followup(ui: &mut Ui, id: usize, variable: &str, mode: latex::InputMode) -> Option<String> {
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        for (label, action) in [
            ("Insert reference", FollowupAction::InsertReference),
            ("Factor", FollowupAction::Factor),
            ("Plot", FollowupAction::Plot),
            ("Differentiate", FollowupAction::Differentiate),
            ("Integrate", FollowupAction::Integrate),
        ] {
            if ui.button(label).clicked() {
                next = Some(format_followup(id, variable, mode, action));
            }
        }
    });
    next
}

fn copy_buttons(ui: &mut Ui, state: &State) {
    ui.spacing_mut().interact_size.y = 27.;
    let Some(answer) = state.answer() else {
        return;
    };
    ui.separator();
    ui.weak("Copy");
    for (label, value) in [
        ("Exact", Some(answer.plain.as_str())),
        ("LaTeX", answer.latex.as_deref()),
        ("Decimal", answer.approximation.as_deref()),
    ] {
        if let Some(text) = value.filter(|s| !s.is_empty())
            && ui.link(label).on_hover_text(text).clicked()
        {
            ui.ctx().copy_text(text.to_owned());
        }
    }
}

fn engine_details(ui: &mut Ui, name: &str, state: &State) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong(name);
        copy_buttons(ui, state);
    });
    match state {
        State::Error(e) => {
            ui.weak(e);
        }
        State::Pending(_) => {
            ui.weak("Calculating…");
        }
        State::Done(a) => {
            ui.monospace(&a.plain);
            if let Some(v) = &a.approximation {
                ui.label(format!("≈ {v}"));
            }
            if !a.warning.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, &a.warning);
            }
        }
    }
}

fn welcome(ui: &mut Ui) {
    ui.add_space(12.);
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height().min(600.) * 0.24);
        ui.strong("Type an expression in the field below");
        ui.weak("Syntax lists the commands. Tools holds saved values and number formats.");
        ui.add_space(10.);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn expr(s: &str) -> expression::Expr {
        Scope::default()
            .compile(s)
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .expr
    }
    fn number(n: f64) -> Answer {
        serde_json::from_value(serde_json::json!({"value":n,"plain":n.to_string()})).unwrap()
    }
    #[test]
    fn copy_controls_merge_only_identical_completed_results() {
        let five = || State::Done(number(5.));
        let mut states = [five(), five(), five()];
        assert!(shared_result(&states).is_some());
        assert!(shared_result(&states[..2]).is_none());
        let mut rendered = number(5.);
        rendered.latex = Some("5".into());
        states[2] = State::Done(rendered);
        assert_eq!(
            shared_result(&states)
                .unwrap()
                .answer()
                .unwrap()
                .latex
                .as_deref(),
            Some("5")
        );
        for (plain, decimal, warning) in [
            ("5.0", None, ""),
            ("5", Some("5.000"), ""),
            ("5", None, "Inconclusive"),
        ] {
            let mut answer = number(5.);
            answer.plain = plain.into();
            answer.approximation = decimal.map(str::to_owned);
            answer.warning = warning.into();
            states[2] = State::Done(answer);
            assert!(shared_result(&states).is_none());
        }
        states[2] = State::Error("Unavailable".into());
        assert!(shared_result(&states).is_none());
    }
    #[test]
    fn examples_lower_to_structured_math() {
        for (s, op) in [
            ("factor x^4 - 1", "factor"),
            ("solve x^2 - 5*x + 6 = 0 for x", "solve"),
            ("diff sin(x^2) wrt x", "derivative"),
            ("integral sin(x), x=0..pi", "integrate"),
            ("det [1 2; 3 4]", "det"),
        ] {
            let e = expr(s);
            assert_eq!(e.0, op, "{e:?}");
        }
        let conv = Scope::default().compile("10 km to mi").unwrap();
        assert!(conv.unit_output.is_some());
        assert_eq!(conv.expr.0, "/");
        assert!(plot::Graph::new(&expr("plot sin(x) x=-pi..pi")).is_ok());
    }
    #[test]
    fn powers_and_references_preserve_grouping() {
        let mut scope = Scope::default();
        let a = scope.compile("A = 12").unwrap();
        assert_eq!(a.binding.as_deref(), Some("A"));
        scope.vars.insert("A".into(), a.expr.source());
        scope.refs.insert(1, "(3+4)".into());
        for (text, expected) in [
            ("-2^2", -4.),
            ("2^-2", 0.25),
            ("2^3^2", 512.),
            ("#1 * A", 84.),
        ] {
            let e = scope.compile(text).unwrap().expr;
            assert_eq!(check::value(&e, "", 0.), Some(expected), "{text}");
        }
    }
    #[test]
    fn followups_can_reference_an_earlier_function() {
        let mut scope = Scope::default();
        scope.refs.insert(1, "sin(x)".into());
        for text in [
            "diff #1 wrt x",
            "integral #1 wrt x",
            "plot #1, x=-10..10",
            "factor #1",
        ] {
            let input = scope
                .compile(text)
                .unwrap_or_else(|err| panic!("{text} · {err}"));
            assert_eq!(input.expr.1[0].source(), "sin(x)");
        }
    }
    #[test]
    fn rejects_python_and_excessive_input() {
        for input in [
            "__import__('os')",
            "print('bad')",
            "x; y",
            "open(1).read('x')",
            &"(".repeat(256),
        ] {
            assert!(Scope::default().compile(input).is_err(), "{input}");
        }
    }
    #[test]
    fn symbolic_reference_uses_a_parseable_engine_and_preview_accepts_unicode() {
        let scope = Scope::default();
        assert_eq!(scope.preview("π × 2 ÷ 2 − π"), Some(0.));
        let mut answer = number(0.);
        answer.plain = "x^2/2".into();
        answer.value = None;
        let row = Row {
            input: scope.compile("integral x").unwrap(),
            input_latex: None,
            states: vec![
                State::Error("offline".into()),
                State::Error("offline".into()),
                State::Done(answer),
            ],
            vote: Vote::Single,
            text: String::new(),
            graph: None,
            input_preview: Default::default(),
            preview: Default::default(),
        };
        let expr = expression::parse(&row.reference().unwrap()).unwrap();
        assert_eq!(check::value(&expr, "x", 4.), Some(8.));
    }
    #[test]
    fn samples_catch_known_integration_failures() {
        for input in ["integral x, x=-1..1", "integral 0, x=0..3"] {
            assert_eq!(check::test(&expr(input), &number(0.)), Check::Passed);
        }
        // Sage 10.10's symbolic integral disagrees with its own numerical integral.
        let endpoint = latex::compile(r"\int_0^1 \frac{\sin x}{x}\,dx", &Scope::default())
            .unwrap()
            .expr;
        assert_eq!(
            check::test(&endpoint, &number(4.087675723956976)),
            Check::Mismatch
        );
        assert_eq!(
            check::test(&endpoint, &number(0.946083070367183)),
            Check::Passed
        );
        let sinc = expr("integral sin(x)/x, x=-1..1");
        assert_eq!(check::test(&sinc, &number(8.1753514479)), Check::Mismatch);
        assert_eq!(check::test(&sinc, &number(1.89216614073)), Check::Passed);
        assert_eq!(
            check::test(&expr("integral 1/x^2, x=-1..1"), &number(23213.9)),
            Check::Unstable
        );
        assert_ne!(
            check::test(&expr("integral exp(-(x-7)^2), x=0..1000"), &number(0.)),
            Check::Passed
        );
    }
    #[test]
    fn slope_checks_catch_wrong_primitive() {
        let e = expr("integral x^2");
        let mut a = number(0.);
        a.value = None;
        a.samples = check::points(&e)
            .into_iter()
            .map(|x| Some(x.powi(3) / 3. + 7.))
            .collect();
        assert_eq!(check::test(&e, &a), Check::Passed);
        a.samples[0] = Some(-9.);
        assert_eq!(check::test(&e, &a), Check::Mismatch);
    }
    #[test]
    fn vote_counts_only_comparable_results() {
        let done = |v| State::Done(number(v));
        assert_eq!(
            check::vote(&[done(1.), done(2.), done(1.)]),
            Vote::Split(0, 2)
        );
        assert_eq!(
            check::vote(&[done(1.), done(2.), done(3.)]),
            Vote::Different
        );
        assert_eq!(
            check::vote(&[done(1.), done(1.), State::Error("timeout".into())]),
            Vote::Agreed
        );
        let mut held = number(7.);
        held.warning = "No conclusive result".into();
        assert_eq!(
            check::vote(&[done(1.), done(2.), State::Done(held)]),
            Vote::Conflict
        );
    }
    #[test]
    fn comparison_tolerates_roundoff() {
        assert_eq!(check::agree(&number(0.3), &number(0.1 + 0.2)), Some(true));
        assert_eq!(check::agree(&number(1.), &number(1.1)), Some(false));
    }

    #[test]
    fn ambiguous_latex_refuses_submission_and_preserves_wip_prompt() {
        let mut calc = Calculator::default();
        for wip in [
            r"2\sin",
            r"2\int",
            r"2\sqrt{+}",
            r"2\phantom{3}+4",
            r"\int_0^1\frac{dx}{2,3}",
            r"\int_0^1 x/dx",
            r"\frac{d}{di}i^2",
            r"\sin^{-1} x",
            r"\int x^2",
            r"\oint_C z\,dz",
            r"\frac{xy}{2}",
        ] {
            let analysis = latex::analyze(wip, &calc.scope);
            assert!(
                analysis.compiled.is_none() && !analysis.diagnostics.is_empty(),
                "{wip}"
            );
            calc.prompt = wip.into();
            let err = calc.submit().unwrap_err();
            assert!(!err.is_empty());
            assert_eq!(calc.prompt, wip, "WIP input must not be cleared on refusal");
            assert!(calc.tape.is_empty(), "refused input must not push to tape");
        }
        calc.input_mode = latex::InputMode::Latex;
        calc.prompt = "xy + 1".into();
        let err = calc.submit().unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(calc.prompt, "xy + 1");
        assert!(calc.tape.is_empty());
    }

    #[test]
    fn plain_calls_degrees_and_latex_constants() {
        let mut calc = Calculator::default();
        for call in ["pi()", "e()", "x()", "ans()"] {
            assert!(calc.scope.compile(call).is_err(), "{call}");
        }
        for empty in ["set()", "[]"] {
            assert!(calc.scope.compile(empty).is_ok());
        }
        for text in ["sin(sqrt(900)°)", "sin(sqrt (900)°)"] {
            assert!((calc.scope.preview(text).unwrap() - 0.5).abs() < 1e-12);
        }
        calc.input_mode = latex::InputMode::Latex;
        for (prompt, expected) in [
            ("$2+$", r"$2+\pi$"),
            (" $$2+$$ ", r" $$2+\pi$$ "),
            (r"\[2+\]", r"\[2+\pi\]"),
            (r"\(2+\)", r"\(2+\pi\)"),
        ] {
            calc.prompt = prompt.into();
            calc.insert_constant("pi".into());
            assert_eq!(calc.prompt, expected);
            assert!(latex::compile(&calc.prompt, &calc.scope).is_ok());
        }
        for (constant, expected) in [
            ("pi", std::f64::consts::PI),
            ("((1+sqrt(5))/2)", 1.618033988749895),
        ] {
            calc.prompt.clear();
            calc.insert_constant(constant.into());
            let expr = latex::compile(&calc.prompt, &calc.scope).unwrap().expr;
            assert_eq!(check::value(&expr, "", 0.), Some(expected));
        }
    }

    #[test]
    fn matrix_vote_uses_sage_rows_without_changing_display() {
        let matrix = |text: &str| {
            let mut answer = Answer::default();
            answer.plain = text.to_owned();
            answer
        };
        let mut sage = matrix("[ 7 10]\n[15 22]");
        sage.approximation = Some("[[7, 10], [15, 22]]".into());
        let mut states = [
            State::Done(matrix("{{7,10},{15,22}}")),
            State::Done(sage),
            State::Done(matrix("[[7,10],[15,22]]")),
        ];
        assert_eq!(check::vote(&states), Vote::Agreed);
        states[0] = State::Done(matrix("{{1,4},{9,16}}"));
        assert_eq!(check::vote(&states), Vote::Split(1, 2));
        assert_eq!(states[1].answer().unwrap().plain, "[ 7 10]\n[15 22]");
    }

    #[test]
    fn valid_latex_submits_and_clears_prompt() {
        let mut calc = Calculator {
            prompt: r"\begin{cases} x^2 & x \ge 0 \\ -x & \text{otherwise} \end{cases}".into(),
            ..Default::default()
        };
        calc.submit().unwrap();
        assert!(calc.prompt.is_empty());
        assert_eq!(calc.tape.len(), 1);
        assert_eq!(calc.tape[0].input.expr.0, "piecewise");
        assert_eq!(check::value(&calc.tape[0].input.expr, "x", -2.0), Some(2.0));
        assert_eq!(check::value(&calc.tape[0].input.expr, "x", 3.0), Some(9.0));
    }

    #[test]
    fn variable_rebinding_invalidates_cached_numeric_preview() {
        let mut calc = Calculator {
            prompt: r"\alpha + 1".into(),
            ..Default::default()
        };
        calc.scope.vars.insert("alpha".into(), "10".into());
        calc.scope_version = 1;
        assert_eq!(calc.current_analysis().numeric_val, Some(11.0));

        // Same map length (1), updated value + bumped version.
        calc.scope.vars.insert("alpha".into(), "25".into());
        calc.scope_version = 2;
        assert_eq!(calc.current_analysis().numeric_val, Some(26.0));
    }

    #[test]
    fn toolbar_mode_and_recall_reset_transient_state() {
        let mut calc = Calculator {
            prompt: r"\frac{1}{2}".into(),
            ..Default::default()
        };
        assert_eq!(calc.mode_label(), "Auto");
        calc.cycle_input_mode();
        assert_eq!(calc.mode_label(), "LaTeX");
        calc.cycle_input_mode();
        assert_eq!(calc.mode_label(), "Plain");
        calc.cycle_input_mode();
        assert_eq!(calc.mode_label(), "Auto");

        let ctx = egui::Context::default();
        let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                let _ = calc.prompt_preview.show_live_equation(ui, r"\frac{1}{2}");
            });
        });
        assert!(!calc.prompt_preview.is_clear());

        calc.submit().unwrap();
        assert!(calc.prompt_preview.is_clear());
        assert!(calc.cached_analysis.is_none());
        assert_eq!(calc.tape[0].input_latex.as_deref(), Some(r"\frac{1}{2}"));
        assert!(!calc.tape[0].input_preview.is_clear());

        calc.error = Some("stale error".into());
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| calc.recall(ui));
        });
        assert_eq!(calc.prompt, r"\frac{1}{2}");
        assert!(calc.error.is_none());
    }

    #[test]
    fn latex_mode_followups_compile_cleanly_including_greek_subscripts() {
        let mut scope = Scope::default();
        scope.refs.insert(1, "(alpha1^2+1)".into());
        for var in ["x", "x1", "alpha", "alpha1"] {
            for action in [
                FollowupAction::InsertReference,
                FollowupAction::Factor,
                FollowupAction::Plot,
                FollowupAction::Differentiate,
                FollowupAction::Integrate,
            ] {
                let cmd = format_followup(1, var, latex::InputMode::Latex, action);
                assert!(
                    latex::compile(&cmd, &scope).is_ok(),
                    "failed to compile follow-up '{cmd}' for var '{var}'"
                );
            }
        }
    }

    fn pending_calculation(
        calc: &mut Calculator,
        text: &str,
        mode: latex::InputMode,
    ) -> tokio::sync::oneshot::Sender<Result<Answer>> {
        let input = if latex::effective_is_latex(text, mode) {
            latex::compile(text, &calc.scope).unwrap()
        } else {
            calc.scope.compile(text).unwrap()
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        calc.tape.push(Row {
            text: text.into(),
            input_latex: None,
            input,
            graph: None,
            states: vec![State::Pending(rx)],
            vote: Vote::Empty,
            input_preview: Default::default(),
            preview: Default::default(),
        });
        tx
    }

    fn finish_calculation(
        ctx: &egui::Context,
        calc: &mut Calculator,
        tx: tokio::sync::oneshot::Sender<Result<Answer>>,
        value: f64,
    ) {
        assert!(tx.send(Ok(number(value))).is_ok());
        let _ = clip_ui::test_support::run_frame(ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| calc.poll(ui));
        });
    }

    #[test]
    fn successful_unit_answers_keep_dimensions_in_bindings_ans_and_tape_rows() {
        let ctx = egui::Context::default();
        let mut calc = Calculator::default();
        for (prompt, answer) in [("length = 2 m", 2.), ("2 m to cm", 200.)] {
            let tx = pending_calculation(&mut calc, prompt, latex::InputMode::Plain);
            finish_calculation(&ctx, &mut calc, tx, answer);
        }
        for (prompt, metres) in [
            ("length + 30 cm", 2.3),
            ("ans + 1 m", 3.),
            ("#2 + 10 cm", 2.1),
        ] {
            assert_eq!(calc.scope.preview(prompt), Some(metres), "{prompt}");
            assert!(calc.scope.compile(prompt).unwrap().unit_output.is_some());
        }
    }

    #[test]
    fn poll_keeps_newer_binding_when_older_row_finishes_last_and_insert_constant_clears_state() {
        let mut calc = Calculator::default();
        let tx_old = pending_calculation(&mut calc, "a = 1", latex::InputMode::Latex);
        let tx_new = pending_calculation(&mut calc, "a = 2", latex::InputMode::Latex);
        let ctx = egui::Context::default();
        finish_calculation(&ctx, &mut calc, tx_new, 2.);
        assert_eq!(calc.scope.vars.get("a").map(String::as_str), Some("2"));
        finish_calculation(&ctx, &mut calc, tx_old, 1.);
        assert_eq!(calc.scope.vars.get("a").map(String::as_str), Some("2"));

        calc.error = Some("stale error".into());
        calc.history = Some(0);
        calc.insert_constant("3.14".into());
        assert_eq!(calc.prompt, "3.14");
        assert!(calc.error.is_none());
        assert!(calc.history.is_none());
        assert!(calc.focus);
    }

    #[test]
    fn clear_tape_increments_plot_generation_and_resets_bindings() {
        let mut calc = Calculator {
            prompt: "plot sin(x)".into(),
            input_mode: latex::InputMode::Latex,
            ..Default::default()
        };
        calc.submit().unwrap();
        calc.scope.vars.insert("a".into(), "1".into());
        calc.binding_row.insert("a".into(), 0);
        let before = calc.plot_generation;

        calc.clear_tape();
        assert_eq!(calc.plot_generation, before + 1);
        assert!(calc.tape.is_empty());
        assert!(calc.binding_row.is_empty());
        assert!(calc.scope.vars.is_empty());
        assert_eq!(calc.input_mode, latex::InputMode::Latex);
    }

    #[test]
    fn live_latex_preview_panel_grows_to_fit_tall_content_and_resets_when_hidden() {
        let mut calc = Calculator {
            prompt: r"\unknowncmd + \frac{1}{ + \alpha + \beta + \gamma".into(),
            ..Default::default()
        };
        let palette = AppPalette::default();
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(520.0, 520.0),
            )),
            ..Default::default()
        };

        let render = |calc: &mut Calculator| -> f32 {
            let mut panel_height = 0.0_f32;
            let _ = clip_ui::test_support::run_frame(&ctx, input(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let before = ui.available_height();
                        calc.live_latex_preview(ui, &palette);
                        panel_height = (before - ui.available_height()).max(0.0);
                    });
                });
            });
            panel_height
        };

        // Frame 1 uses the initial fallback height; subsequent frames grow to fit full content.
        let initial_height = render(&mut calc);
        let settled_height = render(&mut calc);
        let stable_height = render(&mut calc);
        assert!(
            settled_height > initial_height,
            "preview strip should grow to fit wrapped diagnostics: initial={initial_height}, settled={settled_height}"
        );
        assert!(
            (stable_height - settled_height).abs() < 1.0,
            "preview strip height should stabilize: settled={settled_height}, stable={stable_height}"
        );
        assert!(
            settled_height >= calc.latex_preview_content_height,
            "panel height ({settled_height}) should hold full content height ({})",
            calc.latex_preview_content_height
        );

        // Switching to a shorter valid prompt shrinks the preview strip back down.
        calc.prompt = r"\frac{1}{2}".into();
        let _ = render(&mut calc);
        let shrunk_height = render(&mut calc);
        assert!(
            shrunk_height < settled_height,
            "preview strip should shrink back for shorter content: settled={settled_height}, shrunk={shrunk_height}"
        );

        // Clearing the prompt hides the strip in `show()` and resets cached preview height.
        calc.prompt.clear();
        let _ = clip_ui::test_support::run_frame(&ctx, input(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    calc.show(ui, &palette);
                });
            });
        });
        assert_eq!(calc.latex_preview_content_height, 0.0);
    }

    #[test]
    fn user_defined_functions_register_evaluate_plot_and_clear_on_tape() {
        let mut calc = Calculator {
            prompt: "f(x) = x^2 + 1".into(),
            ..Default::default()
        };
        calc.submit().unwrap();
        assert_eq!(calc.tape.len(), 1);
        assert_eq!(calc.tape[0].status(), "");
        assert!(calc.scope.funcs.contains_key("f"));
        assert_eq!(calc.scope.preview("f(4)"), Some(17.0));

        calc.prompt = r"\sqrt{f(4) - 1}".into();
        assert_eq!(calc.current_analysis().numeric_val, Some(4.0));

        calc.prompt = "plot f(x)".into();
        calc.submit().unwrap();
        assert!(calc.tape[1].graph.is_some());

        calc.clear_tape();
        assert!(calc.scope.funcs.is_empty());
        assert_eq!(calc.scope.preview("f(4)"), None);
    }

    #[test]
    fn implicit_solve_tape_submission_populates_vote_and_preserves_plots() {
        let mut calc = Calculator {
            prompt: "x^2 - 5x + 6 = 0".into(),
            ..Default::default()
        };
        calc.submit().unwrap();
        assert_eq!(calc.tape.len(), 1);
        assert_eq!(calc.tape[0].input.expr.0, "solve");
        assert!(calc.tape[0].input.binding.is_none());

        calc.prompt = "plot y = x^2".into();
        calc.submit().unwrap();
        assert_eq!(calc.tape.len(), 2);
        assert!(calc.tape[1].graph.is_some());
    }

    #[test]
    fn live_plain_preview_strip_renders_flagship_expansion_and_resets_when_cleared() {
        let ctx = egui::Context::default();
        let palette =
            AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut calc = Calculator {
            prompt: "10*J/(196x^2)=4*kW/s".into(),
            ..Default::default()
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            calc.show(ui, &palette);
        });
        output.textures_delta.clear();
        let cached = calc
            .cached_plain
            .as_ref()
            .expect("plain interpretation cached");
        assert!(cached.interpretation.error.is_none());
        let expanded = cached.interpretation.expanded.as_deref().unwrap();
        assert!(
            expanded.contains("Joule") && expanded.contains("kilowatt"),
            "{expanded}"
        );

        calc.fill(String::new());
        assert!(calc.cached_plain.is_none());
    }

    #[test]
    fn date_arithmetic_submits_deterministically_and_preserves_integer_subtraction() {
        let mut calc = Calculator {
            prompt: "2027-01-01 - 2026-12-29".into(),
            ..Default::default()
        };
        calc.submit().unwrap();
        assert_eq!(calc.tape.len(), 1);
        assert_eq!(calc.tape[0].answers().next().unwrap().plain, "3 days");
        assert_eq!(calc.tape[0].status(), "Calendar");
        assert!(calc.workers.is_none());

        // Spaced hyphens stay ordinary arithmetic (2026 - 12 - 29 = 1985).
        let math = calc.scope.compile("2026 - 12 - 29").unwrap();
        assert_eq!(check::value(&math.expr, "", 0.0), Some(1985.0));
    }
}
