//! Mind maps are ordered trees, not general graphs. The semantic parent
//! determines a drop target. A move carries one complete source subtree.
use super::*;
use canvas::{Pick, View};
use clip_diagrams::diagram::mermaid_source::{self, Model, families::mindmap::*};
use drawing::{Inspector, Surface};
use egui::Pos2;

mod layout;
mod panel;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Tree::read(s)?))
}

const FORMS: &[(&str, &str, &str)] = &[
    ("Text", "", ""),
    ("Round", "(", ")"),
    ("Box", "[", "]"),
    ("Circle", "((", "))"),
    ("Cloud", ")", "("),
    ("Burst", "))", "(("),
    ("Hex", "{{", "}}"),
];

struct Topic {
    name: String,
    id: String,
    parent: Option<usize>,
    children: Vec<usize>,
    form: usize,
    body: Range<usize>,
    text: Option<Range<usize>>,
    branch: Range<usize>,
    indent: String,
    folded: bool,
}

struct Tree {
    topics: Vec<Topic>,
    step: String,
    selected: usize,
    name: String,
    rename: String,
    drag: Option<usize>,
    note: Option<String>,
    reveal: bool,
}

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
        let mut parent = vec![None; nodes.len()];
        let mut lines = statements(s)
            .skip_while(|(t, ..)| t.trim_start_matches('\u{feff}') != "mindmap")
            .skip(1)
            .filter(|(t, ..)| !t.is_empty() && !t.starts_with("%%"))
            .peekable();
        let mut topics = Vec::new();
        for (i, n) in nodes.into_iter().enumerate() {
            let (text, at, line) = lines.next().ok_or("Use one line per mind map topic.")?;
            let mut end = line.end;
            while let Some((_, _, meta)) = lines.next_if(|(t, ..)| t.starts_with("::")) {
                end = meta.end;
            }
            let children = Self::link(&mut parent, i, &n)?;
            let (id, span) = caption(&n, text, at)?;
            topics.push(Topic {
                name: n.descr,
                id,
                parent: parent[i],
                children,
                form: n.node_type as usize,
                body: at..at + text.len(),
                text: span,
                branch: line.start..end,
                indent: s[line.start..at].to_owned(),
                folded: false,
            });
        }
        if lines.next().is_some() {
            return Err("Use one source line for each topic and decoration.".into());
        }
        for i in (1..topics.len()).rev() {
            let j = topics[i].parent.unwrap();
            topics[j].branch.end = topics[j].branch.end.max(topics[i].branch.end);
        }
        Ok(topics)
    }
}

impl Tree {
    fn read(s: &str) -> Result<Self, String> {
        let Model::Mindmap(model) = mermaid_source::parse(s)? else {
            return Err("Expected a mind map.".into());
        };
        if model.nodes.is_empty() || model.nodes.len() > 256 {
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
            selected: 0,
            rename,
            name: String::new(),
            drag: None,
            note: None,
            reveal: false,
        })
    }
    fn select(&mut self, index: usize) {
        self.selected = index;
        self.rename = self.topics[index].name.clone();
        self.note = None;
        let mut ancestor = self.topics[index].parent;
        while let Some(i) = ancestor {
            self.topics[i].folded = false;
            ancestor = self.topics[i].parent;
        }
    }
    fn child_indent(&self, parent: usize) -> String {
        let topic = &self.topics[parent];
        match topic.children.first() {
            Some(&i) => self.topics[i].indent.clone(),
            None => format!("{}{}", topic.indent, self.step),
        }
    }
    fn add(&self, s: &str, view: &mut View, sibling: bool) -> String {
        let anchor = &self.topics[self.selected];
        let indent = if sibling {
            anchor.indent.clone()
        } else {
            self.child_indent(self.selected)
        };
        let position = anchor.branch.end;
        let index = self
            .topics
            .partition_point(|topic| topic.branch.start < position);
        view.focus = Some(index.to_string());
        insert(s, position, &format!("{indent}{}", self.name.trim()))
    }
    fn target(&self, from: usize, to: usize) -> Result<(), &'static str> {
        let moving = &self.topics[from];
        if from == 0 {
            return Err("The central topic is the root. Move a branch instead.");
        }
        if moving.branch.contains(&self.topics[to].branch.start) {
            return Err("A topic cannot move inside its own branch.");
        }
        if moving.parent == Some(to) {
            return Err("This is already the parent. Use Earlier or Later to change branch order.");
        }
        Ok(())
    }
    fn graft(
        &self,
        s: &str,
        from: usize,
        to: usize,
        view: &mut View,
    ) -> Result<String, &'static str> {
        self.target(from, to)?;
        let item = &self.topics[from];
        let span = item.branch.clone();
        let indent = self.child_indent(to);
        let mut body = String::new();
        for line in s[span.clone()].split_inclusive('\n') {
            if line.trim().is_empty() {
                body.push_str(line);
                continue;
            }
            let tail = line
                .strip_prefix(&item.indent)
                .ok_or("Use Source for mixed indentation in this branch.")?;
            body.push_str(&indent);
            body.push_str(tail);
        }
        let mut at = self.topics[to].branch.end;
        let count = self
            .topics
            .iter()
            .filter(|node| node.branch.start < at && !span.contains(&node.branch.start))
            .count();
        if at >= span.end {
            at -= span.len()
        }
        let rest = replace(s, span, "");
        let text = insert(&rest, at, body.trim_end_matches(['\r', '\n']));
        view.focus = Some(count.to_string());
        Ok(text)
    }
    fn neighbor(&self, later: bool) -> Option<usize> {
        let parent = self.topics[self.selected].parent?;
        let siblings = &self.topics[parent].children;
        let pos = siblings.iter().position(|i| *i == self.selected)?;
        siblings
            .get(if later { pos + 1 } else { pos.checked_sub(1)? })
            .copied()
    }
    fn reorder(&self, s: &str, view: &mut View, j: usize) -> String {
        let a = &self.topics[self.selected].branch;
        let b = &self.topics[j].branch;
        let index = if j < self.selected {
            j
        } else {
            self.selected
                + self.topics[j..]
                    .iter()
                    .take_while(|n| b.contains(&n.branch.start))
                    .count()
        };
        view.focus = Some(index.to_string());
        swap(s, [a.clone(), b.clone()])
    }
    fn reshape(&self, s: &str, form: usize) -> String {
        let topic = &self.topics[self.selected];
        let (_, open, close) = FORMS[form];
        replace(
            s,
            topic.body.clone(),
            &format!("{}{open}{}{close}", topic.id, topic.name),
        )
    }
}

