//! PlantUML's modern activity syntax describes ordered, nested paths. A slot
//! on the map is a position in one of those paths, never an arbitrary edge.
use super::*;
use canvas::{Pick, Port, View};
use clip_ui::icons::Icon;
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};

mod appearance;
mod edit;
mod gestures;
mod lanes;
mod map;
mod paint;
mod panel;
mod source;
#[cfg(test)]
mod tests;

pub(super) use source::matches;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let flow = Flow::read(s)?;
    Ok(Box::new(Activity {
        map: map::Map::layout(&flow, s),
        flow,
        tools: Tools::default(),
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Action,
    Decision,
    Switch,
    Fork,
    Split,
    While,
    Repeat,
    Group,
    Start,
    Stop,
    End,
    Break,
    Kill,
    Detach,
}
use Kind::*;

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Action => "Action",
            Decision => "Decision",
            Switch => "Switch",
            Fork => "Fork",
            Split => "Split",
            While => "While",
            Repeat => "Repeat",
            Group => "Group",
            Start => "Start",
            Stop => "Stop",
            End => "End",
            Break => "Break",
            Kill => "Kill",
            Detach => "Detach",
        }
    }

    fn terminal(self) -> bool {
        matches!(self, Stop | End | Break | Kill | Detach)
    }

    fn branches(self) -> bool {
        matches!(self, Decision | Switch | Fork | Split)
    }

    fn composite(self) -> bool {
        self.branches() || matches!(self, While | Repeat | Group)
    }
}

#[derive(Debug)]
struct Field {
    name: &'static str,
    span: Range<usize>,
    /// Syntax to add before a new optional parenthesized label.
    prefix: Option<&'static str>,
}

impl Field {
    fn new(name: &'static str, span: Range<usize>) -> Self {
        Self {
            name,
            span,
            prefix: None,
        }
    }
}

#[derive(Debug)]
struct Step {
    kind: Kind,
    /// Whole physical statement including its nested branches and notes.
    span: Range<usize>,
    head: Range<usize>,
    fields: Vec<Field>,
    style: Option<appearance::Style>,
    lane: Option<usize>,
    path: usize,
    arms: Vec<usize>,
}

impl Step {
    fn attribute<'a>(&self, s: &'a str, name: &str) -> Option<&'a str> {
        self.fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| &s[f.span.clone()])
    }
}

#[derive(Debug, Default)]
struct Path {
    owner: Option<usize>,
    head: Range<usize>,
    fields: Vec<Field>,
    items: Vec<usize>,
    /// Byte offset before the next branch, closing statement or end of file.
    end: usize,
}

#[derive(Debug, Default)]
struct Flow {
    title: Option<Range<usize>>,
    steps: Vec<Step>,
    paths: Vec<Path>,
    lanes: Vec<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gap {
    path: usize,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Step(usize),
    Path(usize),
}

impl Flow {
    fn fields(&self, target: Target) -> &[Field] {
        match target {
            Target::Step(i) => &self.steps[i].fields,
            Target::Path(i) => &self.paths[i].fields,
        }
    }

    fn head(&self, target: Target) -> Range<usize> {
        match target {
            Target::Step(i) => self.steps[i].head.clone(),
            Target::Path(i) => self.paths[i].head.clone(),
        }
    }

