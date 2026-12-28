//! Built-ins operate on snapshot values, never on arbitrary user code.
use super::*;

pub(super) fn global(
    engine: &Engine<'_>,
    row: Option<usize>,
    name: &str,
    args: &[V],
) -> Result<V, String> {
    let vault = &engine.vault;
    match (name, args) {
        ("now", []) => Ok(V::Date(engine.now)),
        ("today", []) => dates::midnight(engine.now)
            .map(V::Date)
            .ok_or_else(|| "Invalid local midnight".into()),
        ("date", [V::Date(d)]) => Ok(V::Date(*d)),
        ("date", [v]) => dates::parse(&v.string())
            .map(V::Date)
            .ok_or_else(|| "Invalid date".into()),
        ("duration", [v]) => dates::duration(&v.string())
            .map(V::Span)
            .ok_or_else(|| "Invalid duration".into()),
        ("random", []) => Ok(V::Num(fastrand::f64())),
        ("number", [v]) => V::number(v.numeric()?),
        ("list", [v @ V::List(_)]) => Ok(v.clone()),
        ("list", [v]) => Ok(V::list(vec![v.clone()])),
        ("file", [v]) => Ok(vault.lookup(row, v)),
        ("link", [v] | [v, _]) => {
            let path = match v {
                V::Link(link) | V::Url(link) => link.target.to_string(),
                _ => v.string(),
            };
            Ok(vault.link(row, &path, args.get(1).map(V::string)))
        }
        _ => other_global(name, args),
    }
}

fn other_global(name: &str, args: &[V]) -> Result<V, String> {
    match (name, args) {
        ("max" | "min", [_, ..]) => {
            let numbers = args.iter().map(V::numeric).collect::<Result<Vec<_>, _>>()?;
            let op = if name == "min" { f64::min } else { f64::max };
            V::number(numbers.into_iter().reduce(op).ok_or("Missing number")?)
        }
        ("escapeHTML", [v]) => Ok(V::text(
            v.string()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;"),
        )),
        // The native reader displays these values as inert text. Producing a
        // value never enables HTML execution or loads an untrusted URL.
        ("html", [v]) => Ok(V::Display("html", v.string().into())),
        ("icon", [v]) => Ok(V::Display("icon", v.string().into())),
        ("image", [V::Link(link) | V::Url(link)]) => Ok(V::Display("image", link.target.clone())),
        ("image", [v]) => Ok(V::Display("image", v.string().into())),
        _ => Err(format!("Unknown function or invalid arguments to {name}()")),
    }
}

pub(super) fn method(engine: &Engine<'_>, value: &V, name: &str, args: &[V]) -> Result<V, String> {
    match (name, args) {
        ("isEmpty", []) => return Ok(V::Bool(value.empty())),
        ("isTruthy", []) => return Ok(V::Bool(value.truthy())),
        ("isType", [t]) => return Ok(V::Bool(value.kind().eq_ignore_ascii_case(&t.string()))),
        ("toString", []) => return Ok(V::text(value.string())),
        _ => {}
    }
    match value {
        V::Text(s) => strings::method(s, name, args),
        V::Num(x) => number(*x, name, args),
        V::Date(d) => date(*d, engine.now, name, args),
        V::List(a) => list(a, name, args),
        V::Obj(o) => match (name, args) {
            ("keys", []) => Ok(V::list(o.keys().map(|k| V::text(k.as_str())).collect())),
            ("values", []) => Ok(V::list(o.values().cloned().collect())),
            _ => Err(format!("Invalid object method {name}()")),
        },
        V::Url(link) => strings::method(&link.target, name, args),
        V::File(id, _) => engine.vault.method(*id, name, args),
        V::Link(link) => match (name, args) {
            ("asFile", []) => Ok(engine.vault.lookup(None, value)),
            ("linksTo", [_]) => link.file.map_or(Ok(V::Bool(false)), |id| {
                engine.vault.method(id, "hasLink", args)
            }),
            _ => Err(format!("Invalid link method {name}()")),
        },
        V::Pattern(re, _) if name == "matches" && args.len() == 1 => {
            Ok(V::Bool(re.is_match(&args[0].string())))
        }
        V::Null if nullable(name) => Ok(V::Null),
        _ => Err(format!("Invalid {} method {name}()", value.kind())),
    }
}

