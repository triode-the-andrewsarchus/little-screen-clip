//! A table is generated once as typed cells. The preview and all exporters
//! consume the same rows. Field IDs, never labels or positions, own RNG streams.
mod source;
mod writer;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Csv,
    Tsv,
    Json,
    Sql,
}
impl Format {
    pub const ALL: [Self; 4] = [Self::Csv, Self::Tsv, Self::Json, Self::Sql];
    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Json => "JSON",
            Self::Sql => "SQL",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TimeFormat {
    Iso,
    Sql,
    Date,
    Time,
    Unix,
    Millis,
    Micros,
    Nanos,
}
impl TimeFormat {
    pub const ALL: [Self; 8] = [
        Self::Iso,
        Self::Sql,
        Self::Date,
        Self::Time,
        Self::Unix,
        Self::Millis,
        Self::Micros,
        Self::Nanos,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Iso => "ISO 8601",
            Self::Sql => "SQL UTC",
            Self::Date => "Date",
            Self::Time => "Time",
            Self::Unix => "Unix s",
            Self::Millis => "Unix ms",
            Self::Micros => "Unix µs",
            Self::Nanos => "Unix ns",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    PrimaryKey {
        first: i64,
        step: i64,
    },
    Integer {
        min: i64,
        max: i64,
    },
    Decimal {
        min: f64,
        max: f64,
        precision: u8,
    },
    Boolean {
        true_pct: u8,
    },
    Uuid,
    FullName,
    FirstName,
    LastName,
    Email {
        domain: String,
    },
    Username,
    Phone,
    Company,
    Street,
    City,
    State,
    Zip,
    Country,
    Address,
    Choice(String),
    Constant(String),
    RandomString {
        length: usize,
    },
    Pattern(String),
    Url,
    Ipv4,
    Ipv6,
    Mac,
    HexColor,
    Timestamp {
        start: String,
        end: String,
        format: TimeFormat,
    },
}
impl Kind {
    pub fn catalog() -> Vec<Self> {
        use Kind::*;
        vec![
            PrimaryKey { first: 1, step: 1 },
            Integer { min: 0, max: 100 },
            Decimal {
                min: 0.,
                max: 100.,
                precision: 2,
            },
            Boolean { true_pct: 50 },
            Uuid,
            FullName,
            FirstName,
            LastName,
            Email {
                domain: "example.org".into(),
            },
            Username,
            Phone,
            Company,
            Street,
            City,
            State,
            Zip,
            Country,
            Address,
            Choice("pending, active, closed".into()),
            Constant("Example".into()),
            RandomString { length: 12 },
            Pattern("SKU-AA-####".into()),
            Url,
            Ipv4,
            Ipv6,
            Mac,
            HexColor,
            Timestamp {
                start: "2025-01-01".into(),
                end: "2025-12-31".into(),
                format: TimeFormat::Iso,
            },
        ]
    }
    pub fn same_type(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
    pub fn group(&self) -> &'static str {
        use Kind::*;
        match self {
            PrimaryKey { .. } | Integer { .. } | Decimal { .. } | Boolean { .. } | Uuid => {
                "Numbers & keys"
            }
            FullName | FirstName | LastName | Email { .. } | Username | Phone | Company => {
                "Names & contact"
            }
            Street | City | State | Zip | Country | Address => "Locations",
            Choice(_) | Constant(_) | RandomString { .. } | Pattern(_) => "Text & choices",
            Url | Ipv4 | Ipv6 | Mac | HexColor => "Internet",
            Timestamp { .. } => "Dates & time",
        }
    }
    pub fn label(&self) -> &'static str {
        self.description().0
    }
    pub fn default_name(&self) -> &'static str {
        self.description().1
    }
    fn description(&self) -> (&'static str, &'static str) {
        use Kind::*;
        match self {
            PrimaryKey { .. } => ("Primary key", "id"),
            Integer { .. } => ("Integer", "number"),
            Decimal { .. } => ("Decimal", "price"),
            Boolean { .. } => ("Boolean", "active"),
            Uuid => ("UUID v4", "uuid"),
            FullName => ("Full name", "name"),
            FirstName => ("First name", "first_name"),
            LastName => ("Last name", "last_name"),
            Email { .. } => ("Email", "email"),
            Username => ("Username", "username"),
            Phone => ("Phone", "phone"),
            Company => ("Company", "company"),
            Street => ("Street", "street"),
            City => ("City", "city"),
            State => ("State / region", "state"),
            Zip => ("Postal code", "postal_code"),
            Country => ("Country", "country"),
            Address => ("Full address", "address"),
            Choice(_) => ("Choice", "status"),
            Constant(_) => ("Constant", "value"),
            RandomString { .. } => ("Random string", "token"),
            Pattern(_) => ("Pattern", "code"),
            Url => ("URL", "url"),
            Ipv4 => ("IPv4", "ipv4"),
            Ipv6 => ("IPv6", "ipv6"),
            Mac => ("MAC address", "mac"),
            HexColor => ("Hex color", "color"),
            Timestamp { .. } => ("Timestamp", "created_at"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Field {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    pub null_pct: u8,
}
impl Field {
    pub fn new(id: u64, name: impl Into<String>, kind: Kind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            null_pct: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Schema {
    pub rows: usize,
    pub seed: u64,
    pub format: Format,
    pub table: String,
    pub fields: Vec<Field>,
}
impl Default for Schema {
    fn default() -> Self {
        Self {
            rows: 20,
            seed: 42,
            format: Format::Csv,
            table: "people".into(),
            fields: vec![
                Field::new(1, "id", Kind::PrimaryKey { first: 1, step: 1 }),
                Field::new(2, "name", Kind::FullName),
                Field::new(
                    3,
                    "email",
                    Kind::Email {
                        domain: "example.org".into(),
                    },
                ),
                Field::new(4, "score", Kind::Integer { min: 0, max: 100 }),
            ],
        }
    }
}
#[derive(Debug)]
pub(super) struct Output {
    pub text: String,
    pub names: Vec<String>,
    pub rows: Vec<csv::StringRecord>,
}
enum Cell {
    Literal(String),
    Text(String),
    Null,
}
impl Cell {
    fn display<'a>(&'a self, null: &'a str) -> &'a str {
        match self {
            Self::Literal(v) | Self::Text(v) => v,
            Self::Null => null,
        }
    }
}
pub(super) fn generate(schema: Schema, cancel: &AtomicBool) -> Result<Output, String> {
    let mut fields = source::prepare(&schema)?;
    let names = schema
        .fields
        .iter()
        .map(|f| f.name.clone())
        .collect::<Vec<_>>();
    let mut rows = Vec::with_capacity(schema.rows);
    let mut writer = writer::Writer::new(schema.format, &schema.table, &names)?;
    let mut profiles = source::stream(schema.seed, 0, 0);
    let mut cells = Vec::with_capacity(fields.len());
    for index in 0..schema.rows {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let profile = source::Profile::new(&mut profiles);
        cells.clear();
        cells.extend(fields.iter_mut().map(|field| field.sample(index, &profile)));
        writer.push(index == 0, &cells)?;
        rows.push(cells.iter().map(|cell| cell.display("NULL")).collect());
    }
    Ok(Output {
        text: writer.finish()?,
        names,
        rows,
    })
}

#[cfg(test)]
mod tests;
