//! Recognize only scalar and zero-based ranges. Other bounds remain
//! editable in Source but survive unrelated edits byte-for-byte.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::text_editor::builder::ports) enum Width {
    Bits(u16),
    Parameter(String),
    Computed,
}
impl Default for Width {
    fn default() -> Self {
        Self::Bits(1)
    }
}

impl Width {
    pub fn label(&self) -> String {
        match self {
            Self::Bits(1) => "Scalar".into(),
            Self::Bits(n) => format!("{n} bits"),
            Self::Parameter(name) => name.clone(),
            Self::Computed => "Custom type".into(),
        }
    }
    fn high(&self) -> Option<String> {
        match self {
            Self::Bits(n) if *n > 0 => Some((n - 1).to_string()),
            Self::Parameter(name) => Some(format!("{name}-1")),
            _ => None,
        }
    }

    fn literal(high: &str) -> Self {
        if let Some(n) = high.parse::<u16>().ok().and_then(|n| n.checked_add(1)) {
            return Self::Bits(n);
        }
        if let Some(name) = high.strip_suffix("-1")
            && simple_identifier(name)
        {
            return Self::Parameter(name.into());
        }
        Self::Computed
    }

    pub fn datatype(&self, base: &str, vhdl: bool, ascending: bool) -> Option<String> {
        let scalar = *self == Self::Bits(1);
        let high = self.high()?;
        if vhdl {
            let numeric =
                base.eq_ignore_ascii_case("signed") || base.eq_ignore_ascii_case("unsigned");
            if scalar && !numeric {
                return Some(base.into());
            }
            let kind = if numeric {
                ""
            } else if base == base.to_ascii_uppercase() {
                "_VECTOR"
            } else {
                "_vector"
            };
            let range = if ascending {
                format!("0 to {high}")
            } else {
                format!("{high} downto 0")
            };
            return Some(format!("{base}{kind}({range})"));
        }
        if scalar {
            return Some(base.into());
        }
        let range = if ascending {
            format!("0:{high}")
        } else {
            format!("{high}:0")
        };
        let pad = if base.is_empty() { "" } else { " " };
        Some(format!("{base}{pad}[{range}]"))
    }
}

fn bounds(raw: &str, vhdl: bool) -> Option<(&str, &str)> {
    if !vhdl {
        return raw.split_once(':');
    }
    let lower = raw.to_ascii_lowercase();
    for word in ["downto", "to"] {
        if let Some(i) = lower.find(word) {
            return Some((&raw[..i], &raw[i + word.len()..]));
        }
    }
    None
}

impl Declaration {
    fn bus<'a>(&self, s: &'a str, vhdl: bool) -> Option<(&'a str, Width, bool)> {
        let ty = &s[self.ty.clone()];
        let (open, close) = if vhdl { ('(', ')') } else { ('[', ']') };
        let (name, value) = ty
            .split_once(open)
            .map_or((ty, None), |(name, v)| (name.trim_end(), Some(v)));
        let lower = name.to_ascii_lowercase();
        let base = if vhdl {
            match lower.as_str() {
                "std_logic" | "std_ulogic" | "bit" if value.is_none() => name,
                "std_logic_vector" | "std_ulogic_vector" | "bit_vector" => &name[..name.len() - 7],
                "signed" | "unsigned" if value.is_some() => name,
                _ => return None,
            }
        } else {
            name
        };
        let Some(value) = value else {
            return Some((base, Width::Bits(1), false));
        };
        let (left, right) = bounds(value.strip_suffix(close)?, vhdl)?;
        let clean = |text: &str| text.split_whitespace().collect::<String>();
        let (left, right) = (clean(left), clean(right));
        let (high, asc) = match (left.as_str(), right.as_str()) {
            (a, "0") => (a, false),
            ("0", b) => (b, true),
            _ => return None,
        };
        Some((base, Width::literal(high), asc))
    }
    pub fn width(&self, s: &str, vhdl: bool) -> Width {
        self.bus(s, vhdl)
            .map_or(Width::Computed, |(_, width, _)| width)
    }
    pub fn resized(&self, s: &str, vhdl: bool, width: &Width) -> Option<String> {
        let (base, old, ascending) = self.bus(s, vhdl)?;
        if old == Width::Computed || old == *width {
            return None;
        }
        let mut new = width.datatype(base, vhdl, ascending)?;
        if self.ty.is_empty() && !new.is_empty() {
            new.push(' ');
        }
        Some(new)
    }
}
