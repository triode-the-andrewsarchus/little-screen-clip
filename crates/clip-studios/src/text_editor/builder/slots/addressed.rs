//! Read the same BlockDiag tokens as graph, sequence and network views.
use super::*;
use blocks::Document;
mod patch;

pub(super) struct Entry {
    pub index: usize,
    pub position: Span,
    pub automatic: bool,
    pub name: Span,
    pub height: Option<Span>,
    pub amps: Option<Span>,
    pub kg: Option<Span>,
}

fn positive(s: &str, limit: usize) -> Change<usize> {
    s.parse::<usize>()
        .ok()
        .filter(|&n| n > 0 && n <= limit)
        .ok_or("Check the range or dimension in Source.")
}

fn section(s: &str, doc: &Document, owner: usize, rack: bool) -> Change<Track> {
    let read = |key| doc.property(s, owner, key).map(|r| blocks::content(s, r));
    let mut count_span = read(if rack { "rackheight" } else { "colwidth" });
    let mut direction = read("scale_direction");
    let mut reverse = direction.as_ref().is_some_and(|r| {
        matches!(
            s[r.clone()].to_ascii_lowercase().as_str(),
            "rtl" | "right_to_left"
        )
    });
    if rack {
        reverse = false;
        for entry in doc.entries.iter().filter(|e| e.owner == owner) {
            let token = &s[entry.span.clone()];
            if entry.term(s, 0) == Some("ascending") {
                reverse = true;
                direction = Some(entry.removable(s));
            } else if entry.terms.len() == 1 && token.ends_with('U') {
                count_span = Some(entry.span.start..entry.span.end - 1);
            }
        }
    }
    let default = if rack { 42 } else { 16 };
    let count = count_span
        .as_ref()
        .map_or(Ok(default), |r| positive(&s[r.clone()], MAX_COLUMNS))?;
    Ok(Track {
        owner,
        count,
        count_span,
        reverse,
        direction,
        title: read("description")
            .map(|r| s[r].to_owned())
            .unwrap_or_default(),
    })
}

fn number(t: &str) -> Change<usize> {
    t.trim()
        .parse()
        .ok()
        .filter(|&n| n < MAX_CELLS)
        .ok_or("Use a start address from 0 to 4095.")
}

fn address(s: &str, row: &blocks::Entry, rack: bool, next: usize) -> Change<(Entry, Place)> {
    let first = row.terms.first().ok_or("Missing range.")?;
    let automatic = matches!(&s[first.clone()], "*" | "-");
    let label = if automatic {
        1
    } else {
        row.terms
            .iter()
            .position(|r| &s[r.clone()] == ":")
            .ok_or("Use an explicit position or an automatic entry.")?
            + 1
    };
    let start = row.terms.get(label).ok_or("Missing field name.")?.start;
    let name = start..row.terms.last().unwrap().end;
    let position = first.start..row.terms[label.saturating_sub(2)].end;
    let raw = &s[position.clone()];
    let (first, size) = if automatic {
        (next, 1)
    } else if rack {
        (positive(raw, MAX_COLUMNS)? - 1, 1)
    } else if let Some((a, b)) = raw.split_once('-') {
        let lo = number(a)?;
        let hi = number(b)?;
        (
            lo,
            (hi + 1)
                .checked_sub(lo)
                .ok_or("The end bit precedes the start.")?,
        )
    } else {
        (number(raw)?, 1)
    };
    Ok((
        Entry {
            index: 0,
            position,
            automatic,
            name,
            height: None,
            amps: None,
            kg: None,
        },
        Place {
            track: 0,
            first,
            size,
        },
    ))
}

fn suffix(s: &str, token: &Span, suffix: &str) -> Option<Span> {
    let value = s[token.clone()].strip_suffix(suffix)?;
    value
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
        .map(|_| token.start..token.end - suffix.len())
}

impl Entry {
    fn attributes(
        &mut self,
        s: &str,
        row: &blocks::Entry,
        rack: bool,
        place: &mut Place,
    ) -> Change<()> {
        if rack {
            for (i, token) in row.options.iter().enumerate() {
                if i != 0 && &s[row.options[i - 1].clone()] != "," {
                    continue;
                }
                if let Some(span) = suffix(s, token, "U") {
                    self.height = Some(span)
                } else if let Some(span) = suffix(s, token, "A") {
                    self.amps = Some(span)
                } else if let Some(span) = suffix(s, token, "kg") {
                    self.kg = Some(span)
                }
            }
        }
        if let Some(span) = row.option(s, if rack { "height" } else { "len" }) {
            if self.height.is_some() {
                return Err("Use one height per device.");
            }
            self.height = Some(blocks::content(s, span));
        }
        if let Some(r) = &self.height {
            place.size = positive(&s[r.clone()], MAX_CELLS)?;
        }
        Ok(())
    }
    pub fn metric(s: &str, span: &Option<Span>) -> f32 {
        span.as_ref()
            .and_then(|r| s[r.clone()].parse().ok())
            .unwrap_or(0.)
    }
}

fn skip(s: &str, e: &blocks::Entry) -> bool {
    e.assignment(s).is_some() || e.terms.len() == 1 || e.term(s, 0) == Some("plugin")
}

fn entries(
    s: &str,
    doc: &Document,
    track: &Track,
    k: usize,
    rack: bool,
    items: &mut Vec<Item>,
) -> Change<()> {
    let mut next = 0;
    for (index, row) in doc
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.owner == track.owner)
    {
        if skip(s, row) {
            continue;
        }
        let (mut entry, mut place) = address(s, row, rack, next)?;
        place.track = k;
        entry.index = index;
        entry.attributes(s, row, rack, &mut place)?;
        let cap = if rack { track.count } else { MAX_CELLS };
        if place.size == 0 || place.end() > cap || items.len() >= 512 {
            return Err("Check capacity and keep up to 512 fields.");
        }
        if items.iter().any(|i| place.overlaps(i.place)) {
            return Err("Use Source for overlapping fields or side-by-side equipment.");
        }
        let label = blocks::value(s, entry.name.clone()).to_owned();
        let fill = row
            .option(s, "color")
            .map(|r| blocks::value(s, r).into())
            .unwrap_or_default();
        next = place.end();
        items.push(Item {
            place,
            span: row.span.clone(),
            label,
            fill,
            binding: Binding::Addressed(entry),
        });
    }
    Ok(())
}

pub(super) fn read(format: Format, s: &str) -> Result<Book, String> {
    let doc = Document::read(s)?;
    let rack = format == Format::Rackdiag;
    let mut tracks = vec![];
    let mut items = vec![];
    let start =
        if doc.sections.len() > 1 && !doc.entries.iter().any(|e| e.owner == 0 && !skip(s, e)) {
            1
        } else {
            0
        };
    for (owner, group) in doc.sections.iter().enumerate().skip(start) {
        if owner != 0 && (!rack || group.parent != 0 || group.heading.term(s, 0) != Some("rack")) {
            return Err("Keep one packet or a flat list of racks in the layout editor.".into());
        }
        if tracks.len() >= 16 {
            return Err("Edit up to sixteen racks at once.".into());
        }
        let track = section(s, &doc, owner, rack)?;
        entries(s, &doc, &track, tracks.len(), rack, &mut items)?;
        tracks.push(track);
    }
    if tracks.is_empty() {
        return Err("Start with a rack or packet block.".into());
    }
    Ok(Book {
        format,
        tracks,
        items,
        source: Source::Blocks(doc),
    })
}
