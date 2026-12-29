//! Mermaid block diagrams. The first occurrence of an ID owns its grid
//! position. Later occurrences (including link endpoints) refer back to it.
use super::*;
use canvas::{Pick, Scene, View};
use clip_diagrams::diagram::mermaid_source::{
    Model,
    families::block::{BlockEdge, BlockNode},
};
use clip_ui::{buttons::selection_button, icons::Icon};
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};

mod edit;
mod layout;
mod paint;
mod panel;
mod source;
#[cfg(test)]
mod tests;
mod tools;

const MAX_COLUMNS: usize = 32;
const MAX_CELLS: usize = 384;

#[derive(Default)]
struct Token {
    // The declaration excludes the outer block prefix and the end keyword.
    whole: Range<usize>,
    name: Range<usize>,
    shape: Range<usize>,
    label: Option<Range<usize>>,
    width: Range<usize>,
}

struct Item {
    data: BlockNode,
    parent: usize,
    children: Vec<usize>,
    span: usize,
    cols: Option<usize>,
    // A gap with width three is one authored token and three model children.
    slots: usize,
    columns: Option<Range<usize>>,
    column_lines: Vec<Range<usize>>,
    token: Token,
    extent: Range<usize>,
    repeated: Vec<Token>,
    tint: Option<Color32>,
    stroke: Option<Color32>,
}
impl Item {
    fn group(&self) -> bool {
        self.data.block_type == "composite"
    }
    fn gap(&self) -> bool {
        self.data.block_type == "space"
    }
    fn named(&self) -> bool {
        !self.token.name.is_empty()
    }
    fn caption(&self) -> &str {
        if self.gap() {
            "Gap"
        } else if !self.data.label.is_empty() {
            &self.data.label
        } else if self.named() {
            &self.data.id
        } else {
            "Group"
        }
    }
    fn visible(&self) -> &Token {
        self.repeated
            .iter()
            .rev()
            .find(|t| t.label.is_some())
            .unwrap_or(&self.token)
    }
}

struct Link {
    data: BlockEdge,
    ends: [usize; 2],
    tokens: [Range<usize>; 2],
    marker: Range<usize>,
    label: Option<Range<usize>>,
}
impl Link {
    fn extent(&self) -> Range<usize> {
        self.tokens[0].start..self.tokens[1].end
    }
}

struct Directive {
    line: Range<usize>,
    targets: Vec<Range<usize>>,
    style: Option<Range<usize>>,
}

struct Grid {
    items: Vec<Item>,
    links: Vec<Link>,
    directives: Vec<Directive>,
}

struct Blocks {
    grid: Grid,
    map: layout::Map,
    // A structural edit cannot put a reference before its declaration.
    // Only diagrams with inline or interleaved links need a second index.
    separated: Option<(String, Grid)>,
    tools: tools::Tools,
}

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Blocks::read(s)?))
}

impl Blocks {
    fn read(s: &str) -> Result<Self, String> {
        let grid = Grid::read(s)?;
        let map = layout::Map::build(&grid)?;
        let separated = grid.separate(s)?;
        Ok(Self {
            grid,
            map,
            separated,
            tools: Default::default(),
        })
    }
    fn structural<'a>(&'a self, s: &'a str) -> (&'a Grid, &'a str) {
        self.separated
            .as_ref()
            .map_or((&self.grid, s), |(text, grid)| (grid, text))
    }
}

impl Surface for Blocks {
    fn owns_escape(&self) -> bool {
        self.tools.connect || self.tools.adding.is_some() || self.tools.form.is_some()
    }
    fn cancel(&mut self) {
        self.tools.clear();
    }
    fn selected(&self) -> Option<Pick> {
        self.tools.selected
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(s, view);
        self.toolbar(ui, p, view);
        let (r, response) = drawing::canvas(ui, view);
        view.update_rect(ui, &response, self.map.bounds);
        if std::mem::take(&mut self.tools.reveal)
            && let Some(pick) = self.tools.selected
        {
            view.reveal(self.map.focus(pick), r)
        }
        let pt = ui
            .input(|i| clip_ui::ui_ext::primary_release(i).or_else(|| i.pointer.interact_pos()))
            .filter(|&pt| r.contains(pt))
            .map(|pos| view.world(pos, r));
        let command = if self.tools.form.is_none() && ui.is_enabled() {
            self.pointer(ui, s, &response, view, pt)
        } else {
            None
        };
        let hover = pt.and_then(|pt| {
            self.socket(pt)
                .map(Into::into)
                .or_else(|| self.map.hit(&self.grid, pt))
        });
        self.paint(&view.scene(ui, r, p), p, pt, hover);
        ui.small(self.hint());
        if self.tools.form.is_some() {
            return self.popup(ui, p, s, view, r);
        }
        if let Some(pt) = pt {
            self.feedback(response, pt, hover)
        }
        self.execute(s, view, command?)
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        self.inspector(ui, panel)
    }
}
