//! A static sheet of authored animation steps. Lay out a view only once, so
//! adding an element never moves the ones visible in the previous step.
use super::{
    super::{MAX_SVG, compose_metric, svg_document, svg_viewbox},
    ViewProperties, titled_page,
};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};
use structurizr_core::{ElementId, Model, deployment::DeploymentElement};

pub(super) type Names = HashMap<String, ElementId>;
type Elements = HashSet<ElementId>;

pub(super) struct Pages {
    views: Vec<String>,
    frames: Vec<String>,
    common_steps: Option<usize>,
    extra: usize,
    bytes: usize,
    omitted: bool,
}

impl Pages {
    pub(super) fn new(count: usize) -> Self {
        Self {
            views: Vec::new(),
            frames: Vec::new(),
            common_steps: None,
            extra: 16 - count,
            bytes: 0,
            omitted: false,
        }
    }

    pub(super) fn add(
        &mut self,
        model: &Model,
        names: &Names,
        view: &ViewProperties,
        svg: String,
    ) -> Result<(), String> {
        let title = view.title.as_deref().unwrap_or(&view.key);
        let page = titled_page(&svg, title)?;
        self.bytes += page.len();
        if self.bytes > MAX_SVG {
            return Err("Structurizr generated SVG exceeds the preview budget".into());
        }
        let count = view.animation.len();
        let steps = (count > 0 && count <= self.extra + 1 && page.len() * count <= MAX_SVG)
            .then(|| sequence(model, names, view, &svg))
            .flatten();
        let group = steps.as_ref().map_or(1, Vec::len);
        self.common_steps = Some(match self.common_steps {
            Some(other) if other != group => 1,
            _ => group,
        });
        if let Some(steps) = steps {
            self.extra -= count - 1;
            for (i, step) in steps.iter().enumerate() {
                let heading = format!("{title}   ·   Step {} / {count}", i + 1);
                self.frames.push(titled_page(step, &heading)?);
            }
        } else {
            self.omitted |= count > 0;
            self.frames.push(page.clone());
        }
        self.views.push(page);
        Ok(())
    }

    pub(super) fn compose(
        self,
        mut warnings: Vec<String>,
    ) -> Result<(String, Vec<String>), String> {
        let animated = self.frames.len() > self.views.len();
        if self.omitted {
            warnings.push(
                "Some animation steps could not be resolved. Their complete views are shown."
                    .into(),
            );
        }
        if !animated {
            return compose_metric(self.views, warnings, None);
        }
        if self.frames.iter().map(String::len).sum::<usize>() <= MAX_SVG
            && let Ok((svg, notes)) = compose_metric(self.frames, warnings.clone(), None)
        {
            let group_size = self.common_steps.filter(|n| *n <= 4).unwrap_or(1);
            let grid = sheet(&svg, group_size).unwrap_or(svg);
            return Ok((grid, notes));
        }
        warnings.push("The animation exceeds the preview budget. Complete views are shown.".into());
        compose_metric(self.views, warnings, None)
    }
}

// A deployment selector may name a static container, a placed instance or a
// tag on either. Only relationships actually present in this view can expand it.
struct Selection<'a> {
    names: &'a Names,
    nodes: HashMap<ElementId, ElementId>,
    edges: Vec<(ElementId, ElementId)>,
    tags: HashMap<&'a str, Elements>,
}

impl<'a> Selection<'a> {
    fn new(model: &'a Model, names: &'a Names, view: &ViewProperties) -> Self {
        let mut nodes: HashMap<_, _> = view.elements.iter().map(|e| (e.id, e.id)).collect();
        let mut tags = HashMap::<&str, Elements>::new();
        for entry in model.deployment_elements() {
            let id = entry.element.id();
            if !nodes.contains_key(&id) {
                continue;
            }
            let placed_tags = match entry.element {
                DeploymentElement::Node(_) => {
                    // The deployment boundary stays in place throughout.
                    nodes.remove(&id);
                    continue;
                }
                DeploymentElement::ContainerInstance(item) => &item.tags,
                DeploymentElement::SoftwareSystemInstance(item) => &item.tags,
                DeploymentElement::Infrastructure(item) => &item.properties.tags,
            };
            for tag in placed_tags {
                tags.entry(tag).or_default().insert(id);
            }
            if let Some(base) = entry.element.base_id() {
                nodes.insert(id, base);
            }
        }
        for (&id, &base) in &nodes {
            if let Some(item) = model.find_element(base) {
                for tag in &item.properties().tags {
                    tags.entry(tag).or_default().insert(id);
                }
            }
        }
        let links: Elements = view.relationships.iter().map(|r| r.id).collect();
        let edges = model
            .relationships
            .iter()
            .filter(|r| links.contains(&r.id))
            .map(|r| (r.source_id, r.destination_id))
            .collect();
        Self {
            names,
            nodes,
            edges,
            tags,
        }
    }

    fn resolve(&self, selector: &str) -> Option<Elements> {
        if let Some(tag) = selector.strip_prefix("element.tag==") {
            return self.tags.get(tag).cloned();
        }
        let bare = selector.strip_suffix("->");
        let key = self.names.get(bare.unwrap_or(selector))?;
        let mut ids: Elements = self
            .nodes
            .iter()
            .filter_map(|(id, base)| (key == id || key == base).then_some(*id))
            .collect();
        if bare.is_some() {
            ids = self
                .edges
                .iter()
                .filter_map(|(a, b)| ids.contains(a).then_some(*b))
                .collect();
        }
        (!ids.is_empty()).then_some(ids)
    }
}

