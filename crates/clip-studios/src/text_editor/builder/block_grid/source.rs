//! Attach the parser's original byte spans to its semantic tree. The
//! punctuation between those spans also carries anonymous blocks, auto
//! columns and single spaces, none of which are semantic symbols.
use super::*;
use clip_diagrams::diagram::mermaid_source::families::block::BlockDiagramModel;

const AMBIGUOUS: &str =
    "Cannot match the grid to the authored blocks. Check repeated declarations in Source.";
const BUDGET: &str =
    "Block diagram editing supports 384 cells, 384 links, 32 columns and 12 nesting levels.";

struct Fact {
    detail: String,
    span: Range<usize>,
}

struct Cursor<'a> {
    s: &'a str,
    at: usize,
    facts: std::collections::VecDeque<Fact>,
}

impl Cursor<'_> {
    fn tail(&self) -> &str {
        &self.s[self.at..]
    }
    fn skip(&mut self) {
        self.at = self.s.len() - self.tail().trim_start().len();
        while self.tail().starts_with("%%") {
            self.at += self.tail().find('\n').unwrap_or(self.tail().len());
            self.at = self.s.len() - self.tail().trim_start().len();
        }
    }
    fn next(&self) -> &str {
        self.facts.front().map_or("", |f| f.detail.as_str())
    }
    fn take(&mut self, name: &str) -> Result<Range<usize>, String> {
        let f = self.facts.pop_front().ok_or(AMBIGUOUS)?;
        if f.detail != name || f.span.start < self.at {
            return Err(AMBIGUOUS.into());
        }
        self.at = f.span.end;
        Ok(f.span)
    }
    fn columns(&mut self) -> Result<Range<usize>, String> {
        self.at += "columns".len();
        self.skip();
        if self.tail().starts_with("auto") {
            self.at += 4;
            Ok(self.at - 4..self.at)
        } else {
            let at = self.at;
            let value = self.take("block columns")?;
            if value.start != at {
                return Err(AMBIGUOUS.into());
            }
            Ok(value)
        }
    }
    fn directive(&mut self) -> Directive {
        let start = self.at;
        self.at += self.tail().find(['\r', '\n']).unwrap_or(self.tail().len());
        let mut targets = vec![];
        let mut style = None;
        while let Some(f) = self.facts.pop_front_if(|f| f.span.start < self.at) {
            if matches!(
                f.detail.as_str(),
                "block style target" | "block class target"
            ) {
                targets.push(f.span);
            } else if f.detail == "block style" {
                style = Some(f.span)
            }
        }
        Directive {
            line: start..self.at,
            targets,
            style,
        }
    }
    fn decorated(&mut self) -> Result<Range<usize>, String> {
        let arrow = self.next() == "block arrow label";
        let span = self.take(if arrow {
            "block arrow label"
        } else {
            "block label"
        })?;
        let suffix = self
            .tail()
            .strip_prefix("\x60\"")
            .or_else(|| self.tail().strip_prefix('"'))
            .ok_or(AMBIGUOUS)?;
        self.at = self.s.len() - suffix.trim_start().len();
        let start = self.at;
        self.at = self.s.len()
            - self
                .tail()
                .trim_start_matches([']', '}', ')', '/', '\\', '>'])
                .len();
        if self.at == start {
            return Err(AMBIGUOUS.into());
        }
        if arrow {
            while self.next() == "block arrow direction" {
                self.take("block arrow direction")?;
            }
            self.skip();
            if !self.tail().starts_with(')') {
                return Err(AMBIGUOUS.into());
            }
            self.at += 1;
        }
        Ok(span)
    }
    fn token(&mut self, kind: &str) -> Result<Token, String> {
        let name = self.take(kind)?;
        let label = matches!(self.next(), "block label" | "block arrow label")
            .then(|| self.decorated())
            .transpose()?;
        let shape = name.end..self.at;
        if self.next() == "block width" {
            self.take("block width")?;
        }
        Ok(Token {
            whole: name.start..self.at,
            name,
            width: shape.end..self.at,
            shape,
            label,
        })
    }
    fn gap(&mut self) -> Result<Token, String> {
        let start = self.at;
        self.at += 5;
        let after = self.at;
        if self.tail().starts_with(':') {
            self.take("block space width")?;
        }
        Ok(Token {
            whole: start..self.at,
            width: after..self.at,
            ..Default::default()
        })
    }
}

