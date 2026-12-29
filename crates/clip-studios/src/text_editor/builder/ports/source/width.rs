//! Keep the authored lower index, range order and surrounding type. A
//! width such as WIDTH downto 0 is resolvable for a decimal default,
//! but remains a custom expression instead of being flattened on edit.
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

struct Bounds<'a> {
    upper: &'a str,
    lower: u16,
    a: Span,
    b: Span,
    split: Span,
    ascending: bool,
}

impl<'a> Bounds<'a> {
    fn read(ty: &'a str, vhdl: bool) -> Option<Self> {
        let (open, close) = if vhdl { ('(', ')') } else { ('[', ']') };
        let start = ty.find(open)? + 1;
        let end = ty.strip_suffix(close)?.len();
        let raw = ty.get(start..end)?;
        let (split, ascending) = if vhdl {
            let lower = raw.to_ascii_lowercase();
            let (i, sep, up) = if let Some(i) = lower.find("downto") {
                (i, "downto", false)
            } else {
                (lower.find(" to ")? + 1, "to", true)
            };
            (start + i..start + i + sep.len(), up)
        } else {
            let (left, right) = raw.split_once(':')?;
            let up = match (left.trim().parse::<u16>(), right.trim().parse::<u16>()) {
                (Ok(a), Ok(b)) => a < b,
                (Ok(_), Err(_)) => true,
                _ => false,
            };
            let at = start + left.len();
            (at..at + 1, up)
        };
        let a = trimmed(ty, start..split.start);
        let b = trimmed(ty, split.end..end);
        let (hi, lo) = if ascending { (&b, &a) } else { (&a, &b) };
        let upper = &ty[hi.clone()];
        let lower = ty[lo.clone()].parse().ok()?;
        Some(Self {
            upper,
            lower,
            a,
            b,
            split,
            ascending,
        })
    }

    fn width(&self) -> Width {
        let value = self.upper.split_whitespace().collect::<String>();
        if let Ok(high) = value.parse::<u16>()
            && let Some(n) = high.checked_sub(self.lower).and_then(|n| n.checked_add(1))
        {
            return Width::Bits(n);
        }
        let suffix = match self.lower {
            0 => "-1".to_string(),
            1 => String::new(),
            n => format!("+{}", n - 1),
        };
        if let Some(name) = value.strip_suffix(&suffix)
            && simple_identifier(name)
        {
            Width::Parameter(name.into())
        } else {
            Width::Computed
        }
    }

    fn resized(&self, ty: &str, width: &Width) -> Option<String> {
        let high = match width {
            Width::Bits(n) => self.lower.checked_add(n.checked_sub(1)?)?.to_string(),
            Width::Parameter(name) => match self.lower {
                0 => format!("{name}-1"),
                1 => name.clone(),
                n => format!("{name}+{}", n - 1),
            },
            Width::Computed => return None,
        };
        let span = if self.ascending {
            self.b.clone()
        } else {
            self.a.clone()
        };
        Some(replace(ty, span, &high))
    }
}

fn base(ty: &str, vhdl: bool) -> Option<&str> {
    let name = ty
        .split_once(if vhdl { '(' } else { '[' })
        .map_or(ty, |(prefix, _)| prefix.trim_end());
    if !vhdl {
        return Some(name);
    }
    let vector = name.len() != ty.len();
    match name.to_ascii_lowercase().as_str() {
        "std_logic" | "std_ulogic" | "bit" if !vector => Some(name),
        "std_logic_vector" | "std_ulogic_vector" | "bit_vector" if vector => {
            Some(&name[..name.len() - 7])
        }
        "signed" | "unsigned" if vector => Some(name),
        _ => None,
    }
}

impl Declaration {
    /// Don't reinterpret a custom range or strand a typed default value.
    pub fn editable_width(&self, s: &str, vhdl: bool) -> bool {
        (self.names.len() == 1 || !self.comments)
            && (!vhdl || self.ty.end == self.span.end)
            && self.width(s, vhdl) != Width::Computed
    }
    pub fn width(&self, s: &str, vhdl: bool) -> Width {
        let ty = &s[self.ty.clone()];
        if base(ty, vhdl).is_none() {
            return Width::Computed;
        }
        if !ty.contains(if vhdl { '(' } else { '[' }) {
            return Width::Bits(1);
        }
        Bounds::read(ty, vhdl).map_or(Width::Computed, |b| b.width())
    }

    pub fn resized(&self, s: &str, vhdl: bool, width: &Width) -> Option<String> {
        let old = self.width(s, vhdl);
        if old == *width || !self.editable_width(s, vhdl) {
            return None;
        }
        let ty = &s[self.ty.clone()];
        if let Some(bounds) = Bounds::read(ty, vhdl)
            && (bounds.lower != 0 || *width != Width::Bits(1))
        {
            return bounds.resized(ty, width);
        }
        let mut new = width.datatype(base(ty, vhdl)?, vhdl, false)?;
        if self.ty.is_empty() && !new.is_empty() {
            new.push(' ');
        }
        Some(new)
    }

    pub fn resolved(&self, s: &str, page: &Page, preview: Option<(usize, u32)>) -> Option<u32> {
        let default = |name: &str| {
            let i = page.parameter(name)?;
            match preview {
                Some((k, value)) if k == i => Some(value),
                _ => page.params[i].number(s),
            }
        };
        match self.width(s, page.vhdl) {
            Width::Bits(n) => Some(u32::from(n)),
            Width::Parameter(name) => default(&name),
            Width::Computed => {
                let b = Bounds::read(&s[self.ty.clone()], page.vhdl)?;
                default(b.upper)?
                    .checked_sub(u32::from(b.lower))?
                    .checked_add(1)
            }
        }
    }

    pub fn reversed(&self, s: &str, vhdl: bool) -> Option<String> {
        let ty = &s[self.ty.clone()];
        let b = Bounds::read(ty, vhdl)?;
        if !self.editable_width(s, vhdl) || ty[b.a.clone()] == ty[b.b.clone()] {
            return None;
        }
        let mut changes = vec![(b.a.clone(), ty[b.b.clone()].into()), (b.b, ty[b.a].into())];
        if vhdl {
            let word = if b.ascending { "downto" } else { "to" };
            let next = if ty[b.split.clone()].starts_with(char::is_uppercase) {
                word.to_ascii_uppercase()
            } else {
                word.to_owned()
            };
            changes.push((b.split, next));
        }
        Some(patches(ty, changes))
    }
}
