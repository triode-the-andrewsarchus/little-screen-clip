//! Compile field constraints once and retain an independent random stream per
//! column. The null stream is separate so it never shifts subsequent values.
use super::{Cell, Field, Kind, Schema, TimeFormat};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{
    collections::HashSet,
    net::{Ipv4Addr, Ipv6Addr},
};

pub(super) struct Column<'a> {
    source: Source<'a>,
    rng: StdRng,
    nulls: StdRng,
    null_pct: u8,
}
enum Source<'a> {
    Key(i64, i64),
    Integer(i64, i64),
    Decimal(Decimal),
    Bool(u8),
    Text(&'a str),
    Choice(Vec<&'a str>),
    Pattern(&'a str),
    Token(usize),
    Timestamp(Times),
    Profile(&'a Kind),
    Network(&'a Kind),
    Uuid,
}
pub(super) fn stream(seed: u64, id: u64, channel: u8) -> StdRng {
    let mut bytes = [0u8; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    bytes[8..16].copy_from_slice(&id.to_le_bytes());
    bytes[16] = channel;
    StdRng::from_seed(bytes)
}
fn identifier(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.len() > 128 || name.contains(char::is_control) {
        return Err("Use a nonempty name up to 128 bytes without control characters".into());
    }
    Ok(())
}
pub(super) fn prepare(schema: &Schema) -> Result<Vec<Column<'_>>, String> {
    if !(1..=5000).contains(&schema.rows) {
        return Err("Choose between 1 and 5,000 rows".into());
    }
    if !(1..=64).contains(&schema.fields.len()) {
        return Err("Use between 1 and 64 fields".into());
    }
    if schema.format == super::Format::Sql {
        identifier(&schema.table).map_err(|e| format!("Table · {e}"))?;
    }
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    schema
        .fields
        .iter()
        .enumerate()
        .map(|(i, field)| {
            identifier(&field.name).map_err(|e| format!("Field {} · {e}", i + 1))?;
            if !names.insert(field.name.to_lowercase()) {
                return Err(format!("Repeated field name “{}”", field.name));
            }
            if !ids.insert(field.id) {
                return Err(format!("Duplicate field ID for “{}”", field.name));
            }
            Column::new(field, schema).map_err(|e| format!("{} · {e}", field.name))
        })
        .collect()
}
impl<'a> Column<'a> {
    fn new(field: &'a Field, schema: &Schema) -> Result<Self, String> {
        if field.null_pct > 100 {
            return Err("Null probability must be 0–100%".into());
        }
        let source = Source::prepare(field, schema.rows)?;
        Ok(Self {
            source,
            rng: stream(schema.seed, field.id, 1),
            nulls: stream(schema.seed, field.id, 2),
            null_pct: field.null_pct,
        })
    }
    pub(super) fn sample(&mut self, index: usize, profile: &Profile) -> Cell {
        if self.null_pct == 100 {
            return Cell::Null;
        }
        let value = self.source.sample(&mut self.rng, index, profile);
        if self.null_pct > 0 && self.nulls.random_range(0..100) < self.null_pct {
            Cell::Null
        } else {
            value
        }
    }
}
fn text(s: &str) -> Result<&str, String> {
    if s.len() > 4096 || s.contains('\0') {
        Err("Use at most 4,096 bytes and no NUL characters".into())
    } else {
        Ok(s)
    }
}
fn domain_ok(domain: &str) -> bool {
    domain.len() <= 220
        && domain.contains('.')
        && domain.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
impl<'a> Source<'a> {
    fn sequence(first: i64, step: i64, rows: usize, null_pct: u8) -> Result<Self, String> {
        if null_pct != 0 {
            return Err("A primary key cannot be null".into());
        }
        if step == 0 {
            return Err("A primary key needs a nonzero step".into());
        }
        i64::try_from(key(first, step, rows - 1))
            .map_err(|_| "The last key exceeds a signed 64-bit integer")?;
        Ok(Self::Key(first, step))
    }
    fn prepare(field: &'a Field, rows: usize) -> Result<Self, String> {
        use Kind::*;
        Ok(match &field.kind {
            PrimaryKey { first, step } => Self::sequence(*first, *step, rows, field.null_pct)?,
            Integer { min, max } if min > max => return Err("Minimum exceeds maximum".into()),
            Integer { min, max } => Self::Integer(*min, *max),
            Decimal {
                min,
                max,
                precision,
            } => Self::Decimal(self::Decimal::new(*min, *max, *precision)?),
            Boolean { true_pct } if *true_pct > 100 => {
                return Err("True probability must be 0–100%".into());
            }
            Boolean { true_pct } => Self::Bool(*true_pct),
            Uuid => Self::Uuid,
            Choice(s) => {
                let values = text(s)?
                    .split([',', '\n'])
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>();
                if values.is_empty() {
                    return Err("Enter choices separated by commas or new lines".into());
                }
                Self::Choice(values)
            }
            Constant(s) => Self::Text(text(s)?),
            Pattern(s) => {
                let s = text(s)?;
                if s.is_empty() || s.chars().rev().take_while(|&c| c == '\\').count() % 2 != 0 {
                    return Err(
                        "Enter a pattern. Escape a final backslash with another backslash.".into(),
                    );
                }
                Self::Pattern(s)
            }
            RandomString { length } if !(1..=1024).contains(length) => {
                return Err("Use 1–1,024 characters".into());
            }
            RandomString { length } => Self::Token(*length),
            Timestamp { start, end, format } => Self::Timestamp(Times::new(start, end, *format)?),
            Email { domain } if !domain_ok(domain) => {
                return Err("Enter an email domain such as example.org".into());
            }
            Ipv4 | Ipv6 | Mac | HexColor => Self::Network(&field.kind),
            _ => Self::Profile(&field.kind),
        })
    }
    fn sample(&self, rng: &mut StdRng, index: usize, profile: &Profile) -> Cell {
        use Cell::{Literal, Text};
        match self {
            Self::Key(first, step) => Literal(key(*first, *step, index).to_string()),
            Self::Integer(min, max) => Literal(rng.random_range(*min..=*max).to_string()),
            Self::Decimal(d) => Literal(d.sample(rng)),
            Self::Bool(p) => Literal((rng.random_range(0..100) < *p).to_string()),
            Self::Uuid => Text(
                uuid::Builder::from_random_bytes(rng.random())
                    .into_uuid()
                    .to_string(),
            ),
            Self::Text(s) => Text((*s).to_owned()),
            Self::Choice(choices) => Text(choose(rng, choices).to_string()),
            Self::Pattern(pattern) => Text(expand(rng, pattern)),
            Self::Token(n) => Text((0..*n).map(|_| choose(rng, ALNUM) as char).collect()),
            Self::Timestamp(times) => times.sample(rng),
            Self::Profile(kind) => Text(profile.value(kind, index)),
            Self::Network(kind) => Text(network(rng, kind)),
        }
    }
}
fn key(first: i64, step: i64, index: usize) -> i128 {
    i128::from(first) + i128::from(step) * index as i128
}
const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
fn choose<T: Copy>(rng: &mut StdRng, values: &[T]) -> T {
    values[rng.random_range(0..values.len())]
}
fn expand(rng: &mut StdRng, pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '#' => rng.random_range(b'0'..=b'9') as char,
            'A' => rng.random_range(b'A'..=b'Z') as char,
            'a' => rng.random_range(b'a'..=b'z') as char,
            '*' => choose(rng, ALNUM) as char,
            '\\' => chars.next().unwrap_or('\\'),
            other => other,
        });
    }
    out
}
struct Decimal {
    low: i64,
    high: i64,
    scale: u64,
    width: usize,
}
impl Decimal {
    fn new(min: f64, max: f64, precision: u8) -> Result<Self, String> {
        if precision > 8 {
            return Err("Use 0–8 decimal places".into());
        }
        if min > max {
            return Err("Minimum exceeds maximum".into());
        }
        let scale = 10u64.pow(precision.into());
        let bound = |n: f64, lower: bool| -> Result<i64, String> {
            let value = n * scale as f64;
            if !value.is_finite() || value.abs() > 9_007_199_254_740_991. {
                return Err("Reduce the magnitude or precision of the range".into());
            }
            // Keep legal bounds like 0.29 inclusive despite binary representation.
            let nearest = value.round();
            let integer = if nearest / scale as f64 == n {
                nearest
            } else if lower {
                value.ceil()
            } else {
                value.floor()
            };
            Ok(integer as i64)
        };
        let (low, high) = (bound(min, true)?, bound(max, false)?);
        if low > high {
            return Err("No value fits this range at the chosen precision".into());
        }
        Ok(Self {
            low,
            high,
            scale,
            width: precision.into(),
        })
    }
    fn sample(&self, rng: &mut StdRng) -> String {
        let n = rng.random_range(self.low..=self.high);
        if self.width == 0 {
            return n.to_string();
        }
        let sign = if n < 0 { "-" } else { "" };
        let n = n.unsigned_abs();
        format!(
            "{sign}{}.{:0width$}",
            n / self.scale,
            n % self.scale,
            width = self.width
        )
    }
}
struct Times {
    low: i64,
    high: i64,
    format: TimeFormat,
}
fn boundary(s: &str, end: bool, scale: i64) -> Result<i64, String> {
    let s = s.trim();
    let (seconds, whole_day) = match s.len() {
        10 => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|date| (date.and_utc().timestamp(), true)),
        19 => NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
            .ok()
            .map(|time| (time.and_utc().timestamp(), false)),
        _ => None,
    }
    .ok_or("Use YYYY-MM-DD or YYYY-MM-DD HH:MM:SS in UTC")?;
    let value = i128::from(seconds) * i128::from(scale)
        + if end && whole_day {
            86_400 * i128::from(scale) - 1
        } else {
            0
        };
    i64::try_from(value).map_err(|_| "Date is outside this Unix timestamp range".into())
}
impl Times {
    fn new(start: &str, end: &str, format: TimeFormat) -> Result<Self, String> {
        let scale = match format {
            TimeFormat::Millis => 1000,
            TimeFormat::Micros => 1_000_000,
            TimeFormat::Nanos => 1_000_000_000,
            _ => 1,
        };
        let low = boundary(start, false, scale)?;
        let high = boundary(end, true, scale)?;
        if low > high {
            return Err("Start must come before or equal the end".into());
        }
        Ok(Self { low, high, format })
    }
    fn sample(&self, rng: &mut StdRng) -> Cell {
        let n = rng.random_range(self.low..=self.high);
        let pattern = match self.format {
            TimeFormat::Date => "%Y-%m-%d",
            TimeFormat::Time => "%H:%M:%S",
            TimeFormat::Iso => "%Y-%m-%dT%H:%M:%SZ",
            TimeFormat::Sql => "%Y-%m-%d %H:%M:%S",
            _ => return Cell::Literal(n.to_string()),
        };
        // Both endpoints were parsed by chrono before sampling.
        let t = DateTime::<Utc>::from_timestamp(n, 0).expect("validated timestamp");
        Cell::Text(t.format(pattern).to_string())
    }
}
fn network(rng: &mut StdRng, kind: &Kind) -> String {
    match kind {
        Kind::Ipv4 => {
            let [a, b, c] = choose(rng, &[[192, 0, 2], [198, 51, 100], [203, 0, 113]]);
            Ipv4Addr::new(a, b, c, rng.random_range(1..=254)).to_string()
        }
        Kind::Ipv6 => Ipv6Addr::new(
            0x2001,
            0xdb8,
            rng.random(),
            rng.random(),
            rng.random(),
            rng.random(),
            rng.random(),
            rng.random(),
        )
        .to_string(),
        Kind::Mac => {
            let mut bytes = rng.random::<[u8; 6]>();
            bytes[0] = (bytes[0] & 0xfc) | 2;
            bytes.map(|b| format!("{b:02X}")).join(":")
        }
        Kind::HexColor => format!("#{:06X}", rng.random_range(0u32..=0xffffff)),
        _ => unreachable!("network field checked during preparation"),
    }
}

// Nothing here depends on the presence or order of selected columns.
pub(super) struct Profile {
    first: &'static str,
    last: &'static str,
    place: (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ),
    street: &'static str,
    house: u16,
    phone: u8,
    business: &'static str,
    industry: &'static str,
}
impl Profile {
    pub(super) fn new(rng: &mut StdRng) -> Self {
        Self {
            first: choose(
                rng,
                &[
                    "Avery", "Tess", "Bea", "Jin", "Kai", "Noah", "Dara", "Ravi", "Leah", "Mira",
                    "Ali", "Owen", "Zoe", "Elena", "Mina", "Nico", "Iris", "Amal", "Jae", "Maya",
                    "Ari", "Eva", "Casey", "Sam", "Jo", "Quinn", "Alex", "Theo", "Noor", "Remy",
                    "Chris", "Ada",
                ],
            ),
            last: choose(
                rng,
                &[
                    "Rivera", "Martin", "Park", "Singh", "Chen", "Anders", "Garcia", "Stein",
                    "Khan", "Sato", "Davis", "Cole", "Hill", "Hughes", "Dawson", "Shah", "Patel",
                    "Diaz", "Novak", "Wu", "Vega", "Kim", "Silva", "Nguyen", "Jones", "Lewis",
                    "Olsen", "Reed", "Ali", "Connor", "Chan", "Okafor",
                ],
            ),
            // Keep area code, region and postal code consistent. Fictional
            // subscriber numbers use 555-0100 through 555-0199.
            place: choose(
                rng,
                &[
                    ("Boston", "MA", "02108", "US", "617"),
                    ("Chicago", "IL", "60601", "US", "312"),
                    ("Denver", "CO", "80202", "US", "303"),
                    ("Seattle", "WA", "98101", "US", "206"),
                    ("Atlanta", "GA", "30303", "US", "404"),
                    ("Austin", "TX", "78701", "US", "512"),
                    ("Madison", "WI", "53703", "US", "608"),
                    ("San Diego", "CA", "92101", "US", "619"),
                    ("Toronto", "ON", "M5V 2T6", "CA", "416"),
                    ("Vancouver", "BC", "V6B 1A1", "CA", "604"),
                    ("Ottawa", "ON", "K1P 1J1", "CA", "613"),
                    ("Calgary", "AB", "T2P 1J9", "CA", "403"),
                ],
            ),
            street: choose(
                rng,
                &[
                    "Willow Lane",
                    "Clover Way",
                    "Cedar Street",
                    "Maple Avenue",
                    "Orchard Terrace",
                    "Spruce Court",
                    "Hawthorn Drive",
                    "Aspen Place",
                    "Juniper Circle",
                    "Walnut Road",
                ],
            ),
            house: rng.random_range(1..=9999),
            phone: rng.random_range(0..=99),
            business: choose(
                rng,
                &[
                    "Harbor",
                    "Westfield",
                    "Ridgeline",
                    "Starlake",
                    "Clearwater",
                    "Ironwood",
                    "Green Hill",
                    "Oak & Pine",
                ],
            ),
            industry: choose(
                rng,
                &[
                    "Studio",
                    "Logistics",
                    "Design",
                    "Engineering",
                    "Systems",
                    "Books",
                    "Works",
                    "Supply",
                ],
            ),
        }
    }
    fn value(&self, kind: &Kind, index: usize) -> String {
        let (city, state, zip, country, area) = self.place;
        let username =
            || format!("{}.{}.{}", self.first, self.last, index + 1).to_ascii_lowercase();
        match kind {
            Kind::FirstName => self.first.into(),
            Kind::LastName => self.last.into(),
            Kind::FullName => format!("{} {}", self.first, self.last),
            Kind::Username => username(),
            Kind::Email { domain } => format!("{}@{domain}", username()),
            Kind::Phone => format!("+1 {area} 555 01{:02}", self.phone),
            Kind::Company => format!("{} {}", self.business, self.industry),
            Kind::Street => format!("{} {}", self.house, self.street),
            Kind::City => city.into(),
            Kind::State => state.into(),
            Kind::Zip => zip.into(),
            Kind::Country => country.into(),
            Kind::Address => format!(
                "{} {}, {city}, {state} {zip}, {country}",
                self.house, self.street
            ),
            Kind::Url => format!("https://example.org/users/{}", username()),
            _ => unreachable!("profile field checked during preparation"),
        }
    }
}
