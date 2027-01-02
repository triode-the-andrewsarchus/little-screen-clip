//! Java and Bedrock use different byte orders. Keep large array tags borrowed,
//! charge every list element before allocating, and bound both depth and width.
use super::*;
use flate2::read::{GzDecoder, ZlibDecoder};

const KINDS: [&str; 13] = [
    "End",
    "Byte",
    "Short",
    "Int",
    "Long",
    "Float",
    "Double",
    "Byte array",
    "String",
    "List",
    "Compound",
    "Int array",
    "Long array",
];

pub(super) struct Tag<'a> {
    pub name: String,
    kind: u8,
    data: Data<'a>,
}

enum Data<'a> {
    Integer(i64),
    Float(f64),
    Text(String),
    Array(&'a [u8], bool),
    Children(Vec<Tag<'a>>),
}

impl<'a> Tag<'a> {
    pub fn children(&self) -> &[Self] {
        match &self.data {
            Data::Children(children) => children,
            _ => &[],
        }
    }
    pub fn get(&self, name: &str) -> Option<&Self> {
        self.children().iter().find(|tag| tag.name == name)
    }
    pub fn field(&self, name: &str) -> Result<&Self, String> {
        self.get(name)
            .ok_or_else(|| format!("Missing NBT field {name}"))
    }
    fn integer(&self) -> Option<i64> {
        match self.data {
            Data::Integer(n) => Some(n),
            _ => None,
        }
    }
    pub fn number(&self) -> Result<i32, String> {
        i32::try_from(self.integer().ok_or("Expected integer NBT field")?)
            .map_err(|e| e.to_string())
    }
    pub fn array(&self, kind: u8) -> Result<&'a [u8], String> {
        match self.data {
            Data::Array(bytes, _) if self.kind == kind => Ok(bytes),
            _ => Err(format!("Expected {}", KINDS[kind as usize])),
        }
    }
    pub fn text(&self) -> Option<&str> {
        match &self.data {
            Data::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn value(&self) -> String {
        match &self.data {
            Data::Integer(n) => n.to_string(),
            Data::Float(f) => f.to_string(),
            Data::Text(s) => s.to_owned(),
            Data::Array(bytes, little) => {
                let width = match self.kind {
                    7 => 1,
                    11 => 4,
                    _ => 8,
                };
                let count = bytes.len() / width;
                let mut values: Vec<_> = bytes
                    .chunks_exact(width)
                    .take(32)
                    .map(|b| {
                        let sign = if *little { b[width - 1] } else { b[0] };
                        let mut buf = [if sign >= 128 { 255 } else { 0 }; 8];
                        if *little {
                            buf[..width].copy_from_slice(b);
                            i64::from_le_bytes(buf)
                        } else {
                            buf[8 - width..].copy_from_slice(b);
                            i64::from_be_bytes(buf)
                        }
                        .to_string()
                    })
                    .collect();
                if count > values.len() {
                    values.push("…".into());
                }
                format!("{count} [{}]", values.join(", "))
            }
            Data::Children(tags) => format!("{} entries", tags.len()),
        }
    }
}

struct Parser<'a, 'c> {
    input: &'a [u8],
    little: bool,
    remaining: usize,
    cancel: &'c AtomicBool,
}
impl<'a> Parser<'a, '_> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (bytes, rest) = self.input.split_at_checked(n).ok_or("Truncated NBT")?;
        self.input = rest;
        Ok(bytes)
    }
    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn scalar<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut bytes: [u8; N] = self.take(N)?.try_into().unwrap();
        if self.little {
            bytes.reverse();
        }
        Ok(bytes)
    }
    fn length(&mut self) -> Result<usize, String> {
        usize::try_from(i32::from_be_bytes(self.scalar()?))
            .map_err(|_| "Negative NBT array length".into())
    }
    fn string(&mut self) -> Result<String, String> {
        let n = u16::from_be_bytes(self.scalar()?) as usize;
        let bytes = self.take(n)?;
        cesu8::from_java_cesu8(bytes)
            .map(|s| s.into_owned())
            .map_err(|_| "Invalid NBT string".into())
    }
    fn parse(&mut self, kind: u8, name: String, depth: usize) -> Result<Tag<'a>, String> {
        if depth > 64 || self.remaining == 0 {
            return Err("NBT exceeds depth or item limit".into());
        }
        self.remaining -= 1;
        if self.remaining.is_multiple_of(1024) {
            check(self.cancel)?;
        }
        let data = self.payload(kind, depth)?;
        Ok(Tag { name, kind, data })
    }

    fn payload(&mut self, kind: u8, depth: usize) -> Result<Data<'a>, String> {
        Ok(match kind {
            1 => Data::Integer(self.byte()? as i8 as i64),
            2 => Data::Integer(i16::from_be_bytes(self.scalar()?) as i64),
            3 => Data::Integer(i32::from_be_bytes(self.scalar()?) as i64),
            4 => Data::Integer(i64::from_be_bytes(self.scalar()?)),
            5 => Data::Float(f32::from_be_bytes(self.scalar()?) as f64),
            6 => Data::Float(f64::from_be_bytes(self.scalar()?)),
            7 | 11 | 12 => {
                let width = match kind {
                    7 => 1,
                    11 => 4,
                    _ => 8,
                };
                let n = self
                    .length()?
                    .checked_mul(width)
                    .ok_or("NBT array too large")?;
                Data::Array(self.take(n)?, self.little)
            }
            8 => Data::Text(self.string()?),
            9 => self.list(depth)?,
            10 => self.compound(depth)?,
            _ => return Err(format!("Invalid NBT tag {kind}")),
        })
    }
    fn list(&mut self, depth: usize) -> Result<Data<'a>, String> {
        let kind = self.byte()?;
        let n = self.length()?;
        if n > self.remaining || n > self.input.len() {
            return Err("Invalid or oversized NBT list".into());
        }
        let mut tags = Vec::new();
        for i in 0..n {
            tags.push(self.parse(kind, format!("[{i}]"), depth + 1)?);
        }
        Ok(Data::Children(tags))
    }
    fn compound(&mut self, depth: usize) -> Result<Data<'a>, String> {
        let mut tags = Vec::new();
        loop {
            let kind = self.byte()?;
            if kind == 0 {
                break;
            }
            let name = self.string()?;
            tags.push(self.parse(kind, name, depth + 1)?);
        }
        Ok(Data::Children(tags))
    }
}

