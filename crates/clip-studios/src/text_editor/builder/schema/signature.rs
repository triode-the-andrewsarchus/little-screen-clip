//! A signature consists of authored tokens. Changing the spelling of an
//! operation leaves its arguments, classifier and type syntax alone.
use super::*;

struct Tokens<'a> {
    body: &'a str,
    args: Option<Range<usize>>,
    access: &'static str,
    start: usize,
    end: usize,
    marker: Marker,
}

pub(super) struct Signature {
    pub access: &'static str,
    pub parameters: Option<Range<usize>>,
    pub visibility: Range<usize>,
    pub end: usize,
    pub marker: Marker,
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Debug)]
pub(super) enum Modifier {
    #[default]
    Normal,
    Static,
    Abstract,
}

impl Modifier {
    pub fn token(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Classes, Self::Static) => "$",
            (Classes, Self::Abstract) => "*",
            (Plant, Self::Static) => "{static} ",
            (Plant, Self::Abstract) => "{abstract} ",
            _ => "",
        }
    }
}

pub(super) struct Marker {
    pub kind: Modifier,
    pub span: Range<usize>,
}

impl Marker {
    fn read(lang: Language, s: &str, body: &mut Range<usize>) -> Self {
        let at = if lang == Classes {
            body.end
        } else {
            body.start
        };
        for kind in [Modifier::Static, Modifier::Abstract] {
            let marker = kind.token(lang).trim();
            let text = &s[body.clone()];
            if lang == Classes && text.ends_with(marker) {
                body.end -= marker.len();
                return Self {
                    kind,
                    span: body.end..at,
                };
            }
            if lang == Plant
                && let Some(after) = text.strip_prefix(marker)
            {
                body.start = body.end - after.trim_start().len();
                return Self {
                    kind,
                    span: at..body.start,
                };
            }
        }
        Self {
            kind: Modifier::Normal,
            span: at..at,
        }
    }
}

impl<'a> Tokens<'a> {
    fn read(lang: Language, s: &'a str, mut source: Range<usize>) -> Option<Self> {
        let mut marker = Marker::read(lang, s, &mut source);
        let prefix = source.start;
        let access = ["+", "-", "~", "#"]
            .into_iter()
            .find(|v| s[source.clone()].starts_with(v))
            .unwrap_or("");
        source.start += access.len();
        source = trimmed(s, source);
        if lang == Plant && marker.kind == Modifier::Normal {
            marker = Marker::read(lang, s, &mut source);
        }
        let start = source.start;
        let body = s.get(source)?.trim_end();
        if body.contains(['{', '}']) {
            return None;
        }
        let end = start + body.len();
        let args = if let Some(left) = body.find('(') {
            let right = body.rfind(')')?;
            if right < left {
                return None;
            }
            Some(start + left + 1..start + right)
        } else {
            None
        };
        Some(Self {
            body,
            args,
            access,
            marker,
            start: prefix,
            end,
        })
    }

    fn fields(&self) -> Option<(Range<usize>, Option<Range<usize>>)> {
        let offset = self.end - self.body.len();
        let name_end = self
            .args
            .as_ref()
            .map(|r| r.start - 1 - offset)
            .or_else(|| self.body.find(':'))
            .unwrap_or(self.body.len());
        let head = self.body[..name_end].trim_end();
        let name = head.split_whitespace().next_back()?;
        let prefix = head[..head.len() - name.len()].trim_end();
        let tail = self
            .args
            .as_ref()
            .map(|r| r.end + 1 - offset)
            .unwrap_or(name_end);
        let suffix = self.body[tail..].trim_start();
        let suffix = suffix.strip_prefix(':').unwrap_or(suffix).trim_start();
        if !prefix.is_empty() && !suffix.is_empty() {
            return None;
        }
        let end = offset + head.len();
        let id = end - name.len()..end;
        let ty = if !prefix.is_empty() {
            Some(offset..offset + prefix.len())
        } else if !suffix.is_empty() {
            Some(self.end - suffix.len()..self.end)
        } else {
            None
        };
        edits::identifier(name).then_some((id, ty))
    }
}

impl Member {
    pub(super) fn is_method(&self) -> bool {
        self.signature
            .as_ref()
            .is_some_and(|sig| sig.parameters.is_some())
    }
    pub(super) fn uml(
        lang: Language,
        s: &str,
        source: Range<usize>,
        remove: Option<Range<usize>>,
    ) -> Self {
        let mut member = Self {
            name: s[source.clone()].into(),
            source: source.clone(),
            remove,
            ..Self::default()
        };
        let Some(tokens) = Tokens::read(lang, s, source) else {
            return member;
        };
        let Some((id, ty)) = tokens.fields() else {
            return member;
        };
        member.name = s[id.clone()].to_owned();
        member.kind = ty
            .as_ref()
            .map_or_else(String::new, |r| s[r.clone()].into());
        member.identifier = Some(id);
        member.typed = ty;
        member.signature = Some(Signature {
            marker: tokens.marker,
            visibility: tokens.start..tokens.start + tokens.access.len(),
            parameters: tokens.args,
            access: tokens.access,
            end: tokens.end,
        });
        member
    }

    pub(super) fn display_name(&self) -> String {
        if let Some(sig) = &self.signature {
            let method = if sig.parameters.is_some() { "()" } else { "" };
            let marker = sig.marker.kind.token(Classes);
            return format!("{}{}{method}{marker}", sig.access, self.name);
        }
        if self.badges.is_empty() {
            self.name.clone()
        } else {
            format!("{}  {}", self.badges, self.name)
        }
    }
}
impl Member {
    /// Keep argument names separate from their declared types, accepting
    /// both "item: Order" and "Order item" where they are unambiguous.
    pub(super) fn type_spans(&self, s: &str) -> Vec<Range<usize>> {
        let mut spans: Vec<_> = self.typed.iter().cloned().collect();
        let Some(args) = self
            .signature
            .as_ref()
            .and_then(|sig| sig.parameters.as_ref())
        else {
            return spans;
        };
        let mut at = args.start;
        for arg in s[args.clone()].split(',') {
            let end = at + arg.len();
            let ty = if let Some((_, ty)) = arg.split_once(':') {
                end - ty.len()..end
            } else if let Some((ty, _)) = arg.trim_end().rsplit_once(char::is_whitespace) {
                at..at + ty.len()
            } else {
                at..at
            };
            if !ty.is_empty() {
                spans.push(ty);
            }
            at = end + 1;
        }
        spans
    }
}
