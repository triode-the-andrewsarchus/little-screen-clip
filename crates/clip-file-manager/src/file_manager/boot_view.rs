//! Browse a name-sorted index or a worker-produced comparison of two indexes.
//! Keep just row numbers in comparisons and paint only the visible range.
use clip_file_formats::inspection::boot::{Group, Index, Item};
use egui::Ui;
use egui_extras::{Column, TableBuilder};
use std::{
    cmp::{Ordering, Reverse},
    ops::Range,
    sync::atomic::AtomicBool,
};

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Change {
    a: u32,
    b: u32,
}

#[derive(Clone, Copy)]
struct Pair<'a> {
    a: Option<&'a Item>,
    b: Option<&'a Item>,
}
impl<'a> Pair<'a> {
    fn item(self) -> &'a Item {
        self.a
            .or(self.b)
            .expect("a comparison row has at least one side")
    }
    fn moved(self) -> bool {
        matches!((self.a,self.b),(Some(a),Some(b)) if a.size==b.size && a.code==b.code && a.address!=b.address)
    }
    fn delta(self) -> Option<i128> {
        let bytes = |item: Option<&Item>| item.map_or(Some(0), |i| i.size).map(i128::from);
        Some(bytes(self.b)? - bytes(self.a)?)
    }
    fn label(self) -> String {
        let change = match (self.a, self.b) {
            (None, _) => "Added",
            (_, None) => "Removed",
            _ if self.moved() => "Moved",
            _ => "Changed",
        };
        self.delta()
            .filter(|&n| n != 0)
            .map_or_else(|| change.into(), |n| format!("{change} {n:+} B"))
    }
}

fn span(index: &Index, group: Group) -> Range<usize> {
    index.items.partition_point(|v| v.group < group)
        ..index.items.partition_point(|v| v.group <= group)
}

#[derive(Default)]
pub(super) struct Changes {
    group: Option<Group>,
    rows: Vec<Change>,
    substantive: usize,
    added: usize,
    removed: usize,
}
impl Changes {
    fn merge(
        group: Group,
        a: &Index,
        b: &Index,
        token: &AtomicBool,
    ) -> Result<Option<Self>, String> {
        let (mut left, mut right) = (span(a, group), span(b, group));
        // An absent symbol table or built-in list gives no evidence of removal.
        if (left.is_empty() || right.is_empty())
            && !(group == Group::Module && a.archive && b.archive)
        {
            return Ok(None);
        }
        let mut set = Self {
            group: Some(group),
            ..Default::default()
        };
        while !left.is_empty() || !right.is_empty() {
            if (left.start + right.start) % 2048 < 2
                && token.load(std::sync::atomic::Ordering::Relaxed)
            {
                return Err("Build comparison cancelled".into());
            }
            let change = next_change(a, b, &mut left, &mut right);
            let pair = change.pair(a, b);
            if pair.a == pair.b {
                continue;
            }
            set.added += usize::from(pair.a.is_none());
            set.removed += usize::from(pair.b.is_none());
            set.substantive += usize::from(!pair.moved());
            set.rows.push(change);
        }
        // Stable sorting keeps equal contributions in name order.
        set.rows.sort_by_key(|c| {
            let p = c.pair(a, b);
            (
                p.moved(),
                Reverse(p.delta().unwrap_or_default().unsigned_abs()),
            )
        });
        Ok(Some(set))
    }
}
fn next_change(a: &Index, b: &Index, left: &mut Range<usize>, right: &mut Range<usize>) -> Change {
    let order = if left.start == left.end {
        Ordering::Greater
    } else if right.start == right.end {
        Ordering::Less
    } else {
        a.items[left.start].name.cmp(&b.items[right.start].name)
    };
    let mut change = Change { a: NONE, b: NONE };
    if order != Ordering::Greater {
        change.a = left.start as u32;
        left.start += 1;
    }
    if order != Ordering::Less {
        change.b = right.start as u32;
        right.start += 1;
    }
    change
}
impl Change {
    fn pair<'a>(self, a: &'a Index, b: &'a Index) -> Pair<'a> {
        Pair {
            a: a.items.get(self.a as usize),
            b: b.items.get(self.b as usize),
        }
    }
}