    fn label<'a>(&self, s: &'a str, target: Target) -> &'a str {
        let fallback = match target {
            Target::Step(i) => self.steps[i].kind.name(),
            Target::Path(i) => match self.steps[self.paths[i].owner.unwrap()].kind {
                Decision if self.otherwise(i) => "else",
                Decision => "then",
                Fork => "parallel",
                Split => "split",
                _ => "case",
            },
        };
        self.fields(target)
            .first()
            .map(|f| &s[f.span.clone()])
            .filter(|t| !t.is_empty())
            .unwrap_or(fallback)
    }

    fn arm_label(&self, s: &str, owner: usize, row: usize) -> String {
        let step = &self.steps[owner];
        if matches!(step.kind, Fork | Split) {
            return format!("Path {}", row + 1);
        }
        let target = Target::Path(step.arms[row]);
        let label = self.label(s, target);
        if let [_, branch] = self.fields(target)
            && !branch.span.is_empty()
        {
            format!(
                "{} · {}",
                short(label, 14),
                short(&s[branch.span.clone()], 8)
            )
        } else {
            short(label, 22)
        }
    }

    fn otherwise(&self, path: usize) -> bool {
        let arm = &self.paths[path];
        let owner = &self.steps[arm.owner.unwrap()];
        owner.kind == Decision && owner.arms[0] != path && arm.fields.len() == 1
    }
}

struct Activity {
    flow: Flow,
    map: map::Map,
    tools: Tools,
}

#[derive(Default)]
struct Tools {
    selected: Option<Target>,
    draft: Vec<String>,
    before_popup: Option<Vec<String>>,
    place: Option<Kind>,
    drag: Option<Target>,
    dragging_tool: bool,
    reveal: bool,
    popup: Option<Form>,
    fresh: bool,
    new_step: edit::NewStep,
    search: String,
    lane: String,
    problem: Option<&'static str>,
    confirm: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Edit(Target),
    Add(Gap, Kind),
    Wrap(usize, Kind),
    Branch(usize, bool),
}

impl Activity {
    fn select(&mut self, s: &str, target: Option<Target>) {
        self.cancel();
        self.tools.selected = target;
        self.tools.draft = target
            .into_iter()
            .flat_map(|t| self.flow.fields(t))
            .map(|f| s[f.span.clone()].to_string())
            .collect();
        self.tools.lane.clear();
    }

    fn apply(&mut self, view: &mut View, result: edit::Edit) -> Option<String> {
        match result {
            Ok((source, anchor)) => {
                view.field_focus = anchor;
                self.cancel();
                Some(source)
            }
            Err(error) => {
                self.tools.problem = Some(error);
                None
            }
        }
    }
}

impl Surface for Activity {
    fn owns_escape(&self) -> bool {
        self.tools.place.is_some() || self.tools.popup.is_some() || self.tools.confirm
    }
    fn cancel(&mut self) {
        self.tools.place = None;
        self.tools.drag = None;
        self.tools.dragging_tool = false;
        self.tools.popup = None;
        if let Some(original) = self.tools.before_popup.take() {
            self.tools.draft = original;
        }
        self.tools.problem = None;
        self.tools.confirm = false;
    }
    fn selected(&self) -> Option<Pick> {
        self.tools.selected.map(|target| match target {
            Target::Step(i) => i.into(),
            Target::Path(j) => Pick::Link(j),
        })
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(anchor) = view.field_focus.take() {
            self.select(s, self.flow.resolve(anchor));
            // Preserve Fit through growing branches. Only a manually positioned
            // camera might hide the accepted target outside the viewport.
            self.tools.reveal = view.manual;
        }
        self.toolbar(ui, p, view);
        let (_, response) = drawing::canvas(ui, view);
        let change = self.canvas(ui, s, p, view, response);
        if let Some(error) = self.tools.problem {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        } else if let Some(kind) = self.tools.place {
            ui.small(format!(
                "Choose a + to insert {}   ·   Esc cancels",
                kind.name()
            ));
        } else if let Some(Target::Path(_)) = self.tools.drag {
            ui.small("Drop on a sibling label to exchange the actions   ·   Labels stay in place");
        } else if self.tools.drag.is_some() {
            ui.small("Drop on a + to move this step and its paths   ·   Esc cancels");
        } else {
            ui.small("Drag steps to reorder   ·   Click an arrow to insert   ·   Double-click to edit   ·   Scroll to zoom");
        }
        change
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        self.panel(ui, panel)
    }
}
