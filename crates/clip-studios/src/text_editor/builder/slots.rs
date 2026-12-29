//! Source-backed layouts with two different placement rules. RackDiag and
//! PacketDiag use explicit addresses. Bytefield is a sequence of drawing calls.
use super::*;
use canvas::{Pick, View};
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};

mod addressed;
mod bytes;
use layout::{Edge, Plan};
mod edit;
mod layout;
mod split;
use split::Partition;
mod panel;
mod paper;
#[cfg(test)]
mod tests;

type Span = Range<usize>;
type Patch = (Span, String);
type Draft = Result<(String, Option<Target>), &'static str>;
type Change<T> = Result<T, &'static str>;
const MAX_CELLS: usize = 4096;
const MAX_COLUMNS: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    track: usize,
    first: usize,
    size: usize,
}

impl Place {
    fn end(self) -> usize {
        self.first + self.size
    }
    fn contains(self, track: usize, at: usize) -> bool {
        self.track == track && (self.first..self.end()).contains(&at)
    }
    fn overlaps(self, other: Self) -> bool {
        self.track == other.track && self.first < other.end() && other.first < self.end()
    }
    fn range(self, format: Format) -> String {
        let (n, m) = if format == Format::Rackdiag {
            (self.first + 1, self.end())
        } else {
            (self.first, self.end() - 1)
        };
        match format {
            Format::Rackdiag if n == m => format!("U{n}"),
            Format::Rackdiag => format!("U{n}–{m}"),
            Format::Bytefield if n == m => format!("{n:02x}"),
            Format::Bytefield => format!("{n:02x}–{m:02x}"),
            _ if n == m => n.to_string(),
            _ => format!("{n}–{m}"),
        }
    }
}

#[derive(Default)]
struct Track {
    owner: usize,
    title: String,
    count: usize,
    count_span: Option<Span>,
    reverse: bool,
    direction: Option<Span>,
}

enum Binding {
    Addressed(addressed::Entry),
    Stream(bytes::Field),
}

struct Item {
    place: Place,
    span: Span,
    label: String,
    fill: String,
    binding: Binding,
}

impl Item {
    fn address(&self, kind: Format) -> String {
        if let Some(field) = self.field() {
            if field.gap {
                return "Gap".into();
            }
            if field.origin > 0 {
                let p = Place {
                    first: self.place.first - field.origin,
                    ..self.place
                };
                return format!("+{}", p.range(kind));
            }
        }
        self.place.range(kind)
    }

    fn field(&self) -> Option<&bytes::Field> {
        if let Binding::Stream(field) = &self.binding {
            Some(field)
        } else {
            None
        }
    }
    fn entry(&self) -> Option<&addressed::Entry> {
        if let Binding::Addressed(entry) = &self.binding {
            Some(entry)
        } else {
            None
        }
    }
    fn gap(&self) -> bool {
        self.field().is_some_and(|f| f.gap)
    }
    fn series(&self) -> bool {
        self.field().is_some_and(|f| f.series)
    }
    fn resizable(&self) -> bool {
        !self.gap() && !self.series()
    }
}

enum Source {
    Blocks(blocks::Document),
    Stream(bytes::Stream),
}

struct Book {
    format: Format,
    tracks: Vec<Track>,
    items: Vec<Item>,
    source: Source,
}

