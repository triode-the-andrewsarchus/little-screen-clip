//! Independent glyph specimens. See scripts/build_glyph_index.py for the wire format.
use std::io::Read;

pub const SIDE: usize = 32;
pub const START: char = '\u{ffe9}';
pub type Shape = [u64; 4];

pub struct Glyph {
    pub ch: char,
    pub category: &'static str,
    pub name: String,
    keywords: &'static str,
    pub script: String,
    pub block: String,
    pixels: [u8; 256],
    pub shape: Shape,
    solid: Shape,
}

pub const CATEGORIES: [&str; 6] = [
    "All",
    "Letters",
    "Marks",
    "Numbers",
    "Punctuation",
    "Symbols",
];

fn category(code: &str) -> &'static str {
    let i = "LMNPS".find(code.chars().next().unwrap()).unwrap();
    CATEGORIES[i + 1]
}

impl Glyph {
    pub fn alpha(&self) -> impl Iterator<Item = u8> + '_ {
        self.pixels
            .iter()
            .flat_map(|b| [6, 4, 2, 0].map(|n| ((b >> n) & 3) * 85))
    }

    fn parse(line: &str, pixels: [u8; 256]) -> Self {
        // The atlas is embedded at compile time and validated by the full-catalog test.
        let mut fields = line.split('\t');
        let mut glyph = Self {
            ch: fields.next().unwrap().chars().next().unwrap(),
            category: category(fields.next().unwrap()),
            script: fields.next().unwrap().into(),
            block: fields.next().unwrap().into(),
            name: fields.next().unwrap().into(),
            keywords: "",
            pixels,
            shape: [0; 4],
            solid: [0; 4],
        };
        let mut coverage = [0u16; 256];
        for (i, a) in glyph.alpha().enumerate() {
            coverage[i / 64 * 16 + i % 32 / 2] += u16::from(a);
        }
        let threshold = 240.min(*coverage.iter().max().unwrap()).max(1);
        for (i, a) in coverage.iter().enumerate() {
            // Preserve solid strokes as a second layer. Dense fine lines can
            // otherwise look identical to a filled shape at this scale.
            if *a >= 8 * 85 {
                glyph.solid[i / 64] |= 1 << (i % 64);
            }
            if *a >= threshold {
                glyph.shape[i / 64] |= 1 << (i % 64);
            }
        }
        glyph
    }
}

pub fn load() -> Vec<Glyph> {
    let compressed = include_bytes!("../../assets/glyphs/atlas.zst");
    let mut data = Vec::new();
    zstd::Decoder::new(&compressed[..])
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    let mut bytes = data.as_slice();
    let mut glyphs = Vec::with_capacity(75000);
    while !bytes.is_empty() {
        let newline = bytes.iter().position(|&b| b == b'\n').unwrap();
        let line = std::str::from_utf8(&bytes[..newline]).unwrap();
        let (pixels, rest) = bytes[newline + 1..].split_first_chunk().unwrap();
        glyphs.push(Glyph::parse(line, *pixels));
        bytes = rest;
    }
    // The available fonts can cover a different subset of CLDR on each rebuild.
    for row in include_str!("../../assets/glyphs/keywords.tsv").lines() {
        let (symbol, words) = row.split_once('\t').unwrap();
        let ch = symbol.parse::<char>().unwrap();
        if let Ok(i) = glyphs.binary_search_by_key(&ch, |glyph| glyph.ch) {
            glyphs[i].keywords = words;
        }
    }
    glyphs
}

#[derive(Clone, PartialEq)]
pub enum Query {
    Text(String),
    Block(String),
    Similar(char),
    Sketch(Shape),
}

fn code(text: &str) -> Option<char> {
    let hex = text
        .strip_prefix("U+")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('#'))
        .or_else(|| {
            (text.len() >= 4 && text.contains(|c: char| c.is_ascii_digit())).then_some(text)
        })?;
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

// Sørensen–Dice overlap compensates for the varying ink density of different scripts.
fn score(a: Shape, b: Shape) -> u32 {
    let mut ink = 0;
    let mut shared = 0;
    for (x, y) in a.into_iter().zip(b) {
        shared += (x & y).count_ones();
        ink += x.count_ones() + y.count_ones();
    }
    shared * 65536 / ink.max(1)
}

pub(super) fn similarity(a: &Glyph, b: &Glyph) -> u32 {
    let outline = score(a.shape, b.shape);
    if a.solid == [0; 4] || b.solid == [0; 4] {
        return outline;
    }
    (outline + score(a.solid, b.solid)) / 2
}

