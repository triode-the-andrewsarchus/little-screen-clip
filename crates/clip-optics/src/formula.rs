//! Bounded numeric expressions for lens profiles, optical fields and dispersion.
use std::{
    cell::RefCell,
    collections::HashMap,
    f64::consts::{E, PI, TAU},
    sync::Arc,
};

const MAX_NODES: usize = 128;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Variable(usize),
    Neg(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    UnaryFn(Fn1, Box<Expr>),
    BinaryFn(Fn2, Box<Expr>, Box<Expr>),
    Clamp(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Clone, Copy, Debug)]
pub enum Fn1 {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Sqrt,
    Abs,
    Exp,
    Ln,
    Log10,
    Floor,
    Ceil,
}

#[derive(Clone, Copy, Debug)]
pub enum Fn2 {
    Min,
    Max,
    Pow,
    Atan2,
}

impl Expr {
    pub fn eval(&self, x: f64) -> f64 {
        self.at(x, 0., 0.)
    }

    /// Evaluates a formula with transverse position and wavelength in nanometers.
    pub fn at(&self, x: f64, y: f64, nm: f64) -> f64 {
        self.evaluate(&[x, y, nm])
    }

    fn evaluate(&self, point: &[f64; 3]) -> f64 {
        match self {
            Self::Num(v) => *v,
            Self::Variable(i) => match i {
                0..=2 => point[*i],
                3 => point[0].hypot(point[1]),
                _ => point[1].atan2(point[0]),
            },
            Self::Neg(a) => -a.evaluate(point),
            Self::Bin(op, a, b) => {
                let (va, vb) = (a.evaluate(point), b.evaluate(point));
                match op {
                    BinOp::Add => va + vb,
                    BinOp::Sub => va - vb,
                    BinOp::Mul => va * vb,
                    BinOp::Div => va / vb,
                    BinOp::Pow => va.powf(vb),
                }
            }
            Self::UnaryFn(f, a) => {
                let v = a.evaluate(point);
                match f {
                    Fn1::Sin => v.sin(),
                    Fn1::Cos => v.cos(),
                    Fn1::Tan => v.tan(),
                    Fn1::Asin => v.asin(),
                    Fn1::Acos => v.acos(),
                    Fn1::Atan => v.atan(),
                    Fn1::Sinh => v.sinh(),
                    Fn1::Cosh => v.cosh(),
                    Fn1::Tanh => v.tanh(),
                    Fn1::Sqrt => v.sqrt(),
                    Fn1::Abs => v.abs(),
                    Fn1::Exp => v.exp(),
                    Fn1::Ln => v.ln(),
                    Fn1::Log10 => v.log10(),
                    Fn1::Floor => v.floor(),
                    Fn1::Ceil => v.ceil(),
                }
            }
            Self::BinaryFn(f, a, b) => {
                let (va, vb) = (a.evaluate(point), b.evaluate(point));
                match f {
                    Fn2::Min => va.min(vb),
                    Fn2::Max => va.max(vb),
                    Fn2::Pow => va.powf(vb),
                    Fn2::Atan2 => va.atan2(vb),
                }
            }
            Self::Clamp(v, lo, hi) => {
                let (vv, vlo, vhi) = (v.evaluate(point), lo.evaluate(point), hi.evaluate(point));
                if vlo <= vhi { vv.clamp(vlo, vhi) } else { vv }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
}

fn number(src: &str, i: &mut usize) -> Result<Tok, String> {
    let bytes = src.as_bytes();
    let start = *i;
    while bytes
        .get(*i)
        .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
    {
        *i += 1;
    }
    if matches!(bytes.get(*i), Some(b'e' | b'E')) {
        *i += 1;
        if matches!(bytes.get(*i), Some(b'+' | b'-')) {
            *i += 1;
        }
        while bytes.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
    }
    let s = &src[start..*i];
    let n: f64 = s.parse().map_err(|_| format!("Bad number '{s}'"))?;
    n.is_finite()
        .then_some(Tok::Num(n))
        .ok_or_else(|| format!("Non-finite number '{s}'"))
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while let Some(&b) = bytes.get(i) {
        let token = match b {
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'/' => Tok::Slash,
            b'^' => Tok::Caret,
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b',' => Tok::Comma,
            b'0'..=b'9' | b'.' => {
                out.push(number(src, &mut i)?);
                continue;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                while bytes
                    .get(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    i += 1;
                }
                out.push(Tok::Ident(src[start..i].to_ascii_lowercase()));
                continue;
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            _ => return Err(format!("Unexpected character '{}'", b as char)),
        };
        out.push(token);
        i += 1;
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    nodes: usize,
    scope: Scope,
}

impl Parser {
    fn bump_node(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            Err("Formula exceeds complexity budget".into())
        } else {
            Ok(())
        }
    }
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn parse_add(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_mul(depth)?;
        while let Some(op) = match self.peek() {
            Some(Tok::Plus) => Some(BinOp::Add),
            Some(Tok::Minus) => Some(BinOp::Sub),
            _ => None,
        } {
            self.pos += 1;
            self.bump_node()?;
            let rhs = self.parse_mul(depth)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_mul(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_unary(depth)?;
        loop {
            let implicit = matches!(self.peek(), Some(Tok::Ident(_) | Tok::LParen));
            let op = match self.peek() {
                Some(Tok::Star) => {
                    self.pos += 1;
                    BinOp::Mul
                }
                Some(Tok::Slash) => {
                    self.pos += 1;
                    BinOp::Div
                }
                _ if implicit => BinOp::Mul,
                _ => break,
            };
            self.bump_node()?;
            let rhs = self.parse_unary(depth)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    // Every descent reaches this point. Only parentheses, function
    // arguments, signs and exponents add nesting. Passing through an
    // operator precedence level consumes no part of the depth budget.
    fn parse_unary(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err("Expression nesting too deep".into());
        }
        match self.peek() {
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_unary(depth + 1)
            }
            Some(Tok::Minus) => {
                self.pos += 1;
                self.bump_node()?;
                Ok(Expr::Neg(Box::new(self.parse_unary(depth + 1)?)))
            }
            _ => self.parse_pow(depth),
        }
    }
    fn parse_pow(&mut self, depth: usize) -> Result<Expr, String> {
        let base = self.parse_primary(depth)?;
        if matches!(self.peek(), Some(Tok::Caret)) {
            self.pos += 1;
            self.bump_node()?;
            let exp = self.parse_unary(depth + 1)?;
            Ok(Expr::Bin(BinOp::Pow, Box::new(base), Box::new(exp)))
        } else {
            Ok(base)
        }
    }
    fn parse_args(
        &mut self,
        expected: usize,
        name: &str,
        depth: usize,
    ) -> Result<Vec<Expr>, String> {
        if !matches!(self.peek(), Some(Tok::LParen)) {
            return Err(format!("Expected '(' after '{name}'"));
        }
        self.pos += 1;
        let mut args = Vec::with_capacity(expected);
        for i in 0..expected {
            if i > 0 {
                if !matches!(self.peek(), Some(Tok::Comma)) {
                    return Err(format!("'{name}' expects {expected} arguments"));
                }
                self.pos += 1;
            }
            args.push(self.parse_add(depth + 1)?);
        }
        if !matches!(self.peek(), Some(Tok::RParen)) {
            return Err(format!("Expected ')' closing '{name}'"));
        }
        self.pos += 1;
        Ok(args)
    }
    fn parse_primary(&mut self, depth: usize) -> Result<Expr, String> {
        match self.toks.get(self.pos).cloned() {
            Some(Tok::Num(v)) => {
                self.bump_node()?;
                self.pos += 1;
                Ok(Expr::Num(v))
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let inner = self.parse_add(depth + 1)?;
                if !matches!(self.peek(), Some(Tok::RParen)) {
                    return Err("Unmatched '('".into());
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(Tok::Ident(name)) => {
                self.bump_node()?;
                self.pos += 1;
                self.identifier(&name, depth)
            }
            Some(other) => Err(format!("Unexpected token {other:?}")),
            None => Err("Empty or incomplete expression".into()),
        }
    }
}

impl Parser {
    fn identifier(&mut self, name: &str, depth: usize) -> Result<Expr, String> {
        let variables = ["x", "y", "nm", "r", "theta"];
        if let Some(i) = variables.iter().position(|v| *v == name)
            && self.scope.allows(i)
        {
            return Ok(Expr::Variable(i));
        }
        if let Some((_, v)) = [("pi", PI), ("tau", TAU), ("e", E)]
            .into_iter()
            .find(|(n, _)| *n == name)
        {
            return Ok(Expr::Num(v));
        }
        use Fn1::*;
        let unary = [
            ("sin", Sin),
            ("cos", Cos),
            ("tan", Tan),
            ("asin", Asin),
            ("acos", Acos),
            ("atan", Atan),
            ("sinh", Sinh),
            ("cosh", Cosh),
            ("tanh", Tanh),
            ("sqrt", Sqrt),
            ("abs", Abs),
            ("exp", Exp),
            ("ln", Ln),
            ("log10", Log10),
            ("floor", Floor),
            ("ceil", Ceil),
        ];
        if let Some((_, f)) = unary.into_iter().find(|(n, _)| *n == name) {
            let [a] = self.arguments(name, depth)?;
            return Ok(Expr::UnaryFn(f, a));
        }
        if name == "clamp" {
            let [v, lo, hi] = self.arguments(name, depth)?;
            return Ok(Expr::Clamp(v, lo, hi));
        }
        let binary = [
            ("min", Fn2::Min),
            ("max", Fn2::Max),
            ("pow", Fn2::Pow),
            ("atan2", Fn2::Atan2),
        ];
        let (_, f) = binary
            .into_iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| format!("Unknown identifier '{name}'"))?;
        let [a, b] = self.arguments(name, depth)?;
        Ok(Expr::BinaryFn(f, a, b))
    }

    fn arguments<const N: usize>(
        &mut self,
        name: &str,
        depth: usize,
    ) -> Result<[Box<Expr>; N], String> {
        let args = self.parse_args(N, name, depth)?;
        let args: [Expr; N] = args
            .try_into()
            .map_err(|_| format!("Expected {N} arguments"))?;
        Ok(args.map(Box::new))
    }
}

/// A one-dimensional profile must never accept a cached expression that
/// requires field coordinates. Keep the names in separate bounded caches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Profile,
    Field,
    Spectrum,
}

impl Scope {
    fn allows(self, variable: usize) -> bool {
        match self {
            Self::Profile => variable == 0,
            Self::Field => true,
            Self::Spectrum => variable == 2,
        }
    }

    pub fn cached(self, src: &str) -> Result<Arc<Expr>, String> {
        type Programs = HashMap<String, Arc<Expr>>;
        thread_local! {
            static CACHE: RefCell<[Programs;3]> = RefCell::new(Default::default());
        }
        CACHE.with(|cache| {
            let cache = &mut cache.borrow_mut()[self as usize];
            if let Some(expr) = cache.get(src) {
                return Ok(expr.clone());
            }
            let expr = Arc::new(parse(src, self)?);
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(src.to_owned(), expr.clone());
            Ok(expr)
        })
    }
}

/// Parses a bounded one-dimensional lens profile.
pub fn parse_expr(src: &str) -> Result<Expr, String> {
    parse(src, Scope::Profile)
}

/// Parses an expression with x, y, r, theta and nm variables.
pub fn parse_field(src: &str) -> Result<Expr, String> {
    parse(src, Scope::Field)
}

fn parse(src: &str, scope: Scope) -> Result<Expr, String> {
    if src.len() > 4096 {
        return Err("Formula exceeds 4096 bytes".into());
    }
    let toks = tokenize(src)?;
    if toks.is_empty() {
        return Err("Formula cannot be empty".into());
    }
    let mut parser = Parser {
        toks,
        pos: 0,
        nodes: 0,
        scope,
    };
    let expr = parser.parse_add(0)?;
    if parser.pos != parser.toks.len() {
        return Err("Unexpected trailing tokens".into());
    }
    Ok(expr)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caches_cannot_leak_coordinates_and_numbers_accept_scientific_notation() {
        let f = Scope::Field.cached("2.5e-4*y+1E+2").unwrap();
        assert_eq!(f.at(0., 4000., 0.), 101.);
        assert!(Scope::Profile.cached("2.5e-4*y+1E+2").is_err());
        assert!(Arc::ptr_eq(
            &f,
            &Scope::Field.cached("2.5e-4*y+1E+2").unwrap()
        ));
        assert!(parse_field("3e+").is_err());
        for name in ["x", "y", "r", "theta"] {
            assert!(Scope::Field.cached(name).is_ok());
            assert!(Scope::Spectrum.cached(name).is_err());
        }
        assert_eq!(
            Scope::Spectrum.cached("nm/2").unwrap().at(0., 0., 550.),
            275.
        );
        assert!(Scope::Profile.cached("nm/2").is_err());
    }
    #[test]
    fn depth_counts_nested_expressions_independently_of_operator_precedence() {
        let f = parse_field("exp(-185*(sqrt((x+0.32)^2+(y+0.23)^2)-0.21)^2)").unwrap();
        assert_eq!(f.at(-0.32, -0.02, 550.), 1.);
        assert_eq!(parse_expr("-2^2+2^3^2").unwrap().eval(0.), 508.);
        for (prefix, suffix) in [("(", ")"), ("sin(", ")"), ("+", ""), ("2^", "")] {
            let input = |n| format!("{}x{}", prefix.repeat(n), suffix.repeat(n));
            assert!(parse_field(&input(MAX_DEPTH)).is_ok());
            assert_eq!(
                parse_field(&input(MAX_DEPTH + 1)).unwrap_err(),
                "Expression nesting too deep"
            );
        }
        assert_eq!(
            parse_expr(&format!("{}1", "x+".repeat(64))).unwrap_err(),
            "Formula exceeds complexity budget"
        );
    }

    #[test]
    fn field_variables_are_scoped_and_resolve_in_physical_units() {
        let e = parse_field("sin(theta)+r+nm/500+atan2(y,x)").unwrap();
        assert!((e.at(3., 4., 500.) - (0.8 + 5. + 1. + 4f64.atan2(3.))).abs() < 1e-12);
        assert!(parse_expr("r").is_err());
        assert!(parse_field(&"x+".repeat(9999)).is_err());
    }
}