pub(super) fn decode(input: &[u8], limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut reader: Box<dyn Read + '_> = match input {
        [0x1f, 0x8b, ..] => Box::new(GzDecoder::new(input)),
        [first, second, ..]
            if first & 15 == 8
                && first >> 4 <= 7
                && u16::from_be_bytes([*first, *second]).is_multiple_of(31) =>
        {
            Box::new(ZlibDecoder::new(input))
        }
        _ => Box::new(input),
    };
    let mut result = Vec::new();
    let mut buf = [0; 16384];
    loop {
        check(cancel)?;
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(result);
        }
        if result.len() + n > limit {
            return Err("NBT expansion exceeds preview limit".into());
        }
        result.extend_from_slice(&buf[..n]);
    }
}

pub(super) fn parse<'a>(input: &'a [u8], cancel: &AtomicBool) -> Result<Tag<'a>, String> {
    check(cancel)?;
    let header = input.get(..8).is_some_and(|bytes| {
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize == input.len() - 8
            && bytes[1..4] == [0; 3]
    });
    let parse = |input: &'a [u8], little| {
        let mut parser = Parser {
            input,
            little,
            remaining: 262_144,
            cancel,
        };
        let kind = parser.byte()?;
        let name = parser.string()?;
        let root = parser.parse(kind, name, 0)?;
        if !parser.input.is_empty() {
            return Err("Trailing NBT data".to_string());
        }
        Ok(root)
    };
    if header && let Ok(root) = parse(&input[8..], true) {
        return Ok(root);
    }
    parse(input, false).or_else(|error| parse(input, true).map_err(|_| error))
}

fn seed(data: &Tag<'_>) -> Option<i64> {
    data.get("WorldGenSettings")
        .and_then(|s| s.get("seed"))
        .or_else(|| data.get("RandomSeed"))?
        .integer()
}

