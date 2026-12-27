//! Inspect the extracted HDL interface on the actual Symbolator sheet.
//! The source remains authoritative for every declaration and edit.
use super::*;
use canvas::{Pick, View};
use clip_ui::vectors::svg::Geometry;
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
}

#[derive(Default, Clone)]
struct Form {
    name: String,
    dir: Direction,
    width: Width,
    section: String,
    after: Option<usize>,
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
                if let Some(span) = &page.params[i].value {
                    form.name = s[span.clone()].into();
                }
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
    pub fn cancel(&mut self) {
        self.drag = None;
        self.note = None;
    }
    pub fn choose(&mut self, index: usize) {
        self.current = index.min(self.pages.len() - 1);
        self.selected = None;
        self.form = Form::default();
        self.query.clear();
        self.cancel();
    }
    pub fn selected(&self) -> Option<Pick> {
        let page = self.page();
        let key = match self.selected? {
            Target::Pin(i) => i,
            Target::Section(i) => page.ports.len() + i,
            Target::Parameter(i) => page.ports.len() + page.sections.len() + i,
            Target::New => usize::MAX,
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
        self.cancel();
        self.selected = item;
        self.form = item
            .map(|v| Form::read(s, self.page(), v))
            .unwrap_or_default();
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
