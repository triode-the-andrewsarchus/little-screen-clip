//! Inspect the extracted HDL interface on the actual Symbolator sheet.
//! The source remains authoritative for every declaration and edit.
use super::*;
use canvas::{Pick, View};
use clip_ui::vectors::svg::Geometry;
use edit::Bundle;
use source::{Declaration, Direction, Page, Port, Section, Width};

mod edit;
mod panel;
mod paper;
mod source;
#[cfg(test)]
mod tests;

type Span = Range<usize>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Pin(usize),
    Section(usize),
    Parameter(usize),
    New,
    NewParameter,
    Bundle,
}

#[derive(Default, Clone, PartialEq, Eq)]
struct Form {
    name: String,
    dir: Direction,
    width: Width,
    section: String,
    after: Option<usize>,
    value: String,
    link: Option<usize>,
    bundle: Bundle,
}

impl Form {
    fn read(s: &str, page: &Page, target: Target) -> Self {
        let mut form = Self::default();
        match target {
            Target::Pin(i) => {
                let pin = &page.ports[i];
                let d = &page.groups[pin.group];
                form.name = pin.name.clone();
                form.dir = d.dir;
                form.width = d.width(s, page.vhdl);
            }
            Target::Section(i) => form.section = s[page.sections[i].title.clone()].into(),
            Target::Parameter(i) => {
                form.name = page.params[i].name.clone();
                if let Some(span) = &page.params[i].value {
                    form.value = s[span.clone()].into();
                }
            }
            Target::NewParameter => {
                form.name = page.fresh("WIDTH");
                form.value = "8".into();
            }
            Target::Bundle => {
                form.name = form.bundle.prefix().into();
                form.section = form.bundle.title().into();
                form.width = Width::Bits(8);
            }
            Target::New => {}
        }
        form
    }
}

#[derive(Default)]
pub(super) struct Ports {
    pages: Vec<Page>,
    current: usize,
    selected: Option<Target>,
    form: Form,
    original: Form,
    focus: bool,
    reveal: bool,
    drag: Option<paper::Drag>,
    note: Option<&'static str>,
    query: String,
}

impl Ports {
    pub fn parse(s: &str) -> Result<Self, String> {
        Ok(Self {
            pages: source::parse(s)?,
            ..Self::default()
        })
    }
    pub fn owns_escape(&self) -> bool {
        self.drag.is_some()
            || self.form != self.original
            || !self.query.is_empty()
            || matches!(
                self.selected,
                Some(Target::New | Target::NewParameter | Target::Bundle)
            )
    }
    pub fn cancel(&mut self) {
        if matches!(
            self.selected,
            Some(Target::New | Target::NewParameter | Target::Bundle)
        ) {
            self.selected = None;
            self.original = Form::default();
        }
        self.form = self.original.clone();
        self.focus = false;
        self.reveal = false;
        self.query.clear();
        self.drag = None;
        self.note = None;
    }
    pub fn choose(&mut self, index: usize) {
        self.current = index.min(self.pages.len() - 1);
        self.selected = None;
        self.original = Form::default();
        self.cancel();
    }
    pub fn selected(&self) -> Option<Pick> {
        let page = self.page();
        let key = match self.selected? {
            Target::Pin(i) => i,
            Target::Section(i) => page.ports.len() + i,
            Target::Parameter(i) => page.ports.len() + page.sections.len() + i,
            Target::New => usize::MAX,
            Target::NewParameter => usize::MAX - 1,
            Target::Bundle => usize::MAX - 2,
        };
        Some(Pick::from(key))
    }
    pub fn current(&self) -> usize {
        self.current
    }
    fn page(&self) -> &Page {
        &self.pages[self.current]
    }
    fn select(&mut self, s: &str, item: Option<Target>) {
        self.note = None;
        self.drag = None;
        self.focus = false;
        self.reveal = false;
        self.query.clear();
        self.selected = item;
        self.form = item
            .map(|v| Form::read(s, self.page(), v))
            .unwrap_or_default();
        self.original = self.form.clone();
    }
    fn jump(&mut self, s: &str, target: Target) {
        self.select(s, Some(target));
        self.reveal = true;
    }
    fn create(&mut self, s: &str, target: Target) {
        let selected = self.selected;
        self.select(s, Some(target));
        match (target, selected) {
            (Target::New, Some(Target::Pin(i))) => {
                self.form.after = Some(self.page().ports[i].group)
            }
            (Target::New, Some(Target::Section(k))) => {
                self.form.after = self.page().groups.iter().rposition(|g| g.section == k)
            }
            (Target::NewParameter, Some(Target::Pin(i))) => {
                let page = self.page();
                let pin = &page.ports[i];
                let d = &page.groups[pin.group];
                if d.editable_width(s, page.vhdl) {
                    let mut stem = pin.name.to_ascii_uppercase();
                    stem.truncate(stem.len().min(80));
                    self.form = Form {
                        name: page.fresh(&format!("{stem}_WIDTH")),
                        value: d.resolved(s, page, None).unwrap_or(8).to_string(),
                        link: Some(i),
                        ..Form::default()
                    };
                }
            }
            _ => {}
        }
        self.original = self.form.clone();
        self.focus = true;
    }
    fn request(&self, view: &mut View, key: &str) {
        view.focus = Some(format!("{}:{key}", self.current));
    }
    fn restore(&mut self, s: &str, view: &mut View) {
        let Some(id) = view.focus.take() else {
            return;
        };
        let Some((index, key)) = id.split_once(':') else {
            return;
        };
        self.choose(index.parse().unwrap_or_default());
        let page = self.page();
        let target = if let Some(i) = key.strip_prefix('#') {
            i.parse()
                .ok()
                .filter(|&n| n < page.sections.len())
                .map(Target::Section)
        } else {
            page.ports
                .iter()
                .position(|p| p.name == key)
                .map(Target::Pin)
                .or_else(|| {
                    page.params
                        .iter()
                        .position(|p| p.name == key)
                        .map(Target::Parameter)
                })
        };
        self.select(s, target);
        self.reveal = true;
    }
    pub fn verify(&self, geometry: Option<&Geometry>) -> Result<(), String> {
        let geo = geometry.ok_or("Missing Symbolator geometry")?;
        for page in &self.pages {
            if !page.matches(geo) {
                return Err(format!(
                    "Symbolator extracted a different set of pins for {}. Check declarations in Source.",
                    page.name
                ));
            }
        }
        Ok(())
    }
}

impl Page {
    fn fresh(&self, stem: &str) -> String {
        if self.valid_name(stem, None) {
            return stem.into();
        }
        (2..=514)
            .map(|n| format!("{stem}_{n}"))
            .find(|k| self.valid_name(k, None))
            .unwrap_or_default()
    }

    fn matches(&self, geo: &Geometry) -> bool {
        let mut expected = self
            .ports
            .iter()
            .map(|pin| &pin.id)
            .chain(self.params.iter().map(|p| &p.id));
        let count = geo
            .groups
            .keys()
            .filter_map(|id| id.strip_prefix(&self.prefix))
            .filter(|key| *key != "page" && !key.contains("-section-"))
            .count();
        count == self.ports.len() + self.params.len()
            && expected.all(|id| geo.groups.contains_key(id))
    }
}
