use super::*;

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\s+|//[^\n]*|#[^\n]*|(?s:/\*.*?\*/)|",
        r"===[^\n]*===|\.\.\.[^\n]*\.\.\.|",
        r#"(?s:'''(?:\\.|[^'\\]|'[^']|''[^'])*?'''|"""(?:\\.|[^"\\]|"[^"]|""[^"])*?"""|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')|"#,
        r"<->|>-<|>-|-<|=>|<<?--?|--?>>?|--|",
        r"[\w.]+(?:-[\w.]+)*|.",
    )).unwrap()
});

fn continuation(t: &str) -> bool {
    matches!(
        t,
        "," | "="
            | ":"
            | "-"
            | "->"
            | "<-"
            | "<->"
            | "--"
            | "=>"
            | "->>"
            | "-->"
            | "-->>"
            | "<--"
            | "<<-"
            | "<<--"
            | ">-"
            | "-<"
            | ">-<"
    )
}

impl Entry {
    fn complete(&self, s: &str, next: &str, at: usize, ranges: bool) -> bool {
        let Some(last) = self.terms.last() else {
            return false;
        };
        if self.append.is_some() {
            return true;
        }
        if ranges
            && !s[last.end..at].contains(['\n', '\r'])
            && (matches!(self.term(s, 0), Some("*" | "-"))
                || self.terms.iter().take(4).any(|r| &s[r.clone()] == ":"))
        {
            return false;
        }
        if continuation(&s[last.clone()]) || continuation(next) {
            return false;
        }
        self.terms.len() > 1
            || !matches!(
                &s[last.clone()],
                "group"
                    | "lane"
                    | "alt"
                    | "loop"
                    | "class"
                    | "plugin"
                    | "network"
                    | "rack"
                    | "diagram"
                    | "blockdiag"
                    | "actdiag"
                    | "seqdiag"
                    | "nwdiag"
                    | "packetdiag"
                    | "rackdiag"
            )
    }
}

#[derive(Default)]
struct Parser {
    doc: Document,
    stack: Vec<usize>,
    item: Entry,
    options: bool,
}

impl Parser {
    fn take(&mut self) -> Entry {
        let mut item = std::mem::take(&mut self.item);
        item.owner = self.stack.last().copied().unwrap_or_default();
        item
    }
    fn flush(&mut self) -> Result<(), String> {
        if self.item.terms.is_empty() {
            return Ok(());
        }
        if self.stack.is_empty() {
            return Err("A statement falls outside the diagram.".into());
        }
        let item = self.take();
        self.doc.entries.push(item);
        Ok(())
    }

    fn enter(&mut self, open: usize) -> Result<(), String> {
        if self.stack.is_empty() && !self.doc.sections.is_empty() {
            return Err("Open one diagram at a time.".into());
        }
        if self.stack.len() > 32 || self.doc.sections.len() >= 256 {
            return Err("This diagram has too many nested blocks.".into());
        }
        let mut heading = self.take();
        if heading.terms.is_empty() {
            heading.span = open..open;
        }
        self.stack.push(self.doc.sections.len());
        self.doc.sections.push(Section {
            parent: heading.owner,
            heading,
            body: open + 1..open + 1,
        });
        Ok(())
    }
    fn token(&mut self, s: &str, r: Range<usize>) -> Result<(), String> {
        let t = &s[r.clone()];
        if self.options {
            self.item.span.end = r.end;
            match t {
                "]" => {
                    self.options = false;
                    self.item.append = Some(r.start);
                }
                "[" | "{" | "}" => return Err("Unclosed option list.".into()),
                _ => self.item.options.push(r),
            }
            return Ok(());
        }
        match t {
            "{" => return self.enter(r.start),
            "}" => {
                self.flush()?;
                let owner = self.stack.pop().ok_or("Unexpected closing brace.")?;
                self.doc.sections[owner].body.end = r.start;
                return Ok(());
            }
            ";" => return self.flush(),
            "[" if !self.item.terms.is_empty() => {
                self.options = true;
                return Ok(());
            }
            "[" | "]" => return Err("Check the option list.".into()),
            _ => {}
        }
        let ranges = matches!(
            self.doc
                .sections
                .first()
                .and_then(|group| group.heading.term(s, 0)),
            Some("packetdiag" | "rackdiag")
        );
        if self.item.complete(s, t, r.start, ranges) {
            self.flush()?;
        }
        if self.item.terms.is_empty() {
            self.item.span.start = r.start;
        }
        self.item.span.end = r.end;
        self.item.terms.push(r);
        Ok(())
    }
}

pub(super) fn parse(s: &str) -> Result<Document, String> {
    let mut parser = Parser::default();
    let mut budget = 32_768usize;
    for m in TOKENS.find_iter(s) {
        let t = m.as_str();
        if t.starts_with(char::is_whitespace)
            || ["\u{feff}", "#", "//", "/*"]
                .iter()
                .any(|prefix| t.starts_with(prefix))
        {
            continue;
        }
        if matches!(t, "\"" | "'") {
            return Err("Incomplete quoted value.".into());
        }
        budget = budget
            .checked_sub(1)
            .ok_or("The diagram has too many tokens.")?;
        parser.token(s, m.range())?;
    }
    parser.flush()?;
    if parser.options || !parser.stack.is_empty() || parser.doc.sections.is_empty() {
        return Err("Check for an unclosed diagram block.".into());
    }
    Ok(parser.doc)
}
