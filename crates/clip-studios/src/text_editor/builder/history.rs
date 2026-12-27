//! Mermaid gitGraph. Lanes follow the renderer's branch order. A timeline
//! column belongs to one commit, even when its ID is generated on each parse.
//! Only source spans and stable sequence numbers cross the edit boundary.
use super::*;
use canvas::{Pick, Scene, View};
use clip_diagrams::diagram::mermaid_source::{
    Model,
    families::git_graph::{GitGraphCommit, GitGraphDiagramModel},
};
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};

mod edit;
mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(History::read(s)?))
}

const MAX_BRANCHES: usize = 48;
const MAX_COMMITS: usize = 384;
const MAX_TAGS: usize = 24;
const MERGE: i64 = 3;
const PICK: i64 = 4;
const STYLES: [&str; 3] = ["NORMAL", "REVERSE", "HIGHLIGHT"];

struct Field {
    key: String,
    value: Range<usize>,
    // Includes separating space, keyword and quotes. Used to remove a tag.
    argument: Range<usize>,
}

struct Command {
    line: Range<usize>,
    append: usize,
    fields: Vec<Field>,
}

impl Command {
    fn value(&self, key: &str) -> Option<Range<usize>> {
        self.fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
    }
    fn tags(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| f.key == "tag")
    }
}

#[derive(Default)]
struct Lane {
    name: String,
    definition: Option<Command>,
    names: Vec<Range<usize>>,
    checkouts: Vec<Command>,
    branches_from_here: bool,
    fork: Option<usize>,
    head: Option<usize>,
}

struct Commit {
    data: GitGraphCommit,
    cmd: Command,
    lane: usize,
    parents: Vec<usize>,
    merged_lane: Option<usize>,
}

impl Commit {
    fn kind(&self) -> &'static str {
        match self.data.commit_type {
            MERGE => "Merge",
            PICK => "Cherry-pick",
            _ => "Commit",
        }
    }

    // A pick's id: identifies its source, not the new commit.
    fn id(&self) -> Option<&str> {
        if self.data.commit_type == PICK {
            return None;
        }
        self.cmd.value("id").map(|_| self.data.id.as_str())
    }

    fn style(&self) -> usize {
        self.data
            .custom_type
            .unwrap_or(if self.data.commit_type < MERGE {
                self.data.commit_type
            } else {
                0
            }) as usize
    }

    fn caption(&self) -> String {
        if let Some(id) = self.id() {
            return id.to_owned();
        }
        match self.data.commit_type {
            MERGE => "Merge".into(),
            PICK => "Pick".into(),
            _ if !self.data.message.is_empty() => self.data.message.clone(),
            _ => format!("#{}", self.data.seq + 1),
        }
    }
}

#[derive(Default)]
struct Draft {
    name: String,
    message: String,
    style: usize,
    tags: Vec<String>,
    parent: usize,
    branch: String,
}

#[derive(Clone, Copy)]
enum Drag {
    Join(Pick),
    Order(usize),
}

struct History {
    title: drawing::Title,
    direction: String,
    orientation: Range<usize>,
    indent: String,
    lanes: Vec<Lane>,
    commits: Vec<Commit>,
    active: usize,
    selected: Pick,
    draft: Draft,
    drag: Option<Drag>,
    ranks: Option<Vec<u64>>,
    // Sticky branch labels use the same world-space offset for hit tests.
    label_offset: f32,
    reveal: bool,
    note: Option<&'static str>,
}

impl History {
    fn lane(&self, pick: Pick) -> usize {
        match pick {
            Pick::Link(i) => i,
            Pick::Port(port) => self.commits[port.node].lane,
        }
    }

    fn select(&mut self, pick: Pick) {
        self.selected = pick;
        self.note = None;
        self.draft = match pick {
            Pick::Link(i) => Draft {
                name: self.lanes[i].name.clone(),
                ..Draft::default()
            },
            Pick::Port(port) => Draft::from(&self.commits[port.node]),
        };
    }

    fn restore(&mut self, view: &mut View) {
        let target = view
            .field_focus
            .take()
            .filter(|port| port.node < self.commits.len())
            .map(Pick::Port)
            .or_else(|| {
                let name = view.focus.take()?;
                self.lanes
                    .iter()
                    .position(|lane| lane.name == name)
                    .map(Pick::Link)
            });
        if let Some(pick) = target {
            self.select(pick);
            self.reveal = true;
        }
    }
}

impl From<&Commit> for Draft {
    fn from(commit: &Commit) -> Self {
        Self {
            name: commit.id().unwrap_or_default().to_owned(),
            message: commit.data.message.clone(),
            style: commit.style(),
            // Automatic cherry-pick tags aren't authored fields.
            tags: commit
                .data
                .tags
                .iter()
                .take(commit.cmd.tags().count())
                .cloned()
                .collect(),
            parent: 0,
            branch: String::new(),
        }
    }
}
