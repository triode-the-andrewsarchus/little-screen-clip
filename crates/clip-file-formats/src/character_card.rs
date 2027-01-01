//! Bounded, read-only character cards. A text chunk alone does not turn an
//! ordinary portrait into a card. Prompts and asset links remain inert text.
mod container;
pub use container::png_text_field;

use serde_json::Value;
use std::{
    io::{Read, Seek},
    sync::atomic::AtomicBool,
};

/// Compact fields retained alongside a cached image thumbnail.
pub struct Summary {
    pub name: String,
    pub creator: String,
    pub version: String,
    pub spec: &'static str,
    pub tags: Vec<String>,
    pub description: String,
    pub greetings: usize,
    pub lore: usize,
}

impl Summary {
    pub fn buffer_bytes(&self) -> usize {
        self.name.capacity()
            + self.creator.capacity()
            + self.version.capacity()
            + self.description.capacity()
            + self.tags.capacity() * size_of::<String>()
            + self.tags.iter().map(String::capacity).sum::<usize>()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Profile,
    Dialogue,
    Prompts,
    Lore,
}

pub struct Field {
    pub section: Section,
    pub title: String,
    pub body: String,
}

/// Only the viewer retains the source. App-specific fields can be inspected
/// there without executing templates or loading any associated assets.
pub struct Document {
    pub summary: Summary,
    pub fields: Vec<Field>,
    pub source: String,
}

struct Parsed {
    source: String,
    value: Value,
    spec: &'static str,
}

impl Parsed {
    fn parse(source: String) -> Option<Self> {
        let value: Value = serde_json::from_str(&source).ok()?;
        let (spec, data) = match value.get("spec") {
            Some(id) if id == "chara_card_v3" => ("CCv3", value.get("data")?),
            Some(id) if id == "chara_card_v2" => ("CCv2", value.get("data")?),
            None if value.get("first_mes")?.is_string()
                && value.get("description")?.is_string() =>
            {
                ("V1", &value)
            }
            _ => return None,
        };
        if string(data, "name").trim().is_empty()
            || ![
                "description",
                "first_mes",
                "personality",
                "scenario",
                "mes_example",
            ]
            .iter()
            .any(|key| data.get(key).is_some_and(Value::is_string))
        {
            return None;
        }
        Some(Self {
            source,
            value,
            spec,
        })
    }
    fn data(&self) -> &Value {
        if self.spec == "V1" {
            &self.value
        } else {
            &self.value["data"]
        }
    }
    fn summary(&self) -> Summary {
        let data = self.data();
        let description = ["description", "personality", "scenario", "creator_notes"]
            .iter()
            .map(|key| string(data, key))
            .find(|s| !s.trim().is_empty())
            .unwrap_or("");
        let greetings =
            usize::from(!string(data, "first_mes").trim().is_empty()) + greetings(data).count();
        Summary {
            name: single_line(string(data, "name"), 96),
            creator: single_line(string(data, "creator"), 72),
            version: single_line(string(data, "character_version"), 32),
            spec: self.spec,
            tags: array(data, "tags")
                .iter()
                .filter_map(Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .take(12)
                .map(|s| single_line(s, 36))
                .collect(),
            description: single_line(description, 320),
            greetings,
            lore: array(&data["character_book"], "entries").len(),
        }
    }
}

fn string<'a>(obj: &'a Value, key: &str) -> &'a str {
    obj.get(key).and_then(Value::as_str).unwrap_or("")
}

