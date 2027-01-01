//! Optional lexical statistics. Follow the strip's own language grammar
//! across lines so strings and comments cannot contribute declarations.
use super::{Field, Ordering, Summary, syntax};
use std::sync::atomic::AtomicBool;
use syntect::{
    easy::ScopeRegionIterator,
    parsing::{ParseState, Scope, ScopeStack},
};

pub(super) fn analyze(
    text: &str,
    lang: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Option<()> {
    if text.len() > 256 << 10 || matches!(lang, "txt" | "md") {
        return None;
    }
    let grammar = syntax::highlight_syntax(lang, true);
    if grammar.name == "Plain Text" {
        return None;
    }
    let mut parser = ParseState::new(grammar);
    let mut scopes = ScopeStack::new();
    let comment = Scope::new("comment").ok()?;
    let string = Scope::new("string").ok()?;
    let mut stats = Counts::default();
    let mut code = String::new();
    let mut notes = String::new();
    for line in text.split_inclusive('\n') {
        if line.len() > 4096 || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let ops = parser
            .parse_line(line, &syntax::SYNTAX_WITH_NEWLINES)
            .ok()?;
        code.clear();
        notes.clear();
        for (fragment, op) in ScopeRegionIterator::new(&ops, line) {
            scopes.apply(op).ok()?;
            if fragment.is_empty() {
                continue;
            }
            let has = |prefix: Scope| scopes.as_slice().iter().any(|&s| prefix.is_prefix_of(s));
            if has(comment) {
                notes.push_str(fragment);
                code.push(' ');
            } else if has(string) {
                code.push('@');
            } else {
                code.push_str(fragment)
            }
        }
        stats.line(lang, line, code.trim(), notes.trim());
    }
    stats.publish(lang, out);
    Some(())
}

#[derive(Default)]
struct Counts {
    code: usize,
    comments: usize,
    markers: usize,
    functions: usize,
    classes: usize,
    imports: usize,
    public: usize,
    tests: usize,
    asserts: usize,
    decisions: usize,
    documented: usize,
    pending_doc: bool,
    pending_test: bool,
    python_body: bool,
}
impl Counts {
    fn line(&mut self, lang: &str, raw: &str, code: &str, comment: &str) {
        // Some Python grammars classify a docstring as a documentation
        // comment. Inspect the first statement before excluding that scope.
        let raw = raw.trim_start();
        if self.python_body && !raw.is_empty() && !raw.starts_with('#') {
            self.documented += usize::from(raw.starts_with(['\'', '"']));
            self.python_body = false;
        }
        let words = comment.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        self.markers += words
            .filter(|w| matches!(*w, "TODO" | "FIXME" | "HACK"))
            .count();
        if code.is_empty() {
            self.comments += usize::from(!comment.is_empty());
            if lang == "rs" && (comment.starts_with("///") || comment.starts_with("/**")) {
                self.pending_doc = true;
            }
            return;
        }
        self.code += 1;
        match lang {
            "rs" => self.rust(code),
            "py" => self.python(code),
            _ => {}
        }
    }
    fn publish(self, lang: &str, out: &mut Summary) {
        out.number(Field::CodeLines, self.code);
        out.number(Field::CommentLines, self.comments);
        out.number(Field::CodeMarkers, self.markers);
        if !matches!(lang, "rs" | "py") {
            return;
        }
        out.number(Field::Functions, self.functions);
        out.number(Field::TypeDecls, self.classes);
        out.number(Field::Exports, self.public);
        out.number(Field::Tests, self.tests);
        out.number(Field::Assertions, self.asserts);
        out.number(Field::Imports, self.imports);
        out.number(Field::Complexity, self.functions.max(1) + self.decisions);
        let declared = self.functions + self.classes;
        if declared != 0 {
            let rate = self.documented as f64 * 100. / declared as f64;
            out.measurement(Field::DocRatio, rate, format!("{rate:.1}%"));
        }
    }

    fn rust(&mut self, code: &str) {
        let mut code = code;
        while let Some((attr, rest)) = code.strip_prefix("#[").and_then(|t| t.split_once(']')) {
            let name = attr.split('(').next().unwrap_or("").trim();
            self.pending_test |= name.rsplit("::").next() == Some("test");
            self.pending_doc |= name.starts_with("doc =");
            code = rest.trim_start();
            if code.is_empty() {
                return;
            }
        }
        let mut words = identifiers(code).peekable();
        while let Some(token) = words.next() {
            match token {
                "fn" if words.peek().is_some() => {
                    self.functions += 1;
                    self.tests += usize::from(std::mem::take(&mut self.pending_test));
                    self.documented += usize::from(std::mem::take(&mut self.pending_doc));
                }
                "struct" | "enum" | "union" | "trait" => {
                    self.classes += 1;
                    self.documented += usize::from(std::mem::take(&mut self.pending_doc));
                }
                "use" => self.imports += 1,
                "if" | "while" | "for" => self.decisions += 1,
                "assert" | "assert_eq" | "assert_ne" | "debug_assert" | "debug_assert_eq"
                | "debug_assert_ne" => self.asserts += 1,
                _ => {}
            }
        }
        self.decisions += code.matches("&&").count() + code.matches("||").count();
        self.public += usize::from(code.starts_with("pub "));
        self.pending_doc = false;
        self.pending_test = false;
    }
    fn python(&mut self, code: &str) {
        let mut words = identifiers(code.trim_start_matches("async "));
        let first = words.next();
        match first {
            Some("def" | "class") => {
                let name = words.next().unwrap_or("");
                let function = first == Some("def");
                self.functions += usize::from(function);
                self.classes += usize::from(!function);
                self.tests += usize::from(function && name.starts_with("test_"));
                self.public += usize::from(!name.starts_with('_'));
                self.python_body = code.ends_with(':');
            }
            Some("import" | "from") => self.imports += 1,
            Some("assert") => self.asserts += 1,
            _ => {}
        }
        self.decisions += identifiers(code)
            .filter(|w| {
                matches!(
                    *w,
                    "if" | "elif" | "for" | "while" | "and" | "or" | "except"
                )
            })
            .count();
    }
}
fn identifiers(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
}
