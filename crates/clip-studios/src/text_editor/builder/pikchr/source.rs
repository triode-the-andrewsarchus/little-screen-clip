//! Bind class tokens to worker marks by byte span, never by label or paint order.
use super::*;
use std::collections::HashMap;

pub(super) fn span(t: &Token) -> Range<usize> {
    let (a, b) = t.span();
    a..b
}

fn inches(suffix: &str) -> Option<f32> {
    match suffix {
        "" | "in" => Some(1.),
        "cm" | "mm" | "pc" | "pt" | "px" => Some(engine::atof(&format!("1{suffix}")) as f32),
        _ => None,
    }
}

pub(super) struct Item {
    pub key: Range<usize>,
    pub statement: Range<usize>,
    pub class: Class,
    pub name: Option<String>,
    pub protected: bool,
    pub attrs: Vec<Token>,
    pub bounds: Option<Rect>,
}

impl Element for Item {
    const GRID: f32 = 0.125;
    const UNITS: f32 = engine::UNITS_PER_INCH;
    fn span(&self) -> &Range<usize> {
        &self.key
    }
    fn trace(&self) -> bool {
        self.line()
    }
}

impl Item {
    fn read(tokens: &[Token]) -> Option<Self> {
        let statement = span(tokens.first()?).start..span(tokens.last()?).end;
        let (name, rest) = match tokens {
            [Token::Placename(n), Token::Colon(_), rest @ ..] => (Some(n.text.clone()), rest),
            _ => (None, tokens),
        };
        let key = span(rest.first()?);
        let (class, attrs) = match rest {
            [Token::Classname(k), rest @ ..] => (Class::from_name(&k.text)?, rest),
            [Token::Str(_), ..] => (Class::Text, rest),
            _ => return None,
        };
        Some(Self {
            key,
            statement,
            class,
            name,
            protected: false,
            attrs: attrs.to_vec(),
            bounds: None,
        })
    }

    pub fn line(&self) -> bool {
        self.class.is_line()
    }
    pub fn labels(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.attrs
            .iter()
            .filter(|t| matches!(t, Token::Str(_)))
            .map(span)
    }
    pub fn caption<'a>(&'a self, s: &'a str) -> &'a str {
        self.labels()
            .next()
            .map(|r| &s[r.start + 1..r.end - 1])
            .or(self.name.as_deref())
            .unwrap_or(self.class.name())
    }
    pub fn keyword(&self, keys: &[Kw]) -> Option<usize> {
        self.attrs
            .iter()
            .position(|t| matches!(t,Token::Kw(k,_) if keys.contains(k)))
    }
    pub fn auto(&self) -> bool {
        self.keyword(&[Kw::At, Kw::With, Kw::Same, Kw::From, Kw::To])
            .is_none()
    }
    pub fn anchor(&self, s: &str) -> Option<Point> {
        let i = self.keyword(&[Kw::At])?;
        if self.keyword(&[Kw::With]).is_some() {
            return None;
        }
        self.point(s, i + 1).map(|(p, _)| p)
    }
    // Only a complete literal pair is writable. Protect expressions such as
    // (1,2) + (x,0), "with .w at ..." and unit calculations.
    pub fn point(&self, s: &str, i: usize) -> Option<(Point, usize)> {
        let Token::Lp(open) = self.attrs.get(i)? else {
            return None;
        };
        let end = i
            + 1
            + self.attrs[i + 1..]
                .iter()
                .take(6)
                .position(|t| matches!(t, Token::Rp(_)))?;
        if !self.boundary(end + 1) {
            return None;
        }
        let xy = Point::read(s, open.end..span(&self.attrs[end]).start, inches)?;
        Some((xy, end + 1))
    }
    pub fn waypoints(&self, s: &str) -> Vec<Point> {
        let mut points = Vec::new();
        for (i, t) in self.attrs.iter().enumerate() {
            if matches!(t, Token::Kw(Kw::From | Kw::To, _))
                && let Some((p, _)) = self.point(s, i + 1)
            {
                points.push(p);
            }
        }
        points
    }
    pub fn boundary(&self, i: usize) -> bool {
        matches!(
            self.attrs.get(i),
            None | Some(
                Token::Kw(..)
                    | Token::Str(_)
                    | Token::Larrow(_)
                    | Token::Rarrow(_)
                    | Token::Lrarrow(_)
            )
        )
    }

    pub fn dimension(&self, s: &str, i: usize) -> Option<Dimension> {
        if !self.boundary(i + 2) {
            return None;
        }
        Dimension::read(s, span(self.attrs.get(i + 1)?), inches)
    }

    fn flow_step(&self, i: usize) -> bool {
        self.auto()
            && if i.is_multiple_of(2) {
                !self.line()
            } else {
                matches!(self.class, Class::Line | Class::Arrow)
                    && self.name.is_none()
                    && self.attrs.iter().all(|t| {
                        matches!(
                            t,
                            Token::Str(_)
                                | Token::Num(..)
                                | Token::Placename(_)
                                | Token::Kw(
                                    Kw::Color
                                        | Kw::Dashed
                                        | Kw::Dotted
                                        | Kw::Solid
                                        | Kw::Above
                                        | Kw::Below
                                        | Kw::Thick
                                        | Kw::Thin
                                        | Kw::Bold
                                        | Kw::Italic
                                        | Kw::Center,
                                    _
                                )
                        )
                    })
            }
    }
}

impl Figure {
    pub fn parse(s: &str) -> Result<Box<Self>, String> {
        let clean = s.strip_prefix('\u{feff}').map(|t| format!("   {t}"));
        let data = engine::tokens(clean.as_deref().unwrap_or(s))?;
        if data
            .iter()
            .any(|t| matches!(t, Token::Lb(_) | Token::Rb(_)))
        {
            return Err("Use Source for nested Pikchr blocks.".into());
        }
        let mut items: Vec<_> = data
            .split(|t| matches!(t, Token::Eol(_)))
            .filter_map(Item::read)
            .collect();
        if items.len() > 2048 {
            return Err("This drawing exceeds 2,048 editable objects.".into());
        }
        let mut used: HashMap<&str, usize> = HashMap::new();
        let mut ordinal = false;
        for token in &data {
            match token {
                Token::Placename(t) => *used.entry(&t.text).or_default() += 1,
                Token::Nth(_) | Token::Kw(Kw::Last | Kw::Same, _) => ordinal = true,
                _ => {}
            }
        }
        let mut available = (1..)
            .map(|n| format!("Step{n}"))
            .filter(|id| !used.contains_key(id.as_str()));
        let mut names = Vec::new();
        for item in &mut items {
            item.protected = ordinal
                || item
                    .name
                    .as_deref()
                    .is_some_and(|id| used.get(id) != Some(&1));
            names.push(if item.line() {
                String::new()
            } else {
                item.name
                    .clone()
                    .unwrap_or_else(|| available.next().unwrap())
            });
        }
        names.push(available.next().unwrap());
        let flow =
            items.len() % 2 == 1 && items.iter().enumerate().all(|(i, item)| item.flow_step(i));
        Ok(Box::new(Self {
            items,
            names,
            flow,
            ..Default::default()
        }))
    }
}