fn array<'a>(obj: &'a Value, key: &str) -> &'a [Value] {
    obj.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn single_line(s: &str, max: usize) -> String {
    let compact = s
        .trim()
        .chars()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    compact.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn greetings(data: &Value) -> impl Iterator<Item = (&'static str, &str)> {
    [
        ("alternate_greetings", "Alternate greeting"),
        ("group_only_greetings", "Group greeting"),
    ]
    .into_iter()
    .flat_map(move |(key, label)| {
        array(data, key)
            .iter()
            .filter_map(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(move |text| (label, text))
    })
}

fn details(data: &Value) -> Vec<Field> {
    use Section::*;
    let mut fields = Vec::new();
    for (section, key, title) in [
        (Profile, "nickname", "Nickname"),
        (Profile, "description", "Description"),
        (Profile, "personality", "Personality"),
        (Profile, "scenario", "Scenario"),
        (Profile, "creator_notes", "Creator notes"),
        (Dialogue, "first_mes", "First message"),
        (Dialogue, "mes_example", "Example dialogue"),
        (Prompts, "system_prompt", "System prompt"),
        (
            Prompts,
            "post_history_instructions",
            "Post-history instructions",
        ),
    ] {
        let body = string(data, key);
        if !body.trim().is_empty() {
            fields.push(Field {
                section,
                title: title.into(),
                body: body.into(),
            });
        }
    }
    if let Some(notes) = data
        .get("creator_notes_multilingual")
        .and_then(Value::as_object)
    {
        for (language, note) in notes.iter().take(24) {
            if let Some(body) = note.as_str() {
                fields.push(Field {
                    section: Profile,
                    title: format!("Creator notes · {}", single_line(language, 24)),
                    body: body.into(),
                });
            }
        }
    }
    for (i, (label, text)) in greetings(data).take(128).enumerate() {
        fields.push(Field {
            section: Dialogue,
            title: format!("{label} {}", i + 1),
            body: text.into(),
        });
    }
    for (i, entry) in array(&data["character_book"], "entries")
        .iter()
        .take(256)
        .enumerate()
    {
        let name = [string(entry, "name"), string(entry, "comment")]
            .into_iter()
            .find(|s| !s.trim().is_empty());
        let title = name
            .map(|s| single_line(s, 128))
            .unwrap_or_else(|| format!("Entry {}", i + 1));
        let keys = array(entry, "keys")
            .iter()
            .filter_map(Value::as_str)
            .take(32)
            .collect::<Vec<_>>()
            .join(", ");
        let body = string(entry, "content");
        let body = if keys.is_empty() {
            body.to_owned()
        } else {
            format!("Keys · {keys}\n\n{body}")
        };
        fields.push(Field {
            section: Lore,
            title,
            body,
        });
    }
    fields
}

/// One pass over image metadata for both Files and Canvas. A recognized
/// character card takes priority even when the PNG also embeds its workflow.
#[derive(Default)]
pub struct ImageMetadata {
    pub card: Option<Summary>,
    pub workflow: Option<std::sync::Arc<crate::workflow::Graph>>,
}

impl ImageMetadata {
    pub fn read(input: &mut (impl Read + Seek), cancelled: &AtomicBool) -> Self {
        let mut graph = None;
        let card = container::scan(input, cancelled, Some(&mut graph)).map(|c| c.summary());
        let workflow = if card.is_none() && !cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            graph.map(std::sync::Arc::new)
        } else {
            None
        };
        Self { card, workflow }
    }
}

pub fn summary(input: &mut (impl Read + Seek), cancelled: &AtomicBool) -> Option<Summary> {
    Some(container::read(input, cancelled)?.summary())
}

pub fn document(input: &mut (impl Read + Seek), cancelled: &AtomicBool) -> Option<Document> {
    document_with_workflow(input, cancelled, &mut None)
}

/// Collect optional ComfyUI metadata during the same bounded PNG scan.
pub fn document_with_workflow(
    input: &mut (impl Read + Seek),
    cancelled: &AtomicBool,
    workflow: &mut Option<crate::workflow::Graph>,
) -> Option<Document> {
    let card = container::scan(input, cancelled, Some(workflow))?;
    *workflow = None;
    Some(Document {
        summary: card.summary(),
        fields: details(card.data()),
        source: card.source,
    })
}

#[cfg(test)]
mod tests;
