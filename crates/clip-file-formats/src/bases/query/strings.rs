use super::*;

pub(super) fn check(size: usize) -> Result<(), String> {
    if size > MAX_BYTES {
        Err("String result exceeds 64 KiB".into())
    } else {
        Ok(())
    }
}

pub(super) fn method(s: &str, name: &str, args: &[V]) -> Result<V, String> {
    let text = match (name, args) {
        ("contains" | "containsAny" | "containsAll", _) => {
            return functions::contains(name, args, |v| s.contains(&v.string()));
        }
        ("startsWith", [v]) => return Ok(V::Bool(s.starts_with(&v.string()))),
        ("endsWith", [v]) => return Ok(V::Bool(s.ends_with(&v.string()))),
        ("lower", []) => s.to_lowercase(),
        ("trim", []) => s.trim().to_owned(),
        ("reverse", []) => s.chars().rev().collect(),
        ("title", []) => title(s),
        ("slice", [_] | [_, _]) => {
            let utf16 = s.encode_utf16().collect::<Vec<_>>();
            String::from_utf16_lossy(&utf16[functions::range(utf16.len(), args)?])
        }
        ("repeat", [n]) => {
            let n = n.numeric()?.trunc();
            if !(0.0..=65536.).contains(&n) {
                return Err("Invalid repeat count".into());
            }
            check(s.len().saturating_mul(n as usize))?;
            s.repeat(n as usize)
        }
        ("replace", [pattern, rep]) => replace(s, pattern, &rep.string())?,
        ("split", [_] | [_, _]) => return split(s, &args[0], args.get(1)),
        _ => return Err(format!("Invalid string method or arguments to {name}()")),
    };
    check(text.len())?;
    Ok(V::text(text))
}

fn title(s: &str) -> String {
    let mut start = true;
    let mut result = String::new();
    for c in s.chars() {
        if start {
            result.extend(c.to_uppercase())
        } else {
            result.extend(c.to_lowercase())
        }
        start = c.is_whitespace();
    }
    result
}

fn split(s: &str, pattern: &V, limit: Option<&V>) -> Result<V, String> {
    const MAX_PARTS: usize = 4096;
    let n = limit
        .map(V::numeric)
        .transpose()?
        .map_or(MAX_PARTS + 1, |v| v as usize)
        .min(MAX_PARTS + 1);
    let parts: Vec<_> = match pattern {
        V::Pattern(re, _) => re.split(s).take(n).map(V::text).collect(),
        V::Text(t) if t.is_empty() => s.chars().take(n).map(|c| V::text(c.to_string())).collect(),
        _ => s.split(&pattern.string()).take(n).map(V::text).collect(),
    };
    if parts.len() > MAX_PARTS {
        return Err("Too many split results".into());
    }
    Ok(V::list(parts))
}

fn replace(s: &str, pattern: &V, rep: &str) -> Result<String, String> {
    let V::Pattern(re, global) = pattern else {
        let pat = pattern.string();
        let count = s.matches(&pat).count();
        check(
            s.len()
                .saturating_add(count.saturating_mul(rep.len().saturating_sub(pat.len()))),
        )?;
        return Ok(s.replace(&pat, rep));
    };
    let mut text = String::new();
    let mut last = 0;
    let mut remaining = MAX_BYTES * 4;
    for captures in re.captures_iter(s) {
        remaining = remaining
            .checked_sub(rep.len() + 1)
            .ok_or("Excessive replacement work")?;
        let found = captures.get(0).ok_or("Missing whole match")?;
        text.push_str(&s[last..found.start()]);
        expand(&mut text, &captures, rep)?;
        last = found.end();
        if !global {
            break;
        }
    }
    text.push_str(&s[last..]);
    Ok(text)
}

// Check the growing output between individual capture substitutions.
fn expand(out: &mut String, captures: &regex::Captures<'_>, mut rep: &str) -> Result<(), String> {
    while let Some((literal, rest)) = rep.split_once('$') {
        out.push_str(literal);
        if let Some(s) = rest.strip_prefix('$') {
            out.push('$');
            rep = s;
        } else if let Some(s) = rest.strip_prefix('&') {
            out.push_str(&captures[0]);
            rep = s;
        } else {
            let digits = rest.bytes().take(2).take_while(u8::is_ascii_digit).count();
            if let Ok(i) = rest[..digits].parse::<usize>()
                && i > 0
                && i < captures.len()
            {
                if let Some(m) = captures.get(i) {
                    out.push_str(m.as_str())
                }
                rep = &rest[digits..];
            } else {
                out.push('$');
                rep = rest;
            }
        }
        check(out.len())?;
    }
    out.push_str(rep);
    check(out.len())
}
