//! Bases expression syntax. Reading literals at operand positions lets the
//! parser distinguish a regular expression from division without guessing.
use regex::{Regex, RegexBuilder};
use std::rc::Rc;

const MAX_BYTES: usize = 8192;
const MAX_NODES: usize = 512;
const MAX_DEPTH: usize = 32;
const MAX_PATTERNS: usize = 8;
const MAX_PATTERN_BYTES: usize = 1024;

#[derive(Debug)]
pub(super) enum Expr {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Regex(Rc<Regex>, bool),
    Name(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Unary(char, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Get(Box<Expr>, Box<Expr>),
    Call(Option<Box<Expr>>, String, Vec<Expr>),
}

pub(super) fn parse(input: &str, remaining_patterns: &mut usize) -> Result<Expr, String> {
    if input.len() > MAX_BYTES {
        return Err(format!("Base expression exceeds {MAX_BYTES} bytes"));
    }
    let mut parser = Parser {
        rest: input,
        nodes: 0,
        patterns: 0,
        remaining_patterns,
    };
    let result = parser.expression(1, 0);
    parser.space();
    match result {
        Ok(node) if parser.rest.is_empty() => Ok(node.expr),
        other => {
            let reason = other
                .err()
                .unwrap_or_else(|| "Unexpected text after expression".into());
            Err(format!(
                "{reason} at byte {}",
                input.len() - parser.rest.len()
            ))
        }
    }
}

// Parser recursion alone cannot bound a tree built by repeated postfix or
// left-associative operations. Track the actual height of completed subtrees.
struct Node {
    expr: Expr,
    height: usize,
}

struct Parser<'a, 'b> {
    remaining_patterns: &'b mut usize,
    rest: &'a str,
    nodes: usize,
    patterns: usize,
}

const BINARY: &[(&str, u8)] = &[
    ("||", 1),
    ("&&", 2),
    ("==", 3),
    ("!=", 3),
    ("<=", 4),
    (">=", 4),
    ("<", 4),
    (">", 4),
    ("+", 5),
    ("-", 5),
    ("*", 6),
    ("/", 6),
    ("%", 6),
];

impl<'a> Parser<'a, '_> {
    fn node(&mut self, expr: Expr, child_height: usize) -> Result<Node, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err("Too many terms in expression".into());
        }
        if child_height >= MAX_DEPTH {
            return Err("Expression tree is too deep".into());
        }
        Ok(Node {
            expr,
            height: child_height + 1,
        })
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, c: char) -> bool {
        self.space();
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!("Expected '{c}'"))
        }
    }

    fn next_char(&mut self) -> Option<char> {
        let mut chars = self.rest.chars();
        let c = chars.next()?;
        self.rest = chars.as_str();
        Some(c)
    }

    fn take_while(&mut self, test: impl Fn(char) -> bool) -> &'a str {
        let old = self.rest;
        self.rest = old.trim_start_matches(test);
        &old[..old.len() - self.rest.len()]
    }

    fn expression(&mut self, min: u8, level: usize) -> Result<Node, String> {
        if level >= MAX_DEPTH {
            return Err("Expression nesting is too deep".into());
        }
        self.space();
        let mut left = self.postfix(level + 1)?;
        while let Some(&(op, prec)) = BINARY
            .iter()
            .find(|&&(op, p)| p >= min && self.rest.starts_with(op))
        {
            self.rest = &self.rest[op.len()..];
            let right = self.expression(prec + 1, level + 1)?;
            let height = left.height.max(right.height);
            left = self.node(
                Expr::Binary(op, Box::new(left.expr), Box::new(right.expr)),
                height,
            )?;
        }
        Ok(left)
    }

    // Field access, indexing and method calls bind before binary operators.
    fn postfix(&mut self, level: usize) -> Result<Node, String> {
        let mut left = self.operand(level)?;
        loop {
            if self.eat('.') {
                let name = self.name()?;
                if self.eat('(') {
                    left = self.call(Some(left), name, level)?;
                } else {
                    let key = self.node(Expr::String(name), 0)?;
                    left = self.get(left, key)?;
                }
            } else if self.eat('[') {
                let key = self.expression(1, level)?;
                self.expect(']')?;
                left = self.get(left, key)?;
            } else {
                return Ok(left);
            }
        }
    }

    fn get(&mut self, object: Node, key: Node) -> Result<Node, String> {
        self.node(
            Expr::Get(Box::new(object.expr), Box::new(key.expr)),
            object.height.max(key.height),
        )
    }

    fn operand(&mut self, level: usize) -> Result<Node, String> {
        let c = self.rest.chars().next().ok_or("Expected an expression")?;
        let expr = match c {
            '(' => {
                self.next_char();
                let inner = self.expression(1, level)?;
                self.expect(')')?;
                return Ok(inner);
            }
            '[' => {
                self.next_char();
                let (values, height) = self.sequence(']', level)?;
                return self.node(Expr::Array(values), height);
            }
            '{' => {
                self.next_char();
                return self.object(level);
            }
            '+' | '-' | '!' => {
                self.next_char();
                let value = self.expression(7, level)?;
                return self.node(Expr::Unary(c, Box::new(value.expr)), value.height);
            }
            '\'' | '"' => Expr::String(self.string()?),
            '0'..='9' | '.' => Expr::Number(self.number()?),
            '/' => self.regex()?,
            _ => {
                let word = self.name()?;
                match word.as_str() {
                    "null" => Expr::Null,
                    "true" => Expr::Bool(true),
                    "false" => Expr::Bool(false),
                    _ if self.eat('(') => return self.call(None, word, level),
                    _ => Expr::Name(word),
                }
            }
        };
        self.node(expr, 0)
    }

    fn call(&mut self, receiver: Option<Node>, name: String, level: usize) -> Result<Node, String> {
        let (args, depth) = self.sequence(')', level)?;
        let height = depth.max(receiver.as_ref().map_or(0, |n| n.height));
        self.node(
            Expr::Call(receiver.map(|n| Box::new(n.expr)), name, args),
            height,
        )
    }

    fn sequence(&mut self, end: char, level: usize) -> Result<(Vec<Expr>, usize), String> {
        let mut values = Vec::new();
        let mut height = 0;
        while !self.eat(end) {
            let value = self.expression(1, level)?;
            height = height.max(value.height);
            values.push(value.expr);
            if !self.eat(',') {
                self.expect(end)?;
                break;
            }
        }
        Ok((values, height))
    }

    fn object(&mut self, level: usize) -> Result<Node, String> {
        let mut entries = Vec::new();
        let mut height = 0;
        while !self.eat('}') {
            let key = if self.rest.starts_with(['\'', '"']) {
                self.string()?
            } else {
                self.name()?
            };
            if entries.iter().any(|(k, _)| k == &key) {
                return Err(format!("Duplicate object property {key}"));
            }
            self.expect(':')?;
            let value = self.expression(1, level)?;
            height = height.max(value.height);
            entries.push((key, value.expr));
            if !self.eat(',') {
                self.expect('}')?;
                break;
            }
        }
        self.node(Expr::Object(entries), height)
    }

    fn name(&mut self) -> Result<String, String> {
        self.space();
        if !self
            .rest
            .starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '$'))
        {
            return Err("Expected a name".into());
        }
        Ok(self
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
            .to_owned())
    }

    fn number(&mut self) -> Result<f64, String> {
        let start = self.rest;
        let integer = self.take_while(|c| c.is_ascii_digit());
        // Leave a method separator intact, including the dot in 12.toFixed(2).
        if let Some(tail) = self.rest.strip_prefix('.')
            && tail.starts_with(|c: char| c.is_ascii_digit())
        {
            self.rest = tail;
            self.take_while(|c| c.is_ascii_digit());
        } else if integer.is_empty() {
            return Err("Expected a decimal number".into());
        }
        if self.rest.starts_with(['e', 'E']) {
            self.next_char();
            if self.rest.starts_with(['+', '-']) {
                self.next_char();
            }
            if self.take_while(|c| c.is_ascii_digit()).is_empty() {
                return Err("Expected exponent digits".into());
            }
        }
        start[..start.len() - self.rest.len()]
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| "Expected a finite number".into())
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = self.next_char().ok_or("Expected a quote")?;
        let mut out = String::new();
        while let Some(c) = self.next_char() {
            match c {
                c if c == quote => return Ok(out),
                '\\' => out.push(self.escape()?),
                '\n' | '\r' => return Err("Unexpected line break in string".into()),
                _ => out.push(c),
            }
        }
        Err("Unterminated string".into())
    }

    fn escape(&mut self) -> Result<char, String> {
        Ok(match self.next_char().ok_or("Missing escape character")? {
            c @ ('\\' | '\'' | '"' | '/') => c,
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'b' => '\x08',
            'f' => '\x0c',
            'v' => '\x0b',
            '0' => '\0',
            'x' => self.hex(2)? as u8 as char,
            'u' => self.unicode()?,
            other => return Err(format!("Invalid escape \\{other}")),
        })
    }

    fn hex(&mut self, length: usize) -> Result<u32, String> {
        let text = self
            .rest
            .get(..length)
            .ok_or("Incomplete hexadecimal escape")?;
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid hexadecimal escape".into());
        }
        let n = u32::from_str_radix(text, 16).map_err(|_| "Invalid hexadecimal escape")?;
        self.rest = &self.rest[length..];
        Ok(n)
    }

    fn unicode(&mut self) -> Result<char, String> {
        let code = if let Some(rest) = self.rest.strip_prefix('{') {
            self.rest = rest;
            let width = rest
                .find('}')
                .filter(|n| (1..=6).contains(n))
                .ok_or("Invalid Unicode escape")?;
            let n = self.hex(width)?;
            self.next_char();
            n
        } else {
            let high = self.hex(4)?;
            if (0xd800..=0xdbff).contains(&high) {
                self.rest = self
                    .rest
                    .strip_prefix("\\u")
                    .ok_or("Missing low surrogate")?;
                let low = self.hex(4)?;
                if !(0xdc00..=0xdfff).contains(&low) {
                    return Err("Invalid low surrogate".into());
                }
                0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)
            } else {
                high
            }
        };
        char::from_u32(code).ok_or_else(|| "Invalid Unicode scalar".into())
    }

    fn regex(&mut self) -> Result<Expr, String> {
        self.patterns += 1;
        if self.patterns > MAX_PATTERNS || *self.remaining_patterns == 0 {
            return Err("Too many regular expressions".into());
        }
        self.next_char();
        *self.remaining_patterns -= 1;
        let mut pattern = String::new();
        let mut in_class = false;
        loop {
            let c = self.next_char().ok_or("Unterminated regular expression")?;
            match c {
                '/' if !in_class => break,
                '\n' | '\r' => return Err("Unexpected line break in regular expression".into()),
                '\\' => {
                    let next = self
                        .next_char()
                        .ok_or("Incomplete regular expression escape")?;
                    if next != '/' {
                        pattern.push('\\');
                    }
                    pattern.push(next);
                }
                _ => {
                    if c == '[' {
                        in_class = true
                    }
                    if c == ']' {
                        in_class = false
                    }
                    pattern.push(c);
                }
            }
            if pattern.len() > MAX_PATTERN_BYTES {
                return Err("Regular expression is too long".into());
            }
        }
        let flags = self.take_while(|c| c.is_ascii_alphabetic());
        compile_regex(&pattern, flags)
    }
}

