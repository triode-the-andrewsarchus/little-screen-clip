//! The same normalized face supplies the strip, viewer, Canvas and font diff.
use super::{MAX_BYTES, MAX_COMMANDS, MAX_GLYPHS, cff};
use read_fonts::{model::glyph::outline::PathElement, ps::agl};
use std::collections::BTreeMap;
use write_fonts::{
    FontBuilder,
    tables::{
        cmap::Cmap,
        head::Head,
        hhea::Hhea,
        hmtx::{Hmtx, LongMetric},
        maxp::Maxp,
        name::{Name, NameRecord},
        os2::Os2,
        post::Post,
    },
    types::{GlyphId, LongDateTime, NameId, Tag, Version16Dot16},
};

fn unicode(name: &str) -> Option<char> {
    // read-fonts includes Zapf Dingbats in its glyph list. The original
    // converter used ordinary AGL only. Many unrelated fonts use a1, a2,
    // etc. as private names for symbols and must not acquire Dingbats.
    let base = name.split('.').next()?;
    if let Some(n) = base.strip_prefix('a')
        && !n.is_empty()
        && n.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    agl::name_to_char(name)
}

#[derive(Default)]
pub(super) struct Outlines {
    cmap: BTreeMap<char, GlyphId>,
    metrics: Vec<LongMetric>,
    names: Vec<Vec<u8>>,
    paths: Vec<Vec<u8>>,
    commands: usize,
    bytes: usize,
    bounds: [i16; 4],
}

impl Outlines {
    pub(super) fn len(&self) -> usize {
        self.paths.len()
    }

    pub(super) fn add(
        &mut self,
        index: u32,
        name: &str,
        code: Option<char>,
        width: u16,
        path: &[PathElement],
    ) -> Option<()> {
        self.commands = self.commands.checked_add(1 + path.len())?;
        if self.commands > MAX_COMMANDS || self.len() >= MAX_GLYPHS {
            return None;
        }
        let bytes = cff::charstring(width, path, &mut self.bounds)?;
        self.bytes += bytes.len();
        if self.bytes > MAX_BYTES {
            return None;
        }
        if name == ".notdef" {
            if !self.paths.is_empty() {
                return None;
            }
        } else {
            if self.paths.is_empty() {
                self.add(0, ".notdef", None, 0, &[])?;
            }
            if let Some(ch) = code.or_else(|| unicode(name)) {
                let id = GlyphId::new(self.len() as u32);
                self.cmap.entry(ch).or_insert(id);
            }
            self.names.push(format!("g{index}").into_bytes());
        }
        self.metrics.push(LongMetric::new(width, 0));
        self.paths.push(bytes);
        Some(())
    }

    fn metrics(&self, asc: u16, desc: u16) -> Option<FontBuilder<'static>> {
        let units = asc.checked_add(desc)?;
        if !(16..=16384).contains(&units) || self.cmap.is_empty() {
            return None;
        }
        let count = u16::try_from(self.len()).ok()?;
        let head = Head {
            units_per_em: units,
            created: LongDateTime::new(2082844800),
            modified: LongDateTime::new(2082844800),
            x_min: self.bounds[0],
            y_min: self.bounds[1],
            x_max: self.bounds[2],
            y_max: self.bounds[3],
            ..Default::default()
        };
        let hhea = Hhea {
            ascender: (asc as i16).into(),
            descender: (-(desc as i16)).into(),
            advance_width_max: self.metrics.iter().map(|m| m.advance).max()?.into(),
            number_of_h_metrics: count,
            caret_slope_rise: 1,
            ..Default::default()
        };
        let os2 = Os2 {
            s_typo_ascender: asc as i16,
            s_typo_descender: -(desc as i16),
            us_win_ascent: asc,
            us_win_descent: desc,
            us_first_char_index: (*self.cmap.first_key_value()?.0 as u32).min(65535) as u16,
            us_last_char_index: (*self.cmap.last_key_value()?.0 as u32).min(65535) as u16,
            ..Default::default()
        };
        let mut builder = FontBuilder::new();
        builder.add_table(&head).ok()?;
        builder.add_table(&hhea).ok()?;
        builder.add_table(&os2).ok()?;
        builder.add_table(&Maxp::new(count)).ok()?;
        Some(builder)
    }

    pub(super) fn build(
        self,
        asc: u16,
        desc: u16,
        fields: [(u16, Option<&str>); 7],
    ) -> Option<Vec<u8>> {
        let mut builder = self.metrics(asc, desc)?;
        let post = Post {
            version: Version16Dot16::VERSION_3_0,
            ..Default::default()
        };
        // Name records use 16-bit byte offsets into a UTF-16 string pool.
        let mut names = Vec::new();
        let mut pool_bytes = 0;
        for (id, value) in fields {
            let Some(value) = value.filter(|s| !s.is_empty()) else {
                continue;
            };
            let text: String = value.chars().take(4096).collect();
            pool_bytes += text.encode_utf16().count() * 2;
            if pool_bytes > u16::MAX as usize {
                return None;
            }
            names.push(NameRecord::new(3, 1, 0x409, NameId::new(id), text.into()));
        }
        builder.add_table(&post).ok()?;
        builder.add_table(&Name::new(names)).ok()?;
        builder
            .add_table(&Hmtx::new(self.metrics, Vec::new()))
            .ok()?;
        builder
            .add_table(&Cmap::from_mappings(self.cmap).ok()?)
            .ok()?;
        builder.add_raw(
            Tag::new(b"CFF "),
            cff::table(self.names, self.paths, self.bounds, asc.checked_add(desc)?)?,
        );
        let output = builder.build();
        (output.len() <= MAX_BYTES).then_some(output)
    }
}
