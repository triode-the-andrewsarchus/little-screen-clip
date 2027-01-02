//! Sparse, typed cells. Only populated fields are retained, independent of
//! the number of formats. Format once off-thread, compare borrowed keys on sort.
use super::{Category, Field};
use chrono::{DateTime, Utc};

#[derive(Clone, Debug, Default)]
pub(super) struct Summary {
    pub family: Option<Category>,
    cells: Vec<Cell>,
}

#[derive(Clone, Debug)]
struct Cell {
    field: Field,
    key: Value,
    display: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Value {
    Text(String),
    // Keep numbered editions ahead of unnumbered specials when ascending.
    Numbered(i64, Natural),
    Natural(Natural),
    Number(u64),
    Signed(i64),
    Dimensions(Vec<usize>),
    Channels([i64; 3]),
}

/// Use filename ordering for numeric runs in versions and episode identifiers,
/// including components too large for a machine integer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Natural(Box<str>);

impl Ord for Natural {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        super::sorting::natural_cmp(&self.0, &other.0)
    }
}
impl PartialOrd for Natural {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

// Signed millionths cover sub-second exposures, coordinates and fractional issues.
fn millionths(value: f64) -> Option<i64> {
    let scaled = value * 1e6;
    (scaled.is_finite() && scaled.abs() < i64::MAX as f64).then(|| scaled.round() as i64)
}

// An issue can be 2, 2A, 2.25 or "Annual 2". Parse the decimal prefix
// once, then use natural ordering within each issue and for named specials.
fn edition(label: &str) -> Value {
    let text = label.strip_prefix('#').unwrap_or(label).trim_start();
    let digits = |ch: char| ch.is_ascii_digit();
    let mut suffix = text
        .strip_prefix(['+', '-'])
        .unwrap_or(text)
        .trim_start_matches(digits);
    if let Some(fraction) = suffix.strip_prefix('.') {
        suffix = fraction.trim_start_matches(digits);
    }
    let prefix = &text[..text.len() - suffix.len()];
    match prefix.parse().ok().and_then(millionths) {
        Some(index) => Value::Numbered(index, Natural(suffix.trim_start().into())),
        None => Value::Natural(Natural(label.into())),
    }
}

impl Summary {
    pub fn group(family: Category) -> Self {
        Self {
            family: Some(family),
            ..Self::default()
        }
    }

    pub fn value(&self, field: Field) -> Option<&Value> {
        self.cells.iter().find(|c| c.field == field).map(|c| &c.key)
    }

    pub fn count(&self, field: Field) -> Option<u64> {
        match self.value(field) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    pub fn cell(&self, field: Field) -> &str {
        self.cells
            .iter()
            .find(|c| c.field == field)
            .map_or("", |c| c.display.as_str())
    }

    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.cells.iter().map(|c| c.field)
    }

    fn put(&mut self, field: Field, key: Value, display: String) {
        let cell = Cell {
            field,
            key,
            display,
        };
        if let Some(old) = self.cells.iter_mut().find(|c| c.field == field) {
            *old = cell;
        } else {
            self.cells.push(cell);
        }
    }

    pub fn text(&mut self, field: Field, text: impl AsRef<str>) {
        let text: String = text
            .as_ref()
            .trim()
            .chars()
            .take(512)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if !text.is_empty() {
            let key = text.to_lowercase();
            let value = match field {
                Field::Version
                | Field::PackVersion
                | Field::MinEngine
                | Field::EngineVersion
                | Field::BuildNumber
                | Field::MinimumOs
                | Field::HardwareVersion
                | Field::Episode => Value::Natural(Natural(key.into_boxed_str())),
                Field::SeriesIndex | Field::Issue | Field::ComicVolume => edition(&key),
                _ => Value::Text(key),
            };
            self.put(field, value, text);
        }
    }

    pub fn integer(&mut self, field: Field, value: i64) {
        self.put(field, Value::Signed(value), value.to_string());
    }

    pub fn number(&mut self, field: Field, value: impl TryInto<u64>) {
        let Ok(value) = value.try_into() else { return };
        let display = match field {
            Field::Duration if value < 1000 => format!("{value} ms"),
            Field::Duration => format!("{}:{:02}", value / 60_000, value / 1000 % 60),
            Field::Pixels if value < 10_000 => format!("{value} px"),
            Field::Pixels => format!("{:.2} MP", value as f64 / 1_000_000.0),
            Field::Rate => format!("{value} Hz"),
            _ => value.to_string(),
        };
        self.amount(field, value, display);
    }

    pub fn amount(&mut self, field: Field, value: u64, display: String) {
        self.put(field, Value::Number(value), display);
    }