pub(super) struct Diff {
    groups: Vec<Changes>,
    view: View,
}
impl Diff {
    pub(super) fn new(a: &Index, b: &Index, token: &AtomicBool) -> Result<Option<Self>, String> {
        if a.partial || b.partial {
            return Ok(None);
        }
        let mut groups = Vec::new();
        for group in Group::ALL {
            if let Some(set) = Changes::merge(group, a, b, token)? {
                groups.push(set);
            }
        }
        let Some(first) = groups.first() else {
            return Ok(None);
        };
        let view = View {
            group: first.group,
            moves: first.substantive == 0,
            ..Default::default()
        };
        Ok(Some(Self { groups, view }))
    }
    pub(super) fn show(&mut self, ui: &mut Ui, a: &Index, b: &Index) {
        self.view.show(ui, a, Some((b, &self.groups)));
    }
}

#[derive(Default)]
pub(super) struct View {
    group: Option<Group>,
    moves: bool,
    query: String,
    filtered: Vec<usize>,
}
impl View {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        index: &Index,
        comparison: Option<(&Index, &[Changes])>,
    ) -> bool {
        let old = self.group;
        ui.horizontal_wrapped(|ui| {
            if comparison.is_none() {
                ui.selectable_value(&mut self.group, None, "Overview");
            }
            for group in Group::ALL {
                let count = if let Some((_, sets)) = comparison {
                    let Some(set) = sets.iter().find(|g| g.group == Some(group)) else {
                        continue;
                    };
                    set.rows.len()
                } else {
                    let n = span(index, group).len();
                    if n == 0 {
                        continue;
                    }
                    n
                };
                ui.selectable_value(
                    &mut self.group,
                    Some(group),
                    format!("{}  {count}", group.label()),
                );
            }
            if index.partial {
                ui.weak("Partial index");
            }
        });
        let Some(group) = self.group else {
            return false;
        };
        if self.group != old {
            self.query.clear();
            self.filtered.clear();
        }
        let range = span(index, group);
        if let Some((other, sets)) = comparison
            && let Some(set) = sets.iter().find(|s| s.group == self.group)
        {
            let moved = set.rows.len() - set.substantive;
            if self.group != old {
                self.moves = set.substantive == 0;
            }
            let changed = ui
                .horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} added · {} removed · {} modified",
                        set.added,
                        set.removed,
                        set.substantive - set.added - set.removed
                    ));
                    moved > 0
                        && ui
                            .checkbox(
                                &mut self.moves,
                                format!("Show address-only moves ({moved})"),
                            )
                            .changed()
                })
                .inner;
            let n = if self.moves {
                set.rows.len()
            } else {
                set.substantive
            };
            self.table(ui, group, n, true, changed, |i| {
                set.rows[i].pair(index, other)
            });
        } else {
            self.table(ui, group, range.len(), false, false, |i| Pair {
                a: Some(&index.items[range.start + i]),
                b: None,
            });
        }
        true
    }

    fn search<'a>(
        &mut self,
        ui: &mut Ui,
        group: Group,
        count: usize,
        reset: bool,
        row: impl Fn(usize) -> Pair<'a>,
    ) -> bool {
        let changed = ui
            .horizontal_wrapped(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Filter by name or 0x address")
                        .desired_width(260.),
                );
                ui.weak(match group {
                    Group::Section => {
                        "Declared bytes · A = allocated · includes zero-filled memory"
                    }
                    Group::Module => "Stored module bytes inside CPIO · outer compression excluded",
                    Group::Builtin => "Listed drivers · individual sizes unavailable",
                    Group::Symbol => "Declared sizes only · aliases may overlap · — = unavailable",
                });
                edit.changed()
            })
            .inner
            || reset;
        let query = self.query.trim();
        if changed {
            self.filtered.clear();
            if !query.is_empty() {
                let addr = query
                    .strip_prefix("0x")
                    .and_then(|s| u64::from_str_radix(s, 16).ok());
                self.filtered.extend((0..count).filter(|&i| {
                    let pair = row(i);
                    pair.item().name.contains(query)
                        || addr.is_some()
                            && [pair.a, pair.b]
                                .into_iter()
                                .flatten()
                                .any(|v| v.address == addr)
                }));
            }
        }
        changed
    }

    fn table<'a>(
        &mut self,
        ui: &mut Ui,
        group: Group,
        count: usize,
        diff: bool,
        reset: bool,
        row: impl Fn(usize) -> Pair<'a>,
    ) {
        let changed = self.search(ui, group, count, reset, &row);
        let filtered = !self.query.trim().is_empty();
        let n = if filtered { self.filtered.len() } else { count };
        if n == 0 {
            ui.weak("No matching entries");
            return;
        }
        let table = index_header(ui, group, diff, changed, n);
        table.body(|body| {
            body.rows(21., n, |mut r| {
                let i = r.index();
                let pair = row(if filtered { self.filtered[i] } else { i });
                r.col(|ui| {
                    let name = &*pair.item().name;
                    ui.label(name).on_hover_text(name);
                });
                if diff {
                    r.col(|ui| {
                        ui.monospace(pair.label());
                    });
                }
                if group != Group::Builtin {
                    r.col(|ui| {
                        ui.monospace(describe(pair.a));
                    });
                    if diff {
                        r.col(|ui| {
                            ui.monospace(describe(pair.b));
                        });
                    }
                }
            })
        });
    }
}
fn index_header(
    ui: &mut Ui,
    group: Group,
    diff: bool,
    changed: bool,
    n: usize,
) -> egui_extras::Table<'_> {
    let mut table = TableBuilder::new(ui)
        .id_salt(("boot-index", group as u8, diff))
        .striped(true)
        .resizable(true)
        .column(Column::remainder().at_least(110.).clip(true));
    if diff {
        table = table.column(Column::initial(175.).clip(true));
    }
    if group != Group::Builtin {
        for _ in 0..if diff { 2 } else { 1 } {
            table = table.column(
                Column::initial(if group == Group::Module { 120. } else { 270. }).clip(true),
            );
        }
    }
    if changed {
        table = table.scroll_to_row(0, Some(egui::Align::TOP));
    }
    table.header(22., |mut header| {
        header.col(|ui| {
            ui.strong(format!("Name · {n}"));
        });
        if diff {
            header.col(|ui| {
                ui.strong("Change");
            });
        }
        if group != Group::Builtin {
            let title = if group == Group::Module {
                "Size"
            } else {
                "Type · Address · Size"
            };
            for prefix in if diff {
                &["A · ", "B · "][..]
            } else {
                &[""][..]
            } {
                header.col(|ui| {
                    ui.strong(format!("{prefix}{title}"));
                });
            }
        }
    })
}
fn describe(item: Option<&Item>) -> String {
    let Some(i) = item else { return "—".into() };
    let size = i.size.map_or_else(|| "—".into(), |s| format!("{s} B"));
    if i.group == Group::Module {
        return size;
    }
    let addr = i
        .address
        .map_or_else(|| "—".into(), |v| format!("0x{v:016X}"));
    format!("{}  {addr}  {size}", i.code)
}

