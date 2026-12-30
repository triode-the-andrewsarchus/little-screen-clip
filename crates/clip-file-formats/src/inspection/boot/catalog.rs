//! The symbol table is separate from the bounded list of descriptive rows.
//! System.map declares addresses and types but no object sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Section,
    Symbol,
    Module,
    Builtin,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Section, Self::Symbol, Self::Module, Self::Builtin];
    pub fn label(self) -> &'static str {
        match self {
            Self::Section => "Sections",
            Self::Symbol => "Symbols",
            Self::Module => "Bundled modules",
            Self::Builtin => "Built-in drivers",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Item {
    pub name: Box<str>,
    pub group: Group,
    pub code: char,
    pub address: Option<u64>,
    pub size: Option<u64>,
}
impl Item {
    pub fn key(&self) -> (Group, &str) {
        (self.group, &self.name)
    }
}

#[derive(Default)]
pub struct Index {
    pub items: Vec<Item>,
    pub partial: bool,
    pub archive: bool,
    bytes: usize,
}
impl Index {
    pub(in crate::inspection) fn heap_bytes(&self) -> usize {
        size_of::<Self>() + self.items.capacity() * size_of::<Item>() + self.bytes
    }
    pub(super) fn add(
        &mut self,
        group: Group,
        name: &str,
        code: char,
        address: Option<u64>,
        size: Option<u64>,
    ) {
        if self.items.len() >= 524_288 || name.len() > 1024 || self.bytes + name.len() > 24 << 20 {
            self.partial = true;
            return;
        }
        self.bytes += name.len();
        self.items.push(Item {
            group,
            name: name.into(),
            code,
            address,
            size,
        });
    }
    pub(super) fn finish(&mut self) {
        // Pair repeated local names in address order, never silently overwrite them.
        self.items.sort_unstable_by(|a, b| {
            a.key()
                .cmp(&b.key())
                .then_with(|| (a.address, a.code, a.size).cmp(&(b.address, b.code, b.size)))
        });
        self.items
            .dedup_by(|a, b| a.group == Group::Builtin && a.name == b.name);
    }
}