enum Reference<'a> {
    Glyph(&'a Glyph),
    Sketch(Shape),
}

pub fn search(glyphs: &[Glyph], query: &Query, filter: &'static str) -> Vec<usize> {
    let candidates = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| filter == "All" || g.category == filter);
    let reference = match query {
        Query::Text(text) => {
            let text = text.trim();
            let upper = text.to_uppercase();
            let exact = if text.chars().count() == 1 {
                text.chars().next()
            } else {
                code(&upper)
            };
            let words: Vec<_> = upper.split_whitespace().collect();
            return candidates
                .filter(|(_, g)| {
                    if let Some(ch) = exact {
                        return g.ch == ch;
                    }
                    words.iter().all(|word| {
                        g.name.contains(word)
                            || g.keywords.contains(word)
                            || g.block.to_ascii_uppercase().contains(word)
                            || g.script.to_ascii_uppercase().contains(word)
                    })
                })
                .map(|(i, _)| i)
                .collect();
        }
        Query::Block(block) => {
            return candidates
                .filter(|(_, g)| g.block == *block)
                .map(|(i, _)| i)
                .collect();
        }
        Query::Similar(ch) => {
            Reference::Glyph(&glyphs[glyphs.binary_search_by_key(ch, |g| g.ch).unwrap()])
        }
        Query::Sketch(shape) => Reference::Sketch(*shape),
    };
    let mut scored: Vec<_> = candidates
        .filter(|(_, g)| !matches!(query, Query::Similar(c) if *c == g.ch))
        .map(|(i, g)| {
            let affinity = match reference {
                Reference::Glyph(anchor) => similarity(anchor, g),
                Reference::Sketch(sketch) => score(sketch, g.shape),
            };
            (std::cmp::Reverse(affinity), i)
        })
        .collect();
    let limit = super::map::CELLS - usize::from(matches!(query, Query::Similar(_)));
    if scored.len() > limit {
        scored.select_nth_unstable(limit);
        scored.truncate(limit);
    }
    scored.sort_unstable();
    scored.into_iter().map(|(_, i)| i).collect()
}

#[test]
fn full_atlas_supports_names_codes_blocks_and_visual_neighbors() {
    let glyphs = load();
    assert!(glyphs.len() > 70000);
    assert!(glyphs.windows(2).all(|pair| pair[0].ch < pair[1].ch));
    let find = |query: &str| search(&glyphs, &Query::Text(query.into()), "All");
    let base = find("U+18EE");
    assert_eq!(base.len(), 1);
    let glyph = &glyphs[base[0]];
    assert_eq!(glyph.ch, 'ᣮ');
    assert_eq!(glyphs[find("U+FFE9")[0]].ch, START);
    for text in ["#18ee", "18EE", "ᣮ", "carrier dene gee"] {
        assert_eq!(find(text), base);
    }
    assert_eq!(glyphs[find("a")[0]].ch, 'a');
    let related = search(&glyphs, &Query::Similar(glyph.ch), "All");
    assert_eq!(related.len(), super::map::CELLS - 1);
    assert!(!related.contains(&base[0]));
    assert!(related[..10].iter().any(|&i| glyphs[i].ch == 'ᣦ'));
    let drawn = search(&glyphs, &Query::Sketch(glyph.shape), "Letters");
    assert_eq!(glyphs[drawn[0]].ch, glyph.ch);
    assert!(drawn.iter().all(|&i| glyphs[i].category == "Letters"));
    let block = search(&glyphs, &Query::Block("Basic Latin".into()), "Numbers");
    assert_eq!(
        block.iter().map(|&i| glyphs[i].ch).collect::<String>(),
        "0123456789"
    );
}

#[test]
fn emoji_search_accepts_common_names_and_keywords_alongside_unicode_names() {
    let glyphs = load();
    let find = |text: &str, filter| search(&glyphs, &Query::Text(text.into()), filter);
    let eggplant = find("🍆", "All");
    assert_eq!(eggplant.len(), 1);
    assert_eq!(glyphs[eggplant[0]].name, "AUBERGINE");
    for text in ["EggPlant", "aubergine", "eggplant vegetable", "U+1F346"] {
        assert_eq!(find(text, "Symbols"), eggplant);
    }
    assert!(find("eggplant", "Letters").is_empty());
    for (text, ch) in [
        ("ladybug", '🐞'),
        ("poop", '💩'),
        ("laugh joy", '😂'),
        ("thumbs up", '👍'),
    ] {
        assert!(find(text, "All").iter().any(|&i| glyphs[i].ch == ch));
    }
}
