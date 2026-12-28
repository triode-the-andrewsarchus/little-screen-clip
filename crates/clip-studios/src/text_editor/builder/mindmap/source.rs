//! Bind the native semantic model to exact statement and decoration spans.
//! A rich label can move with a branch without being rewritten as plain text.
use super::*;

impl Topic {
    fn link(
        parents: &mut [Option<usize>],
        i: usize,
        topic: &MindmapNodeModel,
    ) -> Result<Vec<usize>, String> {
        if topic.id as usize != i || (i != 0 && parents[i].is_none()) {
            return Err("This mind map contains an unsupported group.".into());
        }
        topic
            .children
            .iter()
            .map(|&child| {
                let child = child as usize;
                let slot = parents.get_mut(child).ok_or("Missing topic.")?;
                if child <= i || slot.replace(i).is_some() {
                    return Err("Topics need a single earlier parent.".into());
                }
                Ok(child)
            })
            .collect()
    }

    fn index(s: &str, nodes: Vec<MindmapNodeModel>) -> Result<Vec<Self>, String> {
        let (_, header) = mermaid_header(s).ok_or("Missing mind map header.")?;
        let mut parent = vec![None; nodes.len()];
        let mut lines = statements(s)
            .filter(|(t, _, line)| {
                line.start >= header.end && !t.is_empty() && !t.starts_with("%%")
            })
            .peekable();
        let mut topics: Vec<Self> = Vec::new();
        for (i, n) in nodes.into_iter().enumerate() {
            let (text, at, line) = lines.next().ok_or("Use one line per mind map topic.")?;
            let mut end = line.end;
            while let Some((_, _, meta)) = lines.next_if(|(t, ..)| t.starts_with("::")) {
                end = meta.end;
            }
            let children = Self::link(&mut parent, i, &n)?;
            let label = Caption::read(&n, text, at)?;
            let (depth, ink) = match parent[i] {
                None => (0, 0),
                Some(0) => {
                    let ordinal = topics[0]
                        .children
                        .iter()
                        .position(|&child| child == i)
                        .ok_or("Missing central branch.")?;
                    (1, ordinal + 1)
                }
                Some(j) => (topics[j].depth + 1, topics[j].ink),
            };
            topics.push(Topic {
                name: n.descr,
                id: label.id,
                parent: parent[i],
                children,
                depth,
                ink,
                form: n.node_type as usize,
                body: label.body,
                payload: label.payload,
                text: label.text,
                branch: line.start..end,
                end: i + 1,
                indent: s[line.start..at].to_owned(),
                icon: n.icon,
                class: n.class,
                folded: false,
            });
        }
        if lines.next().is_some() {
            return Err("Use one source line for each topic and decoration.".into());
        }
        for i in (1..topics.len()).rev() {
            let j = topics[i].parent.unwrap();
            topics[j].branch.end = topics[j].branch.end.max(topics[i].branch.end);
            topics[j].end = topics[j].end.max(topics[i].end);
        }
        Ok(topics)
    }
}

impl Tree {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let Model::Mindmap(model) = mermaid_source::parse(s)? else {
            return Err("Expected a mind map.".into());
        };
        if model.nodes.is_empty() || model.nodes.len() > LIMIT {
            return Err("The mind map needs one root and supports up to 256 topics.".into());
        }
        let topics = Topic::index(s, model.nodes)?;
        let step = topics
            .get(1)
            .and_then(|n| n.indent.strip_prefix(&topics[0].indent))
            .filter(|s| !s.is_empty())
            .unwrap_or("  ")
            .to_owned();
        let rename = topics[0].name.clone();
        Ok(Self {
            topics,
            step,
            rename,
            follow: true,
            ..Default::default()
        })
    }
}

struct Caption {
    id: String,
    body: Range<usize>,
    payload: Range<usize>,
    text: Option<Range<usize>>,
}

impl Caption {
    fn read(n: &MindmapNodeModel, raw: &str, offset: usize) -> Result<Self, String> {
        if raw.starts_with("::") || n.descr.contains(['\r', '\n']) {
            return Err("Use one line per topic, with decorations on following lines.".into());
        }
        let (_, open, close) = *FORMS
            .get(n.node_type as usize)
            .ok_or("Unsupported topic shape.")?;
        let line = declaration(raw);
        let title = if open.is_empty() {
            0
        } else {
            line.find(['(', ')', '[', '{', '}'])
                .ok_or("Missing topic shape.")?
        };
        let inside = line[title..]
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
            .ok_or("Use Source for this topic delimiter.")?;
        let start = offset + title + open.len();
        let payload = start..start + inside.len();
        let text = if n.descr_is_markdown || n.descr.contains("%%") {
            None
        } else if inside == n.descr {
            Some(payload.clone())
        } else if inside.strip_prefix('"').and_then(|v| v.strip_suffix('"'))
            == Some(n.descr.as_str())
        {
            Some(payload.start + 1..payload.end - 1)
        } else {
            None
        };
        Ok(Self {
            id: line[..title].to_owned(),
            body: offset..offset + line.len(),
            payload,
            text,
        })
    }
}

/// Keep the entire trailing comment, including authored spacing. Percent
/// signs inside a quoted value are part of the payload.
fn declaration(line: &str) -> &str {
    let mut quoted = false;
    for (i, ch) in line.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == '%' && !quoted && line[i..].starts_with("%%") {
            return line[..i].trim_end();
        }
    }
    line
}