#[cfg(test)]
mod tests {
    use super::*;
    static TOKEN: AtomicBool = AtomicBool::new(false);

    fn symbols(data: &[(&str, u64, u64)]) -> Index {
        let mut index = Index::default();
        index.items = data
            .iter()
            .map(|&(name, address, size)| Item {
                name: name.into(),
                address: Some(address),
                size: Some(size),
                group: Group::Symbol,
                code: 'T',
            })
            .collect();
        index
    }

    #[test]
    fn build_delta_keeps_repeat_names_and_separates_relocations() {
        let a = symbols(&[("f", 0, 128), ("f", 256, 32), ("old", 512, 16)]);
        let b = symbols(&[("f", 0, 64), ("f", 128, 32), ("new", 300, 8)]);
        let diff = Diff::new(&a, &b, &TOKEN).unwrap().unwrap();
        let changes = &diff.groups[0];
        assert_eq!(
            (changes.added, changes.removed, changes.substantive),
            (1, 1, 3)
        );
        let labels: Vec<_> = changes
            .rows
            .iter()
            .map(|r| r.pair(&a, &b).label())
            .collect();
        assert_eq!(
            labels,
            ["Changed -64 B", "Removed -16 B", "Added +8 B", "Moved"]
        );
    }
    #[test]
    fn missing_tables_and_partial_indexes_do_not_imply_removals() {
        let mut a = symbols(&[("f", 0, 128)]);
        let mut b = Index::default();
        assert!(Diff::new(&a, &b, &TOKEN).unwrap().is_none());
        a.archive = true;
        a.items[0].group = Group::Module;
        b.archive = true;
        let delta = Diff::new(&a, &b, &TOKEN).unwrap().unwrap();
        assert_eq!(delta.groups[0].removed, 1);
        b.partial = true;
        assert!(Diff::new(&a, &b, &TOKEN).unwrap().is_none());
    }
}