fn nullable(name: &str) -> bool {
    // Missing optional metadata propagates through a chain, while typos or
    // uninstalled plugin functions must not silently select a set of rows.
    matches!(
        name,
        "contains"
            | "containsAny"
            | "containsAll"
            | "endsWith"
            | "startsWith"
            | "lower"
            | "replace"
            | "repeat"
            | "reverse"
            | "slice"
            | "split"
            | "title"
            | "trim"
            | "abs"
            | "ceil"
            | "floor"
            | "round"
            | "toFixed"
            | "filter"
            | "flat"
            | "join"
            | "map"
            | "reduce"
            | "sort"
            | "unique"
            | "asFile"
            | "linksTo"
            | "hasLink"
            | "hasProperty"
            | "hasTag"
            | "inFolder"
            | "asLink"
            | "keys"
            | "values"
            | "date"
            | "time"
            | "format"
            | "relative"
            | "matches"
            | "mean"
            | "sum"
            | "min"
            | "max"
    )
}

fn date(d: dates::Date, now: dates::Date, name: &str, args: &[V]) -> Result<V, String> {
    match (name, args) {
        ("date", []) => dates::midnight(d)
            .map(V::Date)
            .ok_or_else(|| "Invalid midnight".into()),
        ("format", [fmt]) => dates::format(d, &fmt.string()).map(V::text),
        ("time", []) => dates::format(d, "HH:mm:ss").map(V::text),
        ("relative", []) => Ok(V::text(dates::relative(d, now))),
        _ => Err(format!(
            "Unknown date method or invalid arguments to {name}()"
        )),
    }
}

fn number(n: f64, name: &str, args: &[V]) -> Result<V, String> {
    match (name, args) {
        ("abs", []) => V::number(n.abs()),
        ("ceil", []) => V::number(n.ceil()),
        ("floor", []) => V::number(n.floor()),
        ("round", [] | [_]) => {
            let places = args.first().map(V::numeric).transpose()?.unwrap_or(0.);
            let power = 10f64.powi(places.clamp(-100., 100.) as i32);
            let scaled = n * power;
            V::number(if scaled.is_finite() {
                (scaled + 0.5).floor() / power
            } else {
                n
            })
        }
        ("toFixed", [] | [_]) => {
            let places = args.first().map(V::numeric).transpose()?.unwrap_or(0.);
            if !(0.0..=100.).contains(&places) {
                return Err("Invalid precision".into());
            }
            let digits = places as usize;
            Ok(V::text(format!("{n:.digits$}")))
        }
        _ => Err(format!(
            "Unknown number method or invalid arguments to {name}()"
        )),
    }
}

pub(super) fn range(len: usize, args: &[V]) -> Result<std::ops::Range<usize>, String> {
    let index = |arg: &V| -> Result<usize, String> {
        let n = arg.numeric()?.trunc();
        Ok(if n < 0. {
            (len as f64 + n).max(0.) as usize
        } else {
            (n as usize).min(len)
        })
    };
    let start = index(&args[0])?;
    let end = args.get(1).map(index).transpose()?.unwrap_or(len);
    Ok(start..end.max(start))
}

pub(super) fn contains(
    name: &str,
    args: &[V],
    mut check: impl FnMut(&V) -> bool,
) -> Result<V, String> {
    match name {
        "contains" if args.len() == 1 => Ok(V::Bool(check(&args[0]))),
        "containsAll" => Ok(V::Bool(args.iter().all(check))),
        "containsAny" => Ok(V::Bool(args.iter().any(check))),
        _ => Err("contains() expects one argument".into()),
    }
}

fn list(items: &[V], name: &str, args: &[V]) -> Result<V, String> {
    let mut out = Vec::new();
    match (name, args) {
        ("contains" | "containsAll" | "containsAny", _) => {
            return contains(name, args, |v| items.iter().any(|x| x.same(v)));
        }
        ("flat", []) => {
            for item in items {
                match item {
                    V::List(values) => out.extend_from_slice(values),
                    _ => out.push(item.clone()),
                }
            }
        }
        ("slice", [_] | [_, _]) => out.extend_from_slice(&items[range(items.len(), args)?]),
        ("reverse", []) => out.extend(items.iter().rev().cloned()),
        ("sort", []) => {
            out = items.to_vec();
            out.sort_by(V::compare);
        }
        ("unique", []) => out = unique(items),
        ("join", [] | [_]) => {
            let sep = args.first().map_or_else(|| ",".into(), V::string);
            strings::check(items.len().saturating_sub(1).saturating_mul(sep.len()))?;
            return Ok(V::text(
                items.iter().map(V::string).collect::<Vec<_>>().join(&sep),
            ));
        }
        ("mean" | "sum" | "min" | "max" | "median" | "stddev", []) => {
            return summary::numeric(name, items);
        }
        _ => {
            return Err(format!(
                "Unknown list method or invalid arguments to {name}()"
            ));
        }
    }
    Ok(V::list(out))
}

pub(super) fn unique(items: &[V]) -> Vec<V> {
    let mut order: Vec<_> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[a].compare(&items[b]));
    order.dedup_by(|a, b| items[*a].same(&items[*b]));
    order.sort_unstable();
    order.into_iter().map(|i| items[i].clone()).collect()
}
