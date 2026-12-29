//! Attribute markers have a different home in each language: a list of
//! settings, a run of keys before a comment, or a prefix on a field name.
use super::*;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(super) struct Flags {
    pub primary: bool,
    pub foreign: bool,
    pub unique: bool,
    pub required: bool,
    pub increment: bool,
}

impl Flags {
    pub fn read(&mut self, key: &str) {
        match key.to_ascii_lowercase().as_str() {
            "pk" | "primary key" => self.primary = true,
            "fk" => self.foreign = true,
            "uk" | "unique" => self.unique = true,
            "not null" => self.required = true,
            _ => (),
        }
    }
    pub fn badges(self) -> String {
        let keys = [
            (self.primary, "PK"),
            (self.foreign, "FK"),
            (self.unique, "UK"),
        ];
        keys.into_iter()
            .filter(|(set, _)| *set)
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join("/")
    }
    pub fn prefix(self) -> String {
        format!(
            "{}{}",
            if self.primary { "*" } else { "" },
            if self.foreign { "+" } else { "" }
        )
    }
    pub fn db(self) -> Vec<&'static str> {
        [
            (self.primary, "pk"),
            (self.required, "not null"),
            (self.unique, "unique"),
            (self.increment, "increment"),
        ]
        .into_iter()
        .filter(|(set, _)| *set)
        .map(|(_, name)| name)
        .collect()
    }
}

#[derive(Default)]
pub(super) enum Options {
    #[default]
    None,
    Entity(Range<usize>),
    Host(Option<usize>),
    Er {
        keys: Option<Range<usize>>,
        note: Option<Range<usize>>,
    },
    Db(Box<columns::Column>),
}

impl Member {
    pub(super) fn key_edit(&self, flags: Flags) -> Option<Patch> {
        if flags == self.flags {
            return None;
        }
        let at = self.identifier.as_ref()?.end;
        match &self.options {
            Options::Entity(prefix) => Some((prefix.clone(), flags.prefix())),
            Options::Er { keys, .. } => {
                let keys_text = flags.badges().replace("/", ", ");
                match keys {
                    Some(range) if keys_text.is_empty() => Some((at..range.end, String::new())),
                    Some(range) => Some((range.clone(), keys_text)),
                    None => Some((at..at, format!(" {keys_text}"))),
                }
            }
            Options::Db(_) | Options::None | Options::Host(_) => None,
        }
    }
}
