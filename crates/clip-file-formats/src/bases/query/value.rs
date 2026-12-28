//! Query values stay typed until the sheet is rendered. File references are
//! indexes into an immutable snapshot and carry no filesystem capabilities.
use super::{
    dates::{Date, Duration},
    *,
};
use std::{cmp::Ordering, rc::Rc};

#[derive(Clone, Debug)]
pub(super) struct Link {
    pub target: Rc<str>,
    pub label: Rc<str>,
    pub file: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub(super) enum V {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Text(Rc<str>),
    List(Rc<[V]>),
    Obj(Rc<BTreeMap<String, V>>),
    Date(Date),
    Span(Duration),
    File(usize, Rc<str>),
    Link(Link),
    Url(Link),
    Pattern(Rc<regex::Regex>, bool),
    Display(&'static str, Rc<str>),
}

impl V {
    pub fn text(s: impl Into<Rc<str>>) -> Self {
        Self::Text(s.into())
    }
    pub fn list(values: Vec<V>) -> Self {
        Self::List(values.into())
    }

    pub fn number(n: f64) -> Result<Self, String> {
        n.is_finite()
            .then_some(Self::Num(n))
            .ok_or_else(|| "Non-finite arithmetic result".into())
    }
    pub fn numeric(&self) -> Result<f64, String> {
        match self {
            Self::Num(n) => Ok(*n),
            Self::Bool(v) => Ok(f64::from(u8::from(*v))),
            Self::Date(d) => Ok(d.timestamp_millis() as f64),
            Self::Span(s) => Ok(s.millis()),
            Self::Text(t) => t
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| "Invalid numeric string".into()),
            _ => Err(format!("Expected a number, got {}", self.kind())),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Num(_) => "number",
            Self::Text(_) => "string",
            Self::List(_) => "list",
            Self::Obj(_) => "object",
            Self::Date(_) => "date",
            Self::Span(_) => "duration",
            Self::File(..) => "file",
            Self::Link(_) => "link",
            Self::Url(_) => "url",
            Self::Pattern(..) => "regexp",
            Self::Display(kind, _) => kind,
        }
    }
    pub fn empty(&self) -> bool {
        match self {
            Self::Null => true,
            Self::Text(s) => s.is_empty(),
            Self::List(a) => a.is_empty(),
            Self::Obj(o) => o.is_empty(),
            _ => false,
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Num(n) => *n != 0.,
            _ => !self.empty(),
        }
    }
    pub fn string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => n.to_string(),
            Self::File(_, s) | Self::Text(s) | Self::Display(_, s) => s.to_string(),
            Self::List(a) => a.iter().map(V::string).collect::<Vec<_>>().join(", "),
            Self::Obj(map) => map
                .iter()
                .map(|(k, v)| format!("{k}: {}", v.string()))
                .collect::<Vec<_>>()
                .join(", "),
            Self::Date(d) => d
                .format(if d.time() == chrono::NaiveTime::MIN {
                    "%Y-%m-%d"
                } else {
                    "%Y-%m-%d %H:%M:%S"
                })
                .to_string(),
            Self::Span(d) => d.to_string(),
            Self::Link(link) | Self::Url(link) => link.label.to_string(),
            Self::Pattern(re, _) => format!("/{re}/"),
        }
    }
    pub fn cell(&self) -> String {
        let mut s = self.string();
        if s.len() > 512 {
            s.truncate(s.floor_char_boundary(509));
            s.push('…');
        }
        s
    }
    pub fn id(&self) -> Option<usize> {
        match self {
            Self::File(id, _) => Some(*id),
            Self::Link(link) => link.file,
            _ => None,
        }
    }

    /// Charge the expanded size, so sharing a list many times cannot lead to
    /// unbounded formatting work or an exponential intermediate result.
    pub fn cost(&self) -> Result<usize, String> {
        fn sum(mut values: impl Iterator<Item = Result<usize, String>>) -> Result<usize, String> {
            values.try_fold(16usize, |size, n| {
                let new = size + n?;
                if new > MAX_VALUE {
                    Err("Query collection is too large".into())
                } else {
                    Ok(new)
                }
            })
        }
        match self {
            Self::Text(s) | Self::Display(_, s) | Self::File(_, s) => Ok(16 + s.len()),
            Self::Link(l) | Self::Url(l) => Ok(16 + l.target.len() + l.label.len()),
            Self::List(list) => sum(list.iter().map(V::cost)),
            Self::Obj(o) => sum(o.iter().map(|(k, v)| Ok(k.len() + v.cost()?))),
            Self::Pattern(re, _) => Ok(32 + re.as_str().len()),
            _ => Ok(32),
        }
    }
    pub fn compare(&self, rhs: &Self) -> Ordering {
        use V::*;
        match (self, rhs) {
            (Num(a), Num(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (Bool(a), Bool(b)) => a.cmp(b),
            (Text(a), Text(b)) => a.cmp(b),
            (Date(a), Date(b)) => a.cmp(b),
            (Span(a), Span(b)) => a.millis().total_cmp(&b.millis()),
            (Null, Null) => Ordering::Equal,
            (Null, _) => Ordering::Less,
            (_, Null) => Ordering::Greater,
            (Link(a), Link(b)) | (Url(a), Url(b)) => a.target.cmp(&b.target),
            _ => self
                .kind()
                .cmp(rhs.kind())
                .then_with(|| self.string().cmp(&rhs.string())),
        }
    }
    pub fn same(&self, rhs: &Self) -> bool {
        if let (Some(a), Some(b)) = (self.id(), rhs.id()) {
            return a == b;
        }
        match (self, rhs) {
            (Self::List(a), Self::List(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.same(y))
            }
            (Self::Obj(a), Self::Obj(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|x| x.same(v)))
            }
            _ => self.compare(rhs).is_eq(),
        }
    }
}