fn sequence(model: &Model, names: &Names, view: &ViewProperties, svg: &str) -> Option<Vec<String>> {
    if view.animation.iter().map(Vec::len).sum::<usize>() > 256 {
        return None;
    }
    let doc = svg_document(svg).ok()?;
    let selection = Selection::new(model, names, view);
    let mut visible = Elements::new();
    let mut frames = Vec::new();
    for selectors in &view.animation {
        for selector in selectors {
            visible.extend(selection.resolve(selector)?);
        }
        let hidden: HashSet<_> = selection
            .nodes
            .keys()
            .filter(|id| !visible.contains(id))
            .map(ElementId::to_string)
            .collect();
        frames.push(reveal(svg, &doc, &hidden)?);
    }
    // Never omit a node from the final picture on an incomplete selection.
    selection
        .nodes
        .keys()
        .all(|id| visible.contains(id))
        .then_some(frames)
}

fn reveal(svg: &str, doc: &roxmltree::Document<'_>, hidden: &HashSet<String>) -> Option<String> {
    let mut out = String::with_capacity(svg.len());
    let mut start = 0;
    let mut removed = HashSet::new();
    for node in doc.descendants().filter(|node| node.is_element()) {
        if let Some(id) = node
            .attribute("data-element-id")
            .filter(|id| hidden.contains(*id))
        {
            removed.insert(id);
        } else if !["data-source", "data-target"]
            .iter()
            .any(|&key| node.attribute(key).is_some_and(|id| hidden.contains(id)))
        {
            continue;
        }
        let range = node.range();
        if range.start >= start {
            out.push_str(&svg[start..range.start]);
            start = range.end;
        }
    }
    out.push_str(&svg[start..]);
    (removed.len() == hidden.len()).then_some(out)
}

// Reposition only the normalized outer planes. Their internal marker, clip
// and gradient IDs have already been scoped by the ordinary compositor.
fn sheet(svg: &str, group_size: usize) -> Option<String> {
    let doc = svg_document(svg).ok()?;
    let pages: Vec<_> = doc
        .root_element()
        .children()
        .filter_map(|g| g.first_element_child())
        .collect();
    let mut w = 0.0_f32;
    let mut h = 0.0_f32;
    for &page in &pages {
        let rect = svg_viewbox(page).ok()??;
        w = w.max(rect.width());
        h = h.max(rect.height());
    }
    if pages.is_empty() {
        return None;
    }
    let target = (pages.len() as f32 * 1.5 * h / w).sqrt();
    let cols = (target.round() as usize)
        .clamp(1, pages.len())
        .next_multiple_of(group_size);
    let width = (w + 24.) * cols as f32;
    let height = (h + 24.) * pages.len().div_ceil(cols) as f32;
    if width.max(height) > 16_384. {
        return None;
    }
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
    );
    for (i, page) in pages.into_iter().enumerate() {
        let x = (w + 24.) * (i % cols) as f32 + 12.;
        let y = (h + 24.) * (i / cols) as f32 + 12.;
        write!(out, r##"<g transform="translate({x} {y})"><rect x="0" y="0" width="{w}" height="{h}" fill="white" stroke="#c7d2df"/>{}</g>"##, &svg[page.range()]).ok()?;
    }
    out.push_str("</svg>");
    svg_document(&out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_lines_group_selectors_and_reveal_links_without_relayout() {
        let source = "workspace { model {
            a = softwareSystem \"A\"
            b = softwareSystem \"B\"
            c = softwareSystem \"C\"
            a -> c \"Uses\"
        } views { systemLandscape { include * animation {
            a b
            // Capture the existing endpoint of the first outbound relation.
            a->
        } } } }";
        let ast = structurizr_dsl::parser::parse_to_ast(source).unwrap();
        let (workspace, names) = structurizr_dsl::parser::resolve_with_identifiers(ast).unwrap();
        let view = &workspace.views().system_landscape_views[0];
        assert_eq!(view.properties.animation[0], ["a", "b"]);
        let svg = structurizr_render::SvgRenderer::new(0, 0)
            .render_system_landscape(&workspace, view)
            .unwrap();
        let steps = sequence(workspace.model(), &names, &view.properties, &svg).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].matches("data-element-id").count(), 2);
        assert!(!steps[0].contains("data-target") && !steps[0].contains(">Uses<"));
        assert_eq!(steps[1], svg);
        assert!(steps[1].contains(">Uses<"));
        let xml = svg_document(&steps[0]).unwrap();
        for node in xml
            .descendants()
            .filter(|n| n.has_attribute("data-element-id"))
        {
            assert!(svg.contains(&steps[0][node.range()]));
        }
        for unsupported in ["unknown", "a", "element.tag==Nobody"] {
            let changed = source.replace("a->", unsupported);
            let (_, warnings) = super::super::svg(&changed).unwrap();
            assert!(warnings.iter().any(|s| s.contains("complete views")));
        }
    }
}
