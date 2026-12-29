//! A word is always zero extended outside its active width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Word {
    pub raw: u64,
    pub width: u32,
}
impl Default for Word {
    fn default() -> Self {
        Self::new(0, 32)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Op {
    Left,
    Right,
    SignedRight,
    RotateLeft,
    RotateRight,
    Swap,
    Reverse,
    Not,
    Clear,
    Fill,
}

impl Word {
    pub fn new(raw: u64, width: u32) -> Self {
        debug_assert!(matches!(width, 8 | 16 | 24 | 32 | 64));
        Self {
            raw: raw & (u64::MAX >> (64 - width)),
            width,
        }
    }
    pub fn signed(self) -> i64 {
        let pad = 64 - self.width;
        ((self.raw << pad) as i64) >> pad
    }
    pub fn hex(self) -> String {
        format!("0x{:0width$X}", self.raw, width = self.width as usize / 4)
    }
    pub fn active_bytes(self, little: bool) -> Vec<u8> {
        let bytes = if little {
            self.apply(Op::Swap, 0)
        } else {
            self
        }
        .raw
        .to_be_bytes();
        bytes[8 - self.width as usize / 8..].to_vec()
    }
    pub fn bytes(self, little: bool) -> String {
        self.active_bytes(little)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub fn hex_input(self, hex: &str, little: bool) -> Result<Self, String> {
        if hex.contains(['+', '-', '*', '%', '/', '&', '|', '^', '<', '>', ')']) {
            return self.eval(&format!("0x{hex}"));
        }
        if hex.contains(char::is_whitespace) || hex.contains(',') {
            return Self::parse_bytes(&format!("0x{hex}"), little);
        }
        let digits = hex.replace('_', "");
        let raw =
            u64::from_str_radix(&digits, 16).map_err(|_| "Enter up to 16 hex digits after 0x.")?;
        if digits.len() > 16 {
            return Err("Enter up to 16 hex digits after 0x.".into());
        }
        let bytes = digits.len().div_ceil(2);
        let value = if little {
            raw.swap_bytes() >> (8 * (8 - bytes))
        } else {
            raw
        };
        Ok(Self::new(value, self.width))
    }
    pub fn parse_bytes(text: &str, little: bool) -> Result<Self, String> {
        let error = "Enter 1, 2, 3, 4 or 8 hex bytes, such as 00 12 34 FF.";
        let mut digits = String::new();
        for part in text
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '_' | '-'))
            .filter(|s| !s.is_empty())
        {
            let part = part
                .strip_prefix("0x")
                .or_else(|| part.strip_prefix("0X"))
                .unwrap_or(part);
            if part.is_empty()
                || part.len() % 2 != 0
                || !part.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(error.into());
            }
            digits.push_str(part);
        }
        if !matches!(digits.len(), 2 | 4 | 6 | 8 | 16) {
            return Err(error.into());
        }
        let w = Self::new(
            u64::from_str_radix(&digits, 16).map_err(|_| error)?,
            digits.len() as u32 * 4,
        );
        Ok(if little { w.apply(Op::Swap, 0) } else { w })
    }
    pub fn ascii(self) -> String {
        self.raw.to_be_bytes()[8 - self.width as usize / 8..]
            .iter()
            .map(|&b| {
                if (32..127).contains(&b) {
                    b as char
                } else {
                    '·'
                }
            })
            .collect()
    }
    pub fn apply(self, op: Op, count: u32) -> Self {
        let v = self.raw;
        let n = count % self.width;
        let pad = 64 - self.width;
        let raw = match op {
            Op::Left => v.checked_shl(count).unwrap_or(0),
            Op::Right => v.checked_shr(count).unwrap_or(0),
            Op::SignedRight => (self.signed() >> count.min(63)) as u64,
            Op::RotateLeft => (v << n) | (v >> ((self.width - n) % self.width)),
            Op::RotateRight => (v >> n) | (v << ((self.width - n) % self.width)),
            Op::Swap => v.swap_bytes() >> pad,
            Op::Reverse => v.reverse_bits() >> pad,
            Op::Not => !v,
            Op::Clear => 0,
            Op::Fill => u64::MAX,
        };
        Self::new(raw, self.width)
    }