pub(super) fn binary(a: V, op: &str, b: V) -> Result<V, String> {
    let value = match op {
        "==" => V::Bool(a.same(&b)),
        "!=" => V::Bool(!a.same(&b)),
        ">" | ">=" | "<" | "<=" => V::Bool(comparison(&a, op, &b)),
        "+" if matches!(a, V::Text(_)) && !matches!(b, V::Date(_)) => {
            V::text(a.string() + &b.string())
        }
        "+" if matches!(b, V::Text(_)) && !matches!(a, V::Date(_)) => {
            V::text(a.string() + &b.string())
        }
        _ if matches!(a, V::Null) || matches!(b, V::Null) => V::Null,
        _ => return arithmetic(a, op, b),
    };
    Ok(value)
}

fn comparison(a: &V, op: &str, b: &V) -> bool {
    if a.kind() != b.kind() || matches!(a, V::Null) {
        return false;
    }
    let order = a.compare(b);
    match op {
        ">" => order.is_gt(),
        ">=" => order.is_ge(),
        "<" => order.is_lt(),
        _ => order.is_le(),
    }
}

fn arithmetic(a: V, op: &str, b: V) -> Result<V, String> {
    use V::*;
    match (a, op, b) {
        (Date(x), "-", Date(y)) => Ok(Span(Duration::from_millis((x - y).num_milliseconds()))),
        (Date(x), "+" | "-", rhs) => {
            let delta = match rhs {
                Span(d) => Some(d),
                Text(t) => dates::duration(&t),
                _ => None,
            }
            .ok_or("Expected a date duration")?;
            let delta = if op == "-" {
                delta.scale(-1.).ok_or("Invalid duration")?
            } else {
                delta
            };
            dates::shift(x, delta)
                .map(Date)
                .ok_or_else(|| "Date outside supported range".into())
        }
        (Span(x), "+" | "-", Span(y)) => {
            let rhs = if op == "-" {
                y.scale(-1.).ok_or("Invalid duration")?
            } else {
                y
            };
            x.add(rhs)
                .map(Span)
                .ok_or_else(|| "Duration out of bounds".into())
        }
        (Span(x), "*" | "/", Num(n)) => x
            .scale(if op == "*" { n } else { 1. / n })
            .map(Span)
            .ok_or_else(|| "Invalid duration factor".into()),
        (Span(x), "/", Span(y)) => V::number(x.millis() / y.millis()),
        (Num(x), _, Num(y)) => V::number(match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            "%" => x % y,
            _ => return Err(format!("Unknown operator {op}")),
        }),
        (x, _, y) => Err(format!(
            "Cannot apply {op} to {} and {}",
            x.kind(),
            y.kind()
        )),
    }
}
