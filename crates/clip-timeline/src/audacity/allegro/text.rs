//! The explicit rows written by PortSMF's Allegro serializer.

#[derive(Clone, Copy)]
pub(super) enum Time {
    Seconds(f64),
    Beats(f64),
}

#[derive(Default)]
pub(super) struct Row<'a> {
    pub time: Option<Time>,
    pub duration: Option<Time>,
    pub channel: i32,
    pub key: Option<i32>,
    pub pitch: Option<f64>,
    pub velocity: Option<f64>,
    pub attributes: Vec<(&'a str, &'a str)>,
}

impl<'a> Row<'a> {
    pub fn read(line: &'a str) -> Result<Option<Self>, &'static str> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return Ok(None);
        }
        let mut row = Self::default();
        for (index, field) in Fields(line).enumerate() {
            if index >= 128 {
                return Err("too many Allegro fields");
            }
            row.field(field)?;
        }
        if row.time.is_none() {
            return Err("missing timestamp");
        }
        Ok(Some(row))
    }

    fn field(&mut self, field: &'a str) -> Result<(), &'static str> {
        let Some(first) = field.as_bytes().first() else {
            return Ok(());
        };
        if !first.is_ascii() {
            return Err("invalid Allegro field");
        }
        let value = &field[1..];
        match first {
            b'T' => {
                let at = if let Some(beats) = value.strip_prefix('W') {
                    Time::Beats(number(beats)? * 4.0)
                } else {
                    Time::Seconds(number(value)?)
                };
                self.time = Some(at);
            }
            b'U' => self.duration = Some(Time::Seconds(number(value)?)),
            b'Q' => self.duration = Some(Time::Beats(number(value)?)),
            b'V' => self.channel = if value == "-" { -1 } else { integer(value)? },
            b'K' => self.key = Some(integer(value)?),
            b'P' => self.pitch = Some(number(value)?),
            b'L' => self.velocity = Some(number(value)?),
            b'-' => self
                .attributes
                .push(value.split_once(':').ok_or("invalid Allegro attribute")?),
            _ => return Err("unsupported Allegro field"),
        }
        Ok(())
    }
}

pub(super) fn number(text: &str) -> Result<f64, &'static str> {
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or("invalid Allegro number")
}

fn integer(text: &str) -> Result<i32, &'static str> {
    text.parse().map_err(|_| "invalid Allegro integer")
}

/// Token boundaries ignore quoted parameter values and escaped quote characters.
struct Fields<'a>(&'a str);

impl<'a> Iterator for Fields<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let tail = self.0.trim_start();
        if tail.is_empty() {
            return None;
        }
        let mut quote = None;
        let mut escaped = false;
        for (i, byte) in tail.bytes().enumerate() {
            if escaped {
                escaped = false;
            } else if let Some(active) = quote {
                if byte == b'\\' {
                    escaped = true;
                } else if byte == active {
                    quote = None;
                }
            } else if matches!(byte, b'\'' | b'"') {
                quote = Some(byte);
            } else if byte.is_ascii_whitespace() {
                self.0 = &tail[i..];
                return Some(&tail[..i]);
            }
        }
        self.0 = "";
        Some(tail)
    }
}