struct Reader<'a> {
    cursor: Cursor<'a>,
    model: BlockDiagramModel,
    grid: Grid,
}

fn count(value: f64) -> Result<usize, String> {
    if !(1.0..=MAX_COLUMNS as f64).contains(&value) {
        Err(BUDGET.into())
    } else {
        Ok(value as usize)
    }
}

impl Item {
    fn new(data: &BlockNode, parent: usize, token: Token, start: usize) -> Result<Self, String> {
        let span = if data.block_type == "space" {
            data.width
        } else {
            data.width_in_columns
        };
        let cols = data.columns.filter(|&v| v != -1.).map(count).transpose()?;
        Ok(Self {
            data: data.clone(),
            parent,
            children: vec![],
            slots: 0,
            span: count(span.unwrap_or(1.))?,
            cols,
            columns: None,
            column_lines: vec![],
            extent: start..token.whole.end,
            token,
            repeated: vec![],
            tint: None,
            stroke: None,
        })
    }
}

impl Grid {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let (family, line) = mermaid_header(s).ok_or(AMBIGUOUS)?;
        let start = line.start + s[line.clone()].find(family).ok_or(AMBIGUOUS)?;
        let at = start + family.len();
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "block")?;
        let Model::Block(model) = model else {
            return Err(AMBIGUOUS.into());
        };
        if model.blocks_flat.len() > MAX_CELLS * 2 + 1
            || model.edges.len() > MAX_CELLS
            || facts.symbols.len() > 4096
        {
            return Err(BUDGET.into());
        }
        let mut facts = facts
            .symbols
            .into_iter()
            .map(|f| {
                let span = f.span.start..f.span.end;
                s.get(span.clone()).ok_or(AMBIGUOUS)?;
                Ok(Fact {
                    span,
                    detail: f.detail.unwrap_or_default(),
                })
            })
            .collect::<Result<Vec<_>, &str>>()?;
        facts.sort_by_key(|f| f.span.start);
        let root = Item::new(
            model.root().ok_or(AMBIGUOUS)?,
            0,
            Token {
                whole: start..at,
                ..Default::default()
            },
            start,
        )?;
        let mut reader = Reader {
            cursor: Cursor {
                s,
                at,
                facts: facts.into(),
            },
            model,
            grid: Self {
                items: vec![root],
                links: vec![],
                directives: vec![],
            },
        };
        reader.children(0, 0)?;
        if !reader.cursor.facts.is_empty() || reader.grid.links.len() != reader.model.edges.len() {
            return Err(AMBIGUOUS.into());
        }
        Ok(reader.grid)
    }
}