fn compile_regex(pattern: &str, flags: &str) -> Result<Expr, String> {
    for (i, c) in flags.char_indices() {
        if !matches!(c, 'd' | 'g' | 'i' | 'm' | 's' | 'u' | 'v' | 'y') || flags[..i].contains(c) {
            return Err(format!("Invalid regular expression flag {c}"));
        }
    }
    if flags.contains('u') && flags.contains('v') {
        return Err("Use either u or v for Unicode regular expressions".into());
    }
    // A literal has no persistent lastIndex, so a sticky search starts at zero.
    let anchored;
    let pattern = if flags.contains('y') {
        anchored = format!("\\A(?:{pattern})");
        &anchored
    } else {
        pattern
    };
    let result = RegexBuilder::new(pattern)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .nest_limit(32)
        .size_limit(256 * 1024)
        .dfa_size_limit(128 * 1024)
        .build()
        .map_err(|e| format!("Invalid or unsupported regular expression: {e}"))?;
    Ok(Expr::Regex(Rc::new(result), flags.contains('g')))
}

#[cfg(test)]
mod tests {
    use super::{Expr::*, MAX_BYTES, MAX_DEPTH, MAX_NODES, MAX_PATTERN_BYTES, MAX_PATTERNS};
    fn parse(source: &str) -> Result<super::Expr, std::string::String> {
        let mut remaining = MAX_PATTERNS;
        super::parse(source, &mut remaining)
    }

