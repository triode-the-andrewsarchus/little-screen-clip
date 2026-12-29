//! Render local styles in a workspace that defines no architecture views.

use std::fmt::Write;

use structurizr_core::style::Styles;

use super::{escape_xml, render_shape, Bounds, RenderConfig, StyleResolver, SvgRenderer};
use crate::style_resolver::{ElementKind, ResolvedElementStyle, ResolvedRelationshipStyle};

const HEADING_HEIGHT: usize = 54;
const ROW_HEIGHT: usize = 94;

struct StyleSheet<'a> {
    styles: &'a Styles,
    elements: Vec<&'a String>,
    relationships: Vec<&'a String>,
}

impl<'a> StyleSheet<'a> {
    fn new(styles: &'a Styles) -> Option<Self> {
        let elements = unique_tags(styles.elements.iter().map(|rule| &rule.tag));
        let relationships = unique_tags(styles.relationships.iter().map(|rule| &rule.tag));
        if elements.is_empty() && relationships.is_empty() {
            return None;
        }
        Some(Self {
            styles,
            elements,
            relationships,
        })
    }

    fn width(&self) -> usize {
        self.elements
            .iter()
            .chain(&self.relationships)
            .map(|tag| 168 + 16 * tag.chars().count())
            .max()
            .unwrap_or(0)
            .max(300)
    }

    fn height(&self) -> usize {
        HEADING_HEIGHT + ROW_HEIGHT * (self.elements.len() + self.relationships.len())
    }

    fn render(&self, svg: &mut String, column: usize, width: usize, height: usize, dark: bool) {
        let config = if dark {
            RenderConfig::dark_mode()
        } else {
            RenderConfig::new()
        };
        let background = config.background_color;
        let (heading, foreground, border) = if dark {
            ("Dark", "#f2f2f2", "#484848")
        } else {
            ("Light", "#242424", "#dddddd")
        };
        let _ = write!(
            svg,
            r#"<g transform="translate({column} 0)" font-family="Arial" font-size="16">
            <rect x="1" y="1" width="{}" height="{}" rx="8" fill="{background}" stroke="{border}"/>
            <text x="24" y="36" fill="{foreground}" font-size="21" font-weight="bold">{heading}</text>"#,
            width - 2,
            height - 2,
        );
        let resolver = StyleResolver::new(Some(self.styles));
        for (row, tag) in self.elements.iter().chain(&self.relationships).enumerate() {
            let top = HEADING_HEIGHT + row * ROW_HEIGHT;
            let is_element = row < self.elements.len();
            let base = if is_element {
                "Element"
            } else {
                "Relationship"
            };
            let tags = [base.to_owned(), (*tag).clone()];
            let _ = write!(
                svg,
                r#"<g transform="translate(0 {top})"><text x="148" y="48" fill="{foreground}">{}</text>"#,
                escape_xml(&tags[1]),
            );
            if is_element {
                element_sample(svg, resolver.resolve_element(&tags, ElementKind::External));
            } else {
                relationship_sample(svg, resolver.resolve_relationship(&tags));
            }
            svg.push_str("</g>");
        }
        svg.push_str("</g>");
    }
}

impl SvgRenderer {
    /// Draw labeled samples of authored local styles on their color-scheme backgrounds.
    pub fn render_style_samples(light: Option<&Styles>, dark: Option<&Styles>) -> Option<String> {
        let sheets: Vec<_> = [
            (false, light.and_then(StyleSheet::new)),
            (true, dark.and_then(StyleSheet::new)),
        ]
        .into_iter()
        .filter_map(|(dark, sheet)| Some((dark, sheet?)))
        .collect();
        let height = sheets.iter().map(|(_, sheet)| sheet.height()).max()?;
        let width = sheets.iter().map(|(_, sheet)| sheet.width()).max()?;
        let gap = 16;
        let full_width = sheets.len() * (width + gap) - gap;
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{full_width}" height="{height}">"#
        );
        for (column, (dark, sheet)) in sheets.iter().enumerate() {
            sheet.render(&mut svg, column * (width + gap), width, height, *dark);
        }
        svg.push_str("</svg>");
        Some(svg)
    }
}

fn unique_tags<'a>(tags: impl Iterator<Item = &'a String>) -> Vec<&'a String> {
    let mut seen = std::collections::HashSet::new();
    tags.filter(|tag| seen.insert(*tag)).collect()
}

fn element_sample(svg: &mut String, mut style: ResolvedElementStyle) {
    style.background = escape_xml(&style.background);
    style.stroke = escape_xml(&style.stroke);
    style.color = escape_xml(&style.color);
    style.stroke_width = style.stroke_width.min(16);
    let bounds = Bounds::new(24.0, 4.0, 100.0, 74.0);
    svg.push_str(&render_shape(style.shape, &bounds, &style));
    let _ = write!(
        svg,
        r#"<text x="74" y="48" text-anchor="middle" fill="{}" font-size="{}" opacity="{}">Aa</text>"#,
        style.color,
        style.font_size.clamp(10, 26),
        f64::from(style.opacity.min(100)) / 100.0,
    );
}

fn relationship_sample(svg: &mut String, style: ResolvedRelationshipStyle) {
    let color = escape_xml(&style.color);
    let opacity = f64::from(style.opacity.min(100)) / 100.0;
    let dasharray = style.stroke_dasharray().unwrap_or("none");
    let thickness = style.thickness.min(16);
    let _ = write!(
        svg,
        r#"<g opacity="{opacity}"><path d="M24 42H115" fill="none" stroke="{color}" stroke-width="{thickness}" stroke-dasharray="{dasharray}"/>
        <path d="M114 36L125 42L114 48Z" fill="{color}"/></g>"#,
    );
}