fn caption(
    n: &MindmapNodeModel,
    line: &str,
    offset: usize,
) -> Result<(String, Option<Range<usize>>), String> {
    if line.starts_with("::") {
        return Err("A topic decoration needs a preceding topic.".into());
    }
    let (_, open, close) = *FORMS
        .get(n.node_type as usize)
        .ok_or("Unsupported topic shape.")?;
    let id = if open.is_empty() || line.starts_with(open) {
        ""
    } else {
        n.node_id.as_str()
    };
    let content = line
        .strip_prefix(id)
        .and_then(|rest| rest.strip_prefix(open))
        .and_then(|tail| tail.strip_suffix(close))
        .ok_or("Complex topic formatting. Use Source to edit this map.")?;
    let start = offset + id.len() + open.len();
    let range =
        (content == n.descr && !n.descr_is_markdown).then_some(start..start + content.len());
    Ok((id.to_owned(), range))
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) const IDEAS: &str =
        include_str!("../../../../../docs/examples/diagrams/ideas.mermaid");
    fn checked(s: &str) -> Tree {
        let tree = Tree::read(s).unwrap_or_else(|error| panic!("{s}\n{error}"));
        super::super::tests::render(Format::Mermaid, s);
        tree
    }
    #[test]
    fn reparent_preserves_multilevel_branches_decorations_comments_and_endings() {
        let s = "mindmap\r\n  root((Root))\r\n    ab[Alpha]\r\n      ::icon(fa fa-book)\r\n      :::hot\r\n      Child\r\n        Leaf\r\n    %% retained\r\n    Beta\r\n      End\r\n";
        let tree = checked(s);
        let mut view = View::default();
        let after = tree.graft(s, 1, 4, &mut view).unwrap();
        assert_eq!(
            after,
            "mindmap\r\n  root((Root))\r\n    %% retained\r\n    Beta\r\n      End\r\n      ab[Alpha]\r\n        ::icon(fa fa-book)\r\n        :::hot\r\n        Child\r\n          Leaf\r\n"
        );
        let tree = checked(&after);
        assert_eq!(view.focus.as_deref(), Some("3"));
        assert_eq!(tree.topics[3].parent, Some(1));
        assert_eq!(tree.topics[5].parent, Some(4));
        assert!(tree.graft(&after, 1, 4, &mut view).is_err());
        assert!(tree.graft(&after, 0, 1, &mut view).is_err());
        let up = tree.graft(&after, 3, 0, &mut view).unwrap();
        assert!(up.ends_with("    ab[Alpha]\r\n      ::icon(fa fa-book)\r\n      :::hot\r\n      Child\r\n        Leaf\r\n"));
        checked(&up);
    }
    #[test]
    fn all_shapes_keep_ids_and_explicit_title_ranges() {
        let mut tree = checked(IDEAS);
        tree.select(1);
        for form in 0..FORMS.len() {
            let changed = tree.reshape(IDEAS, form);
            let next = checked(&changed);
            assert_eq!(next.topics[1].form, form);
            assert_eq!(next.topics[1].name, "Inspect");
        }
        let topic = &tree.topics[0];
        let renamed = replace(IDEAS, topic.text.clone().unwrap(), "作業");
        assert!(renamed.contains("root((作業))"));
        checked(&renamed);
    }
    #[test]
    fn sibling_reorder_and_insert_work_on_whole_topics() {
        let mut tree = Tree::read(IDEAS).unwrap();
        let mut view = View::default();
        tree.select(1);
        let draft = tree.reorder(IDEAS, &mut view, tree.neighbor(true).unwrap());
        let moved = checked(&draft);
        assert_eq!(moved.topics[1].name, "Edit");
        assert_eq!(moved.topics[5].name, "Preview");
        assert_eq!(view.focus.as_deref(), Some("4"));
        tree.name = "Search".into();
        let next = checked(&tree.add(IDEAS, &mut view, true));
        assert_eq!(next.topics[4].parent, Some(0));
        let next = checked(&tree.add(IDEAS, &mut view, false));
        assert_eq!(next.topics[4].parent, Some(1));
    }
}
