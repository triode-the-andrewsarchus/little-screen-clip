//! Only change the source bytes of the clause being edited. Labels can
//! contain braces, comment markers or the name of a layout attribute.
use super::*;

pub(super) struct Authored {
    pub span: Range<usize>,
    pub words: Vec<Range<usize>>,
}

fn direct<'a>(
    rows: &'a [Statement],
    body: &'a Range<usize>,
) -> impl Iterator<Item = &'a Statement> {
    let mut after = body.start;
    rows.iter().filter(move |r| {
        if r.head.start < after || r.head.start >= body.end {
            return false;
        }
        after = r.body.as_ref().map_or(r.head.end, |b| b.end + 1);
        true
    })
}

fn words<'a>(doc: &'a Document, row: &Statement) -> &'a [Range<usize>] {
    let i = doc.words.partition_point(|r| r.start < row.head.start);
    let j = doc.words.partition_point(|r| r.start < row.head.end);
    &doc.words[i..j]
}

fn quoted(s: &str, span: &Range<usize>) -> Option<Range<usize>> {
    let token = &s[span.clone()];
    (span.len() >= 2 && token.starts_with('"') && token.ends_with('"'))
        .then(|| span.start + 1..span.end - 1)
}

pub(super) fn pages(s: &str, doc: &Document, nodes: &[Element]) -> Vec<Page> {
    let Some(v) = &doc.views else { return vec![] };
    direct(&v.rows, &v.body)
        .filter_map(|row| {
            let header = words(doc, row);
            let kind = view_kind(&s[header.first()?.clone()])?;
            let (scope, start) = Scope::parse(s, header, kind, nodes);
            // Even a view without braces owns a position in the native
            // model. Never shift a later page onto that earlier membership.
            let body = row
                .body
                .clone()
                .filter(|_| {
                    header
                        .get(start..)
                        .is_some_and(|tail| tail.iter().all(|r| quoted(s, r).is_some()))
                })
                .unwrap_or(row.head.end..row.head.end);
            let string = |i| header.get(i).and_then(|r| quoted(s, r));
            let mut page = Page {
                scope,
                key: string(start).map_or_else(|| scope.label().into(), |r| s[r].to_owned()),
                head: row.head.clone(),
                body: body.clone(),
                title: string(start + 1),
                direction: None,
                draft: String::new(),
                steps: Vec::new(),
                scene: Scene::Protected(
                    "Check view declarations and element aliases in Source.".into(),
                ),
            };
            for child in direct(&v.rows, &body) {
                page.index_row(s, child, words(doc, child));
            }
            if let Some(span) = &page.title {
                page.draft = s[span.clone()].to_owned();
            }
            Some(page)
        })
        .take(16)
        .collect()
}

impl Scope {
    fn parse(
        s: &str,
        header: &[Range<usize>],
        kind: &'static str,
        nodes: &[Element],
    ) -> (Self, usize) {
        let word = |i| header.get(i).map_or("", |r: &Range<usize>| &s[r.clone()]);
        let has_target = header.len() > 1
            && !matches!(kind, "systemLandscape" | "custom")
            && !word(1).starts_with('"');
        let target = if has_target {
            alias(nodes, word(1))
        } else {
            None
        };
        let mut start = 1 + usize::from(has_target);
        let environment = if kind == "deployment" {
            let name = word(start).trim_matches('"');
            start += 1;
            nodes.iter().position(|n| {
                n.kind == "deploymentEnvironment"
                    && (n.id.as_deref() == Some(name) || n.name == name)
            })
        } else {
            None
        };
        (
            Self {
                kind,
                target,
                environment,
            },
            start,
        )
    }
}

impl Page {
    fn index_row(&mut self, s: &str, row: &Statement, tokens: &[Range<usize>]) {
        let mut step = false;
        for (i, span) in tokens.iter().enumerate() {
            let token = &s[span.clone()];
            let next = tokens.get(i + 1);
            if token.eq_ignore_ascii_case("title") {
                self.title = next.and_then(|r| quoted(s, r));
            } else if token.eq_ignore_ascii_case("autoLayout") {
                let value = next.filter(|r| Self::direction(s, r).is_some());
                self.direction = Some(value.cloned().unwrap_or(span.end..span.end));
            } else if token == "->" && self.scope.kind == "dynamic" {
                step = true;
            }
        }
        if step {
            // A compact line may contain several arrows. Record it once.
            // Sequence::read protects rows that don't match one native step.
            self.steps.push(Authored {
                span: row.head.clone(),
                words: tokens.to_vec(),
            });
        }
    }

    pub(super) fn resolve(
        &mut self,
        s: &str,
        nodes: &[Element],
        links: &[Relation],
        binding: Binding,
    ) {
        self.key = binding.key.clone();
        if self.body.start == self.head.end {
            self.scene =
                Scene::Protected("Wrap this view in braces on a separate line in Source.".into());
            return;
        }
        let scene = if self.scope.kind == "dynamic" {
            dynamic::Sequence::read(s, self, nodes, links, binding).map(Scene::Sequence)
        } else {
            map::Map::read(s, self, nodes, binding).map(|m| Scene::Map(Box::new(m)))
        };
        self.scene = scene.unwrap_or_else(Scene::Protected);
    }

    fn direction(s: &str, span: &Range<usize>) -> Option<&'static str> {
        ["lr", "rl", "tb", "bt"]
            .into_iter()
            .find(|d| s[span.clone()].eq_ignore_ascii_case(d))
    }

    pub(super) fn orientation(&self, s: &str) -> &'static str {
        self.direction
            .as_ref()
            .and_then(|r| Self::direction(s, r))
            .unwrap_or("tb")
    }

    pub(super) fn rename(&self, s: &str) -> String {
        if let Some(span) = &self.title {
            replace(s, span.clone(), &self.draft)
        } else {
            Site::block(s, &self.body).insert(s, &format!("title \"{}\"", self.draft))
        }
    }

    pub(super) fn layout(&self, s: &str, direction: &str) -> String {
        match &self.direction {
            Some(span) if span.is_empty() => replace(s, span.clone(), &format!(" {direction}")),
            Some(span) => replace(s, span.clone(), direction),
            None => Site::block(s, &self.body).insert(s, &format!("autoLayout {direction}")),
        }
    }
}