    pub fn bytes(&mut self, field: Field, value: u64) {
        self.amount(
            field,
            value,
            little_clip_core::file_inventory::format_size(value),
        )
    }

    pub fn shape(&mut self, shape: &[usize]) {
        let text = if shape.is_empty() {
            "Scalar".into()
        } else {
            shape
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" × ")
        };
        self.put(Field::Shape, Value::Dimensions(shape.to_vec()), text);
    }

    pub fn array_shape(&mut self, shape: &[usize]) {
        self.shape(shape);
        self.number(Field::Rank, shape.len());
        if let Some(n) = shape.iter().copied().try_fold(1usize, usize::checked_mul) {
            self.number(Field::Elements, n);
        }
    }

    pub fn channels(&mut self, field: Field, rgb: [f32; 3]) {
        let [r, g, b] = rgb;
        let display = if r == g && g == b {
            r.to_string()
        } else {
            format!("{r} {g} {b}")
        };
        let key = rgb.map(|v| (f64::from(v) * 1e6).round() as i64);
        self.put(field, Value::Channels(key), display)
    }

    pub fn flag(&mut self, field: Field, yes: bool) {
        self.amount(field, u64::from(yes), if yes { "Yes" } else { "No" }.into());
    }

    pub fn aspect(&mut self, field: Field, width: u32, height: u32) {
        self.fraction(field, width.into(), height.into());
    }

    pub fn fraction(&mut self, field: Field, width: u64, height: u64) {
        if width == 0 || height == 0 {
            return;
        }
        let (mut a, mut b) = (width, height);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        self.measurement(
            field,
            width as f64 / height as f64,
            format!("{}:{}", width / a, height / a),
        );
    }

    pub fn pitch_range(&mut self, (min, max): (u8, u8)) {
        use little_clip_core::midi::midi_note_name;
        self.amount(
            Field::PitchRange,
            (max - min).into(),
            format!("{}–{}", midi_note_name(min), midi_note_name(max)),
        );
    }

    pub fn dimensions(&mut self, width: impl TryInto<u64>, height: impl TryInto<u64>) {
        if let (Ok(width), Ok(height)) = (width.try_into(), height.try_into())
            && width > 0
            && height > 0
        {
            self.number(Field::Width, width);
            self.number(Field::Height, height);
            if let Some(area) = width.checked_mul(height) {
                self.number(Field::Pixels, area);
                self.amount(Field::Resolution, area, format!("{width} × {height}"));
            }
            self.fraction(Field::Aspect, width, height);
            self.text(
                Field::Orientation,
                match width.cmp(&height) {
                    std::cmp::Ordering::Greater => "Landscape",
                    std::cmp::Ordering::Less => "Portrait",
                    std::cmp::Ordering::Equal => "Square",
                },
            );
        }
    }

    pub fn measurement(&mut self, field: Field, value: f64, display: String) {
        if let Some(scaled) = millionths(value) {
            self.put(field, Value::Signed(scaled), display);
        }
    }

    pub fn event(&mut self, field: Field, moment: &clip_file_formats::calendar::Moment) {
        // Keep the wall clock and timezone the calendar supplied. A floating
        // event has no defensible UTC instant.
        self.put(field, Value::Signed(moment.tick), moment.label.clone());
    }

    pub fn words(&mut self, count: usize) {
        self.number(Field::Words, count);
        let mins = count.div_ceil(220);
        self.amount(Field::Reading, count as u64, format!("≈{mins} min"));
    }

    pub fn recorded(&mut self, field: Field, time: &str) {
        if let Ok(value) = DateTime::parse_from_rfc3339(time) {
            self.timestamp(field, value.to_utc());
        } else if let Ok(local) =
            chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%.f")
        {
            self.put(
                field,
                Value::Signed(local.and_utc().timestamp_micros()),
                local.to_string(),
            );
        } else if let Ok(date) = chrono::NaiveDate::parse_from_str(time, "%Y-%m-%d") {
            self.put(
                field,
                Value::Signed(
                    date.and_time(chrono::NaiveTime::MIN)
                        .and_utc()
                        .timestamp_micros(),
                ),
                time.to_owned(),
            );
        }
    }

    pub fn timestamp(&mut self, field: Field, time: DateTime<Utc>) {
        self.put(
            field,
            Value::Signed(time.timestamp_micros()),
            time.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        );
    }

    pub fn range(&mut self, [start, end]: [DateTime<Utc>; 2]) {
        self.timestamp(Field::TrackStart, start);
        self.timestamp(Field::TrackEnd, end);
        self.number(Field::Duration, (end - start).num_milliseconds());
    }
}