impl Book {
    fn read(f: Format, s: &str) -> Result<Self, String> {
        if s.len() > 256 * 1024 {
            return Err("The layout editor supports up to 256 KiB.".into());
        }
        if f == Format::Bytefield {
            bytes::read(s)
        } else {
            addressed::read(f, s)
        }
    }
    fn rack(&self) -> bool {
        self.format == Format::Rackdiag
    }
    fn stream(&self) -> bool {
        self.format == Format::Bytefield
    }
    fn columns(&self) -> usize {
        if self.rack() { 1 } else { self.tracks[0].count }
    }
    fn limit(&self, track: usize) -> usize {
        if self.rack() {
            self.tracks[track].count
        } else {
            MAX_CELLS
        }
    }
    fn extent(&self, track: usize) -> usize {
        self.items
            .iter()
            .filter(|i| i.place.track == track)
            .map(|i| i.place.end())
            .max()
            .unwrap_or(0)
    }
    fn find(&self, track: usize, at: usize) -> Option<usize> {
        self.items.iter().position(|i| i.place.contains(track, at))
    }
    fn first_free(&self, track: usize, size: usize) -> Option<Place> {
        let mut pos = Place {
            track,
            size,
            first: 0,
        };
        while pos.end() <= self.limit(track) {
            let Some(taken) = self.items.iter().find(|i| i.place.overlaps(pos)) else {
                return Some(pos);
            };
            pos.first = taken.place.end();
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Item(usize, usize),
    New,
    Settings(usize),
}

#[derive(Clone, PartialEq, Default)]
struct Form {
    name: String,
    fill: String,
    place: Place,
    amps: f32,
    kg: f32,
    reversed: bool,
}

struct Slots {
    book: Book,
    selected: Option<Target>,
    form: Form,
    drag: Option<paper::Drag>,
    splitting: Option<Partition>,
    note: Option<&'static str>,
    query: String,
    reveal: bool,
}

pub(super) fn parse(f: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let book = Book::read(f, s)?;
    Ok(Box::new(Slots {
        book,
        selected: None,
        form: Form::default(),
        drag: None,
        splitting: None,
        note: None,
        query: String::new(),
        reveal: false,
    }))
}

impl Slots {
    fn select(&mut self, s: &str, target: Option<Target>) {
        self.cancel();
        self.selected = target;
        self.form = match target {
            Some(Target::Item(i, cell)) => Form::read(s, &self.book, i, cell),
            Some(Target::Settings(track)) => {
                let t = &self.book.tracks[track];
                let reversed = if let Source::Stream(stream) = &self.book.source {
                    stream.headers.is_some()
                } else {
                    t.reverse
                };
                Form {
                    name: t.title.clone(),
                    place: Place {
                        size: t.count,
                        track,
                        first: 0,
                    },
                    reversed,
                    ..Default::default()
                }
            }
            Some(Target::New) => {
                let place = self.book.first_free(0, 1).unwrap_or(Place {
                    size: 1,
                    ..Default::default()
                });
                Form {
                    place,
                    ..Default::default()
                }
            }
            None => Form::default(),
        }
    }
    fn finish(&mut self, view: &mut View, draft: Draft) -> Option<String> {
        match draft {
            Ok((s, next)) => {
                view.focus = match next {
                    Some(Target::Item(i, cell)) => Some(format!("{i}:{cell}")),
                    Some(Target::Settings(i)) => Some(format!("track:{i}")),
                    _ => None,
                };
                Some(s)
            }
            Err(note) => {
                self.note = Some(note);
                None
            }
        }
    }
    fn restore(&mut self, s: &str, view: &mut View) {
        let Some(focus) = view.focus.take() else {
            return;
        };
        let Some((index, cell)) = focus.split_once(':') else {
            return;
        };
        let cell = cell.parse().unwrap_or_default();
        if index == "track" && cell < self.book.tracks.len() {
            self.select(s, Some(Target::Settings(cell)));
        } else if let Ok(i) = index.parse::<usize>()
            && let Some(item) = self.book.items.get(i)
        {
            let last = item.field().map_or(0, |f| f.cells.len() - 1);
            self.select(s, Some(Target::Item(i, cell.min(last))));
        }
    }
}

impl Surface for Slots {
    fn cancel(&mut self) {
        self.splitting = None;
        self.drag = None;
        self.note = None
    }
    fn selected(&self) -> Option<Pick> {
        let key = match self.selected? {
            Target::Item(i, _) => i,
            Target::Settings(k) => self.book.items.len() + k,
            Target::New => usize::MAX,
        };
        Some(Pick::from(key))
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(s, view);
        let draft = self.canvas(ui, s, p, view)?;
        self.finish(view, draft)
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let draft = self.inspector(ui, panel)?;
        self.finish(panel.view, draft)
    }
}