    #[test]
    fn precedence_associativity_and_grouping_follow_bases_operators() {
        let Binary("||", left, right) =
            parse("!hidden && price - 2 * qty >= 4 || null == missing").unwrap()
        else {
            panic!()
        };
        let Binary("&&", flag, condition) = *left else {
            panic!()
        };
        assert!(matches!(*flag,Unary('!',value) if matches!(*value,Name(ref s) if s=="hidden")));
        let Binary(">=", amount, min) = *condition else {
            panic!()
        };
        assert!(matches!(*min, Number(4.)));
        let Binary("-", price, product) = *amount else {
            panic!()
        };
        assert!(matches!(*price,Name(ref s) if s=="price"));
        assert!(matches!(*product, Binary("*", _, _)));
        assert!(matches!(*right, Binary("==", _, _)));
        let Binary("/", prev, last) = parse("(price-tax)/count/-.5").unwrap() else {
            panic!()
        };
        let Binary("/", numerator, _) = *prev else {
            panic!()
        };
        assert!(matches!(*numerator, Binary("-", _, _)));
        assert!(matches!(*last, Unary('-', _)));
        let Binary("%", lhs, _) = parse("1.5e2 % 9").unwrap() else {
            panic!()
        };
        assert!(matches!(*lhs, Number(150.)));
    }