    pub fn eval(self, input: &str) -> Result<Self, String> {
        self.evaluate(input).map(|v| v.0)
    }
    pub fn evaluate(self, input: &str) -> Result<(Self, Option<(bool, bool)>), String> {
        let mut parser = Parser {
            flags: None,
            rest: input.trim(),
            word: self,
        };
        let v = parser.expr(1, 0)?;
        if !parser.rest.trim().is_empty() {
            return Err("Expected an operator or the end of the expression.".into());
        }
        Ok((Self::new(v, self.width), parser.flags))
    }
}

// Precedence climbing keeps repeated binary operators left associative.
struct Parser<'a> {
    rest: &'a str,
    word: Word,
    flags: Option<(bool, bool)>,
}
impl Parser<'_> {
    fn take(&mut self, prefix: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(prefix) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn atom(&mut self, depth: u32) -> Result<u64, String> {
        if self.take("(") {
            let n = self.expr(1, depth + 1)?;
            if !self.take(")") {
                return Err("Missing closing parenthesis.".into());
            }
            return Ok(n);
        }
        if self.take("~") {
            let operand = self.expr(7, depth + 1)?;
            self.flags = None;
            return Ok(Word::new(!operand, self.word.width).raw);
        }
        if self.take("-") {
            let operand = self.expr(7, depth + 1)?;
            return self.binary(0, "-", operand);
        }
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
            .unwrap_or(self.rest.len());
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        let token = token.to_ascii_lowercase();
        if matches!(token.as_str(), "x" | "val" | "this" | "$") {
            return Ok(self.word.raw);
        }
        let (digits, base) = [("0x", 16), ("0b", 2), ("0o", 8)]
            .into_iter()
            .find_map(|(p, b)| token.strip_prefix(p).map(|d| (d, b)))
            .unwrap_or((&token, 10));
        u64::from_str_radix(&digits.replace('_', ""), base)
            .map_err(|_| format!("Expected a base-{base} integer up to 64 bits or x."))
    }
    fn expr(&mut self, min: u8, depth: u32) -> Result<u64, String> {
        if depth > 48 {
            return Err("Too many nested operations.".into());
        }
        let mut a = self.atom(depth)?;
        const OPS: [(&str, u8); 10] = [
            ("|", 1),
            ("^", 2),
            ("&", 3),
            ("<<", 4),
            (">>", 4),
            ("+", 5),
            ("-", 5),
            ("*", 6),
            ("/", 6),
            ("%", 6),
        ];
        while let Some((op, prec)) = OPS
            .into_iter()
            .find(|(op, p)| *p >= min && self.rest.trim_start().starts_with(op))
        {
            self.take(op);
            let b = self.expr(prec + 1, depth + 1)?;
            a = self.binary(a, op, b)?;
        }
        Ok(a)
    }
    fn binary(&mut self, a: u64, op: &str, b: u64) -> Result<u64, String> {
        let left = Word::new(a, self.word.width);
        let count = b.min(64) as u32;
        let b = Word::new(b, self.word.width).raw;
        self.flags = arithmetic_flags(left, Word::new(b, left.width), op);
        let v = match op {
            "<<" => left.apply(Op::Left, count).raw,
            ">>" => left.apply(Op::Right, count).raw,
            "&" => a & b,
            "|" => a | b,
            "^" => a ^ b,
            "+" => a.wrapping_add(b),
            "-" => a.wrapping_sub(b),
            "*" => a.wrapping_mul(b),
            "%" => left.raw.checked_rem(b).ok_or("Modulo by zero.")?,
            "/" => left
                .raw
                .checked_div(b)
                .ok_or("Division by zero at this width.")?,
            _ => unreachable!(),
        };
        Ok(Word::new(v, self.word.width).raw)
    }
}