fn mode_name(mode: i32) -> &'static str {
    match mode {
        0 => "Survival",
        1 => "Creative",
        2 => "Adventure",
        3 | 6 => "Spectator",
        5 => "Default",
        _ => "Other",
    }
}

pub(super) fn settings(level: &Tag<'_>, out: &mut super::super::levels::Minecraft) {
    out.seed = seed(level);
    if let Some(mode) = level
        .get("GameType")
        .and_then(Tag::integer)
        .and_then(|n| i32::try_from(n).ok())
    {
        let name = mode_name(mode);
        out.mode = if name == "Other" {
            format!("Mode {mode}")
        } else {
            name.into()
        };
    }
    if let Some(dims) = level
        .get("WorldGenSettings")
        .and_then(|g| g.get("dimensions"))
    {
        let mut names = dims
            .children()
            .iter()
            .map(|dim| dim.name.trim_start_matches("minecraft:"))
            .take(32)
            .collect::<Vec<_>>();
        names.sort_unstable();
        out.dimensions = names.join(", ");
        if let Some(generator) = dims
            .get("minecraft:overworld")
            .and_then(|d| d.get("generator"))
        {
            out.generator = generator
                .get("settings")
                .and_then(Tag::text)
                .or_else(|| generator.get("type")?.text())
                .unwrap_or_default()
                .trim_start_matches("minecraft:")
                .into();
        }
    }
    if out.generator.is_empty() {
        out.generator = level
            .get("generatorName")
            .and_then(Tag::text)
            .unwrap_or_default()
            .into();
    }
    if out.generator.is_empty()
        && let Some(kind) = level.get("Generator").and_then(Tag::integer)
    {
        out.generator = match kind {
            0 => "Old",
            1 => "Infinite",
            2 => "Flat",
            5 => "Void",
            _ => return,
        }
        .into();
    }
}

pub(super) fn metadata(root: &Tag<'_>) -> String {
    let data = root.get("Data").unwrap_or(root);
    let mut parts = Vec::new();
    if let Some(name) = data.get("LevelName").and_then(Tag::text) {
        parts.push(name.chars().take(96).collect());
    }
    if let Some(mode) = data.get("GameType").and_then(|t| t.number().ok()) {
        let title = mode_name(mode);
        parts.push(format!("{title} ({mode})"));
    }
    if let Some(n) = seed(data) {
        parts.push(format!("seed {n}"));
    }
    if let [Some(x), Some(y), Some(z)] =
        ["SpawnX", "SpawnY", "SpawnZ"].map(|name| data.get(name)?.number().ok())
    {
        parts.push(format!("spawn {x}, {y}, {z}"));
    }
    parts.join(" · ")
}

pub(super) fn tree(root: &Tag<'_>, cancel: &AtomicBool) -> Result<Report, String> {
    let mut report = Report::new("Minecraft · NBT");
    let mut graph = super::super::graph::Graph {
        sheets: vec!["Tags".into()],
        ..Default::default()
    };
    let mut pending = vec![(root, None, 0usize)];
    while let Some((tag, parent, depth)) = pending.pop() {
        check(cancel)?;
        let i = graph.nodes.len();
        let name = if tag.name.is_empty() {
            "Root"
        } else {
            &tag.name
        };
        let value = tag.value();
        let kind = KINDS[tag.kind as usize];
        if !report.row(
            name,
            format!("{kind} · {}", value.chars().take(128).collect::<String>()),
            format!("{name} ({kind})\n{value}"),
        ) {
            break;
        }
        graph.nodes.push(super::super::graph::Node {
            ports: [0, 0],
            size: None,
            scene: None,
            target: None,
            sheet: 0,
            parent,
            pos: [depth as f32 * 190., i as f32 * 42.],
        });
        if let Some(p) = parent {
            graph.edges.push((p, i));
        }
        pending.extend(
            tag.children()
                .iter()
                .rev()
                .map(|child| (child, Some(i), depth + 1)),
        );
    }
    report.summary = format!("{} tags", report.rows.len());
    let level = metadata(root);
    if !level.is_empty() {
        report.summary += &format!(" · {level}");
    }
    report.visual = Visual::Graph(Box::new(graph));
    Ok(report)
}