    #[test]
    fn method_calls_keep_the_receiver_and_index_expressions() {
        let Call(Some(mapped), join, args) =
            parse(r#"[1,2].map(note["first-name"][index].lower()).join(', ')"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(join, "join");
        assert!(matches!(&args[0],String(s) if s==", "));
        let Call(Some(list), method, args) = *mapped else {
            panic!()
        };
        assert_eq!(method, "map");
        assert!(matches!(*list,Array(items) if items.len()==2));
        let Call(Some(field), method, args) = args.into_iter().next().unwrap() else {
            panic!()
        };
        assert_eq!(method, "lower");
        assert!(args.is_empty());
        let Get(keyed, index) = *field else { panic!() };
        assert!(matches!(*index,Name(s) if s=="index"));
        let Get(note, key) = *keyed else { panic!() };
        assert!(matches!(*note,Name(s) if s=="note"));
        assert!(matches!(*key,String(s) if s=="first-name"));
        let Call(None, function, args) =
            parse("if(this.file.mtime > now() - '1 week', 12.toFixed(2), false)").unwrap()
        else {
            panic!()
        };
        assert_eq!(function, "if");
        assert!(matches!(&args[1],Call(Some(_),key,_) if key=="toFixed"));
        assert!(matches!(args[2], Bool(false)));
    }

    #[test]
    fn literals_support_unicode_escapes_and_quoted_properties() {
        let Get(obj, key) = parse(
            r#"{status:true, 'display title': 'It\'s \x4fK\n\uD83D\uDE80', 城市:"\u{1f4d6}"}.城市"#,
        )
        .unwrap() else {
            panic!()
        };
        assert!(matches!(*key,String(s) if s=="城市"));
        let Object(entries) = *obj else { panic!() };
        assert_eq!(entries[1].0, "display title");
        assert!(matches!(&entries[1].1,String(s) if s=="It's OK\n🚀"));
        assert!(matches!(&entries[2].1,String(s) if s=="📖"));
    }

    #[test]
    fn regex_and_division_are_disambiguated_by_position() {
        let Binary("/", _, test) = parse(r#"count / /a\/b[/]\d+/ig.matches(file.name)"#).unwrap()
        else {
            panic!()
        };
        let Call(Some(pattern), name, values) = *test else {
            panic!()
        };
        assert_eq!(name, "matches");
        assert!(matches!(&values[0],Get(_,key) if matches!(&**key,String(k) if k=="name")));
        let Regex(pattern, true) = *pattern else {
            panic!()
        };
        assert!(pattern.is_match("A/b/123"));
        let Call(_, _, args) = parse(r#"title.replace(/(\w+) (\w+)/g, "$2, $1")"#).unwrap() else {
            panic!()
        };
        assert!(
            matches!(&args[0],Regex(re,true) if re.replace_all("Ada Kay","$2, $1")=="Kay, Ada")
        );
        assert!(
            matches!(parse(r#"/^x.y/msu"#).unwrap(), Regex(re,false) if re.is_match("z\nx\ny"))
        );
        assert!(matches!(parse("/abc/y").unwrap(),Regex(re,false) if !re.is_match("xabc")));
    }

    #[test]
    fn rejects_incomplete_input_and_unsafe_or_ambiguous_literals() {
        for bad in [
            "",
            ".",
            "1e+",
            "1e9999",
            "a+b; c",
            "a = 1",
            "free text",
            "(a",
            "[a,,b]",
            "x[]",
            "obj.",
            "foo(",
            "a(,b)",
            "{x:1,x:2}",
            "{a}",
            "(f)()",
            "/abc",
            "/[a/",
            "/a/gg",
            "/a/q",
            "/a/uv",
            "/(?=a)/",
            "/(x)\\1/",
            "'unterminated",
            r#""\uD800""#,
            r#""\uDC00""#,
            r#""\xζ""#,
            "a?b:c",
        ] {
            assert!(parse(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn limits_account_for_flat_chains_as_well_as_nested_syntax() {
        for bad in [
            " ".repeat(MAX_BYTES + 1),
            format!("{}true{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH)),
            format!("{}x", "!".repeat(MAX_DEPTH)),
            format!("x{}", ".first()".repeat(MAX_DEPTH)),
            format!("x{}", "[0]".repeat(MAX_DEPTH)),
            format!("x{}", "+1".repeat(MAX_DEPTH)),
            format!("[{}]", "1,".repeat(MAX_NODES)),
            format!("[{}]", "/x/,".repeat(MAX_PATTERNS + 1)),
            format!("/{}/", "x".repeat(MAX_PATTERN_BYTES + 1)),
            "/a{999999}/".to_owned(),
        ] {
            assert!(parse(&bad).is_err(), "failed to limit {} bytes", bad.len());
        }
    }
}
