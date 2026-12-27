//! Link heads use a scoped path, optional side and a product on each
//! operator. Multiple painted strokes can share one source location.
use super::{Endpoint, Span};

struct Head<'a> {
    rest: &'a str,
    end: usize,
    prefix: &'a str,
}
type Bundle = (Span, Vec<[Endpoint; 2]>, bool);

impl Head<'_> {
    fn take(&mut self, n: usize) -> Span {
        let start = self.end - self.rest.len();
        self.rest = self.rest[n..].trim_start();
        start..start + n
    }
    fn word(&mut self) -> Option<Span> {
        let n = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
            .unwrap_or(self.rest.len());
        (n > 0).then(|| self.take(n))
    }
    fn endpoint(&mut self) -> Option<Endpoint> {
        let raw = self.rest;
        let mut span = if let Some(bars) = raw.strip_prefix('|') {
            self.take(bars.find('|')? + 2)
        } else {
            self.word()?
        };
        while self.rest.starts_with('.') {
            self.take(1);
            span.end = self.word()?.end;
        }
        let mut local = raw.get(..span.len())?;
        let mut named = String::new();
        if local.starts_with('|') {
            let (_, id) = local.split_once('#')?;
            let (name, child) = id.split_once('|')?;
            named.push_str(name);
            named.push_str(child);
            local = &named;
        }
        if local.len() + self.prefix.len() > 1024 {
            return None;
        }
        if self.rest.starts_with(':') {
            self.take(1);
            self.word()?;
        }
        Some(Endpoint {
            path: format!("{}{local}", self.prefix),
            span,
        })
    }
    fn group(&mut self) -> Option<Vec<Endpoint>> {
        let mut ends = vec![self.endpoint()?];
        while self.rest.starts_with('&') {
            self.take(1);
            if ends.len() == 64 {
                return None;
            }
            ends.push(self.endpoint()?);
        }
        Some(ends)
    }
    fn operator(&mut self) -> Option<Span> {
        let n = self
            .rest
            .find(|c| !"<>-*o+~".contains(c))
            .unwrap_or(self.rest.len());
        self.rest[..n].contains(['-', '~']).then(|| self.take(n))
    }
}

pub(super) fn parse(text: &str, at: usize, prefix: &str) -> Option<Vec<Bundle>> {
    let mut input = Head {
        rest: text,
        end: at + text.len(),
        prefix,
    };
    let mut a = input.group()?;
    let mut result = vec![];
    let mut left = 256;
    while !input.rest.is_empty() {
        let op = input.operator()?;
        let b = input.group()?;
        let count = a.len() * b.len();
        if count > left {
            return None;
        }
        left -= count;
        let mut pairs = Vec::with_capacity(count);
        for from in &a {
            for to in &b {
                pairs.push([from.clone(), to.clone()]);
            }
        }
        result.push((
            op,
            pairs,
            count > 1 || !result.is_empty() || !input.rest.is_empty(),
        ));
        a = b;
    }
    (!result.is_empty()).then_some(result)
}