impl Reader<'_> {
    fn add(&mut self, parent: usize, token: Token, start: usize) -> Result<usize, String> {
        let items = &mut self.grid.items;
        if items.len() > MAX_CELLS {
            return Err(BUDGET.into());
        }
        let owner = &mut items[parent];
        let next = owner.data.children.get(owner.slots).ok_or(AMBIGUOUS)?;
        let data = self.model.block(*next).ok_or(AMBIGUOUS)?;
        if !token.name.is_empty() && self.cursor.s[token.name.clone()] != data.id {
            return Err(AMBIGUOUS.into());
        }
        let mut item = Item::new(data, parent, token, start)?;
        let class_styles = data
            .classes
            .iter()
            .rev()
            .filter_map(|c| self.model.class_defs.get(c))
            .flat_map(|c| c.styles.iter().rev());
        let colors = data.styles.iter().rev().chain(class_styles);
        let property = |key: &str| {
            colors.clone().find_map(|style| {
                let (name, value) = style.split_once(':')?;
                if name.trim() != key {
                    return None;
                }
                Color32::from_hex(value.trim().trim_end_matches(';')).ok()
            })
        };
        item.tint = property("fill");
        item.stroke = property("stroke");
        owner.slots += if item.gap() { item.span } else { 1 };
        let i = items.len();
        items[parent].children.push(i);
        items.push(item);
        Ok(i)
    }
    fn node(&mut self, parent: usize, kind: &str) -> Result<(usize, Range<usize>), String> {
        let token = self.cursor.token(kind)?;
        let token_span = token.whole.clone();
        let id = &self.cursor.s[token.name.clone()];
        let i = if let Some(index) = self
            .grid
            .items
            .iter()
            .position(|i| i.named() && i.data.id == id)
        {
            self.grid.items[index].repeated.push(token);
            index
        } else {
            self.add(parent, token, token_span.start)?
        };
        Ok((i, token_span))
    }
    fn statement(&mut self, parent: usize) -> Result<(), String> {
        let (a, left) = self.node(parent, "block node")?;
        let label = (self.cursor.next() == "block edge label")
            .then(|| self.cursor.take("block edge label"))
            .transpose()?;
        if self.cursor.next() != "block edge endpoint" {
            return Ok(());
        }
        let (b, right) = self.node(parent, "block edge endpoint")?;
        let data = self
            .model
            .edges
            .get(self.grid.links.len())
            .ok_or(AMBIGUOUS)?;
        if self.grid.items[a].data.id != data.start || self.grid.items[b].data.id != data.end {
            return Err(AMBIGUOUS.into());
        }
        let marker = trimmed(self.cursor.s, left.end..right.start);
        if self.cursor.s[marker.clone()].contains("%%") {
            return Err("Keep comments outside link markers to edit these blocks.".into());
        }
        self.grid.links.push(Link {
            data: data.clone(),
            ends: [a, b],
            tokens: [left, right],
            marker,
            label,
        });
        Ok(())
    }
    fn group(&mut self, parent: usize, depth: usize) -> Result<(), String> {
        let c = &mut self.cursor;
        let start = c.at;
        let token = if c.tail().starts_with("block:") {
            c.at += 6;
            c.token("block composite")?
        } else {
            c.at += if c.tail().starts_with("block-beta") {
                10
            } else {
                5
            };
            Token {
                whole: start..c.at,
                name: c.at..c.at,
                shape: c.at..c.at,
                width: c.at..c.at,
                ..Default::default()
            }
        };
        let i = self.add(parent, token, start)?;
        if !self.grid.items[i].group() {
            return Err(AMBIGUOUS.into());
        }
        self.children(i, depth + 1)
    }
    fn directive(&mut self, parent: usize, depth: usize, word: &str) -> Result<(), String> {
        let c = &mut self.cursor;
        match word {
            "columns" => {
                let at = c.at;
                self.grid.items[parent].columns = Some(c.columns()?);
                self.grid.items[parent].column_lines.push(at..c.at);
            }
            "class" | "classDef" | "style" => self.grid.directives.push(c.directive()),
            "block" | "block-beta" => self.group(parent, depth)?,
            _ if word.starts_with("block:") => self.group(parent, depth)?,
            _ if word.starts_with("space") => {
                let at = c.at;
                let token = c.gap()?;
                self.add(parent, token, at)?;
            }
            _ => return Err(AMBIGUOUS.into()),
        }
        Ok(())
    }
    fn children(&mut self, parent: usize, depth: usize) -> Result<(), String> {
        if depth > 12 {
            return Err(BUDGET.into());
        }
        loop {
            self.cursor.skip();
            let c = &mut self.cursor;
            let at = c.at;
            if c.facts
                .front()
                .is_some_and(|f| f.span.start == at && f.detail == "block node")
            {
                self.statement(parent)?;
                continue;
            }
            let word = c.s[c.at..].split_whitespace().next().unwrap_or("");
            match word {
                "" if parent == 0 => break,
                "end" if parent != 0 => {
                    c.at += 3;
                    self.grid.items[parent].extent.end = c.at;
                    break;
                }
                _ => self.directive(parent, depth, word)?,
            }
        }
        let item = &self.grid.items[parent];
        if item.slots != item.data.children.len() {
            return Err(AMBIGUOUS.into());
        }
        Ok(())
    }
}