fn arithmetic_flags(a: Word, b: Word, op: &str) -> Option<(bool, bool)> {
    let (x, y) = (a.signed() as i128, b.signed() as i128);
    let (u, v) = (a.raw as u128, b.raw as u128);
    let limit = 1u128 << a.width;
    let (carry, signed) = match op {
        "+" => (u + v >= limit, x + y),
        "-" => (u < v, x - y),
        "*" => (u * v >= limit, x * y),
        "/" | "%" => (false, 0),
        _ => return None,
    };
    let bound = (limit / 2) as i128;
    Some((carry, !(-bound..bound).contains(&signed)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swapping_preserves_zero_bytes_and_never_reverses_bits() {
        for (width, input, expected) in [
            (8, 0x12, 0x12),
            (16, 0x12, 0x1200),
            (32, 0x12345678, 0x78563412),
            (64, 0x0011223344556677, 0x7766554433221100),
        ] {
            let w = Word::new(input, width);
            let swapped = w.apply(Op::Swap, 1);
            assert_eq!(swapped.raw, expected);
            assert_eq!(swapped.bytes(false), w.bytes(true));
            assert_eq!(swapped.apply(Op::Swap, 1), w);
        }
    }
    #[test]
    fn shifts_and_rotates_respect_active_width() {
        for v in 0..=255u8 {
            let w = Word::new(v.into(), 8);
            for n in 0..=64 {
                assert_eq!(w.apply(Op::RotateLeft, n).raw, v.rotate_left(n) as u64);
                assert_eq!(w.apply(Op::RotateRight, n).raw, v.rotate_right(n) as u64);
                assert_eq!(
                    w.apply(Op::SignedRight, n).signed(),
                    ((v as i8) >> n.min(7)) as i64
                );
            }
        }
        assert_eq!(Word::new(1, 64).apply(Op::Left, 64).raw, 0);
    }
    #[test]
    fn byte_dumps_preserve_width_and_order() {
        let word = Word::new(0x1234ff, 32);
        for le in [true, false] {
            assert_eq!(Word::parse_bytes(&word.bytes(le), le).unwrap(), word);
        }
        assert_eq!(
            Word::parse_bytes("0xff, 0x34, 0x12, 0x00", true).unwrap(),
            word
        );
        assert_eq!(
            Word::parse_bytes("12 34 56", true).unwrap(),
            Word::new(0x563412, 24)
        );
        assert_eq!(
            word.evaluate("0xffffffff + 1").unwrap().1,
            Some((true, false))
        );
        assert_eq!(
            word.evaluate("0x7fffffff + 1").unwrap().1,
            Some((false, true))
        );
        assert_eq!(word.eval("17 % 5").unwrap().raw, 2);
        for invalid in ["", "12 34 56 78 90", "GG", "1 2", "00💡"] {
            assert!(Word::parse_bytes(invalid, false).is_err());
        }
    }
    #[test]
    fn flags_describe_the_outer_operation() {
        let w = Word::new(0, 8);
        assert_eq!(w.evaluate("~(255 + 1)").unwrap().1, None);
        assert_eq!(w.evaluate("-(255 + 1)").unwrap().1, Some((false, false)));
        assert_eq!(w.evaluate("-0x80").unwrap().1, Some((true, true)));
    }
    #[test]
    fn mixed_radix_and_precedence() {
        let w = Word::new(0xab, 8);
        for (expr, v) in [
            ("x & 0xf0 | 0b10", 162),
            ("~(x ^ 0xFF)", 171),
            ("-1 >> 4", 15),
            ("1 << 2 + 1", 8),
            ("0o77 + 1", 64),
            ("8 - 3 - 2", 3),
            ("0xff + 2", 1),
            ("x >> 256", 0),
            ("x >> ~0xff", 0xab),
        ] {
            assert_eq!(w.eval(expr).unwrap().raw, v, "{expr}");
        }
        for invalid in [
            "",
            "0x",
            "1/0",
            "1/(256)",
            "x y",
            "1 +",
            "(12",
            "💡",
            &"~".repeat(1000),
        ] {
            assert!(w.eval(invalid).is_err());
        }
    }
}
