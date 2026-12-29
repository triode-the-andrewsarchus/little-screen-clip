//! Native architecture views, composed by the existing bounded SVG pipeline.
mod animation;
use structurizr_core::{Workspace, view::ViewProperties};
use structurizr_render::SvgRenderer;

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let ast = structurizr_dsl::parser::parse_to_ast(source)
        .map_err(|error| format!("Structurizr: {error}"))?;
    let mut warnings = static_preview_warnings(&ast);
    let dark_styles = ast
        .views
        .as_ref()
        .and_then(|views| views.styles.as_ref())
        .filter(|styles| styles.dark.is_some())
        .map(|styles| structurizr_dsl::parser::resolve_style_palette(styles, true));
    let (mut workspace, names) = structurizr_dsl::parser::resolve_with_identifiers(ast)
        .map_err(|error| format!("Structurizr: {error}"))?;
    if workspace
        .styles()
        .is_some_and(|styles| !styles.themes.is_empty())
    {
        warnings.push("External themes are not loaded; using local and built-in styles".into());
    }
    if workspace.views().all_keys().is_empty() && workspace.views().image_views.is_empty() {
        let empty_model = workspace.model().architecture_elements().next().is_none()
            && workspace.model().deployment_nodes.is_empty();
        if empty_model {
            if let Some(samples) =
                SvgRenderer::render_style_samples(workspace.styles(), dark_styles.as_ref())
            {
                return super::compose_metric([samples], warnings, None);
            }
            warnings.push("The workspace has no views or model elements to draw.".into());
        } else {
            warnings.push("No views were defined; showing a generated system landscape".into());
        }
        add_overview(&mut workspace);
    }
    if dark_styles.is_some() {
        warnings.push("The document preview uses the base and light color schemes. Dark rules remain in source.".into());
    }
    let pages = render_views(&SvgRenderer::new(0, 0), &workspace, &names)?;
    pages.compose(warnings)
}

fn render_views(
    renderer: &SvgRenderer,
    workspace: &Workspace,
    names: &animation::Names,
) -> Result<animation::Pages, String> {
    let views = workspace.views();
    if !views.image_views.is_empty() {
        return Err(
            "Structurizr image views are not supported; external image sources are not loaded"
                .into(),
        );
    }
    let keys = views.all_keys();
    if keys.len() > 16 || keys.iter().collect::<std::collections::HashSet<_>>().len() != keys.len()
    {
        return Err("Structurizr previews require at most sixteen views with unique keys".into());
    }
    let rendered = views
        .system_landscape_views
        .iter()
        .map(|view| {
            (
                renderer.render_system_landscape(workspace, view),
                &view.properties,
            )
        })
        .chain(views.system_context_views.iter().map(|view| {
            (
                renderer.render_system_context(workspace, view),
                &view.properties,
            )
        }))
        .chain(
            views
                .container_views
                .iter()
                .map(|view| (renderer.render_container(workspace, view), &view.properties)),
        )
        .chain(
            views
                .component_views
                .iter()
                .map(|view| (renderer.render_component(workspace, view), &view.properties)),
        )
        .chain(
            views
                .dynamic_views
                .iter()
                .map(|view| (renderer.render_dynamic(workspace, view), &view.properties)),
        )
        .chain(views.deployment_views.iter().map(|view| {
            (
                renderer.render_deployment(workspace, view),
                &view.properties,
            )
        }))
        .chain(
            views
                .filtered_views
                .iter()
                .map(|view| (renderer.render_filtered(workspace, view), &view.properties)),
        )
        .chain(
            views
                .custom_views
                .iter()
                .map(|view| (renderer.render_custom(workspace, view), &view.properties)),
        );
    let mut pages = animation::Pages::new(keys.len());
    for (result, properties) in rendered {
        let svg =
            result.map_err(|error| format!("Structurizr view '{}': {error}", properties.key))?;
        pages.add(workspace.model(), names, properties, svg)?;
    }
    Ok(pages)
}

fn static_preview_warnings(ast: &structurizr_dsl::ast::WorkspaceNode) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(model) = &ast.model {
        let mut elements: Vec<_> = model
            .elements
            .iter()
            .chain(model.enterprise.iter().flat_map(|e| &e.elements))
            .chain(
                model
                    .deployment_environments
                    .iter()
                    .flat_map(|e| &e.children),
            )
            .collect();
        let mut groups: Vec<_> = model
            .groups
            .iter()
            .chain(model.enterprise.iter().flat_map(|e| &e.groups))
            .collect();
        while let Some(group) = groups.pop() {
            elements.extend(&group.elements);
            groups.extend(&group.groups);
        }
        let mut discovery = false;
        let mut remote_perspective = false;
        while let Some(element) = elements.pop() {
            discovery |= element.component_discovery;
            remote_perspective |= element
                .perspectives
                .iter()
                .any(|perspective| perspective.url.is_some());
            elements.extend(&element.children);
        }
        if discovery {
            warnings.push("Component discovery is disabled. The preview shows the declarations supplied in the workspace.".into());
        }
        if remote_perspective {
            warnings.push("Perspective URLs remain in source. Live values are not fetched.".into());
        }
    }
    warnings
}

fn add_overview(workspace: &mut Workspace) {
    let mut view = structurizr_core::SystemLandscapeView::new("Overview");
    for element in workspace.model().architecture_elements().filter(|element| {
        matches!(
            element,
            structurizr_core::ElementRef::Person(_)
                | structurizr_core::ElementRef::SoftwareSystem(_)
        )
    }) {
        view.properties.add_element(element.id());
    }
    let ids: std::collections::HashSet<_> = view
        .properties
        .elements
        .iter()
        .map(|element| element.id)
        .collect();
    for relationship in &workspace.model().relationships {
        if ids.contains(&relationship.source_id) && ids.contains(&relationship.destination_id) {
            view.properties.add_relationship(relationship.id);
        }
    }
    workspace.views_mut().add_system_landscape_view(view);
}

fn titled_page(svg: &str, title: &str) -> Result<String, String> {
    // Read only the generated root's dimensions. The shared composer remains the
    // sole SVG/font/image-policy owner; this XML reader never resolves resources.
    let mut reader = quick_xml::Reader::from_str(svg);
    let quick_xml::events::Event::Start(root) =
        reader.read_event().map_err(|error| error.to_string())?
    else {
        return Err("Structurizr generated an invalid SVG root".into());
    };
    let mut size = [0.0_f64; 2];
    for attribute in root.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let index = match attribute.key.as_ref() {
            b"width" => 0,
            b"height" => 1,
            _ => continue,
        };
        size[index] = std::str::from_utf8(&attribute.value)
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value: &f64| value.is_finite() && *value > 0.0)
            .ok_or("Structurizr generated an invalid page size")?;
    }
    if size.contains(&0.0) {
        return Err("Structurizr generated no page dimensions".into());
    }
    let title = quick_xml::escape::escape(title);
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}"><text x="12" y="26" font-family="Arimo" font-size="20" fill="#555555">{title}</text><g transform="translate(0 42)">{svg}</g></svg>"##,
        size[0],
        size[1] + 42.0,
        size[0],
        size[1] + 42.0
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_style_colors_and_inline_element_tags_survive_hash_comments() {
        let source = r#"workspace {
            #abcdef is a comment
            model {
                p = person "Reader"
                s = softwareSystem "Library" "" "Books, Catalog"
                p -> s "Search" { tags "Find" }
            }
            views {
                systemLandscape { include * }
                styles {
                    element "Catalog" {
                        background #326ba1
                        color #ffffff # label
                    }
                    relationship "Find" { color #963121 dashed false }
                }
            }
        }"#;
        let (drawing, _) = svg(source).unwrap();
        assert!(drawing.contains("#326ba1"));
        assert!(drawing.contains("#963121"));
        assert!(!drawing.contains("#abcdef"));
        assert!(svg(&source.replace("#326ba1", "#326ba10")).is_err());
    }

    #[test]
    fn native_architecture_views_keep_colors_and_outline_labels() {
        let source = include_str!("../../../../docs/examples/diagrams/architecture.structurizr");
        let (svg, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("#295f98"));
        assert!(svg.contains("<path"));
        let rendered = super::super::render_inline(
            little_clip_core::diagram::Format::Structurizr,
            source,
            None,
        )
        .unwrap();
        assert!(!rendered.png.is_empty());
    }

    #[test]
    fn dynamic_custom_and_filtered_views_are_included_in_native_pages() {
        for source in [
            include_str!("../../../../docs/examples/diagrams/requests.structurizr"),
            include_str!("../../../../docs/examples/diagrams/stages.structurizr"),
            r#"workspace { model { app = softwareSystem "Library" } views {
                systemLandscape "Base" { include * }
                filtered "Base" include "Element" "Filtered" {}
            } }"#,
        ] {
            let (svg, warnings) = svg(source).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            assert!(svg.contains("<path"));
        }
    }

    #[test]
    fn deployment_aliases_this_relationships_and_live_perspective_metadata() {
        let source = r#"workspace { model {
            softwareSystem = softwareSystem "Platform" {
                db = container "Database"
                api = container "API" { -> db "stores" }
            }
            prod = deploymentEnvironment "Production" {
                deploymentNode "Host" {
                    proxy = infrastructureNode "Proxy"
                    instanceof softwareSystem.api {
                        proxy -> this "routes"
                        perspectives { perspective "Health" { url "file:///etc/passwd" } }
                    }
                    containerInstance softwareSystem.db
                }
            }
        } views {
            deployment softwareSystem prod { include * }
            styles { element "Perspective:Health" { stroke #ba3106 } }
        } }"#
            .replace("workspace {", "workspace { !identifiers hierarchical\n");
        let (rendered, warnings) = svg(&source).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Perspective URLs"));
        assert!(rendered.contains("#ba3106"));
        assert!(!rendered.contains("/etc/passwd"));
        let workspace = structurizr_dsl::parse(&source).unwrap();
        assert_eq!(
            workspace.views().deployment_views[0]
                .properties
                .relationships
                .len(),
            2
        );
    }

    #[test]
    fn distinct_default_keys_groups_perspectives_and_animation_keep_native_geometry() {
        let source = r#"workspace { model {
            properties { "structurizr.groupSeparator" "/" }
            group "Division" { group "Projects" {
                app = softwareSystem "Apps" {
                    perspectives { perspective "Risk" { value "High" } }
                }
            } }
            client = person "Client"
            client -> app "Reads"
            client -> app "Writes"
        } views {
            systemLandscape { include * animation {
                client->
                element.tag==Person
            } }
            systemLandscape { include * }
            styles {
                element "Group:Division/Projects" { color #aa0000 }
                element "Perspective:Risk[value==High]" { stroke #003399 }
                light { relationship "Relationship" { color #bea127 } }
                dark { relationship "Relationship" { color #123abc } }
            }
        } }"#;
        let workspace = structurizr_dsl::parse(source).unwrap();
        assert_eq!(
            workspace.views().all_keys(),
            ["SystemLandscape", "SystemLandscape-2"]
        );
        let (rendered, warnings) = svg(source).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Dark rules"));
        assert_eq!(
            super::super::svg_document(&rendered)
                .unwrap()
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("g"))
                .count(),
            3
        );
        assert!(rendered.contains("#aa0000"));
        assert!(rendered.contains("#003399"));
        assert!(rendered.contains("#bea127"));
        assert!(!rendered.contains("#123abc"));
        let raw = SvgRenderer::new(0, 0)
            .render_system_landscape(&workspace, &workspace.views().system_landscape_views[0])
            .unwrap();
        let xml = roxmltree::Document::parse(&raw).unwrap();
        let paths: Vec<_> = xml
            .descendants()
            .filter(|node| node.attribute("data-routing") == Some("orthogonal"))
            .map(|node| node.attribute("d").unwrap())
            .collect();
        assert_eq!(paths.len(), 2);
        assert_ne!(paths[0], paths[1]);
        let duplicate = source.replace("systemLandscape {", "systemLandscape \"Same\" {");
        assert!(svg(&duplicate).unwrap_err().contains("Duplicate view key"));
    }

    fn painted_paths(svg: &str, attribute: &str, color: &str) -> usize {
        roxmltree::Document::parse(svg)
            .unwrap()
            .descendants()
            .filter(|node| {
                matches!(node.tag_name().name(), "path" | "rect")
                    && node.attribute(attribute) == Some(color)
            })
            .count()
    }

    #[test]
    fn deployment_pages_render_selected_placements_links_and_native_rasters() {
        let source = include_str!("../../../../docs/examples/diagrams/deployment.structurizr");
        let (full, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!full.contains("<text"));
        assert_eq!(
            painted_paths(&full, "fill", "#295f98"),
            3,
            "two API placements and a database must be painted"
        );
        assert_eq!(
            painted_paths(&full, "stroke", "#a91f72"),
            4,
            "both replicated SQL links, gateway and self link must be painted"
        );
        let selected = source.replace("include * autoLayout lr", "include apiA autoLayout lr");
        let (selected, warnings) = svg(&selected).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(painted_paths(&selected, "fill", "#295f98"), 1);
        assert_eq!(
            painted_paths(&selected, "stroke", "#a91f72"),
            1,
            "only the selected API self link survives"
        );
        let rendered = super::super::render_inline(
            little_clip_core::diagram::Format::Structurizr,
            source,
            None,
        )
        .unwrap();
        assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
        let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
        assert!(
            image
                .pixels()
                .filter(|p| p[3] > 200 && p[0] == 0x29 && p[1] == 0x5f && p[2] == 0x98)
                .count()
                > 1000
        );
    }

    #[test]
    fn empty_deployment_selection_stays_empty_and_invalid_membership_reports_errors() {
        let source = include_str!("../../../../docs/examples/diagrams/deployment.structurizr");
        let empty = source.replace("include * autoLayout lr", "exclude * autoLayout lr");
        let (empty, warnings) = svg(&empty).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(painted_paths(&empty, "fill", "#295f98"), 0);
        assert_eq!(painted_paths(&empty, "stroke", "#a91f72"), 0);
        for invalid in [
            source.replace("include * autoLayout lr", "include missing autoLayout lr"),
            source.replace("deployment shop prod", "deployment api prod"),
            source.replace("deployment shop prod", "deployment shop missing"),
            source.replace("include * autoLayout lr", "include shop autoLayout lr"),
        ] {
            assert!(
                svg(&invalid).is_err(),
                "invalid deployment selection was accepted: {invalid}"
            );
        }
        let error = svg(r#"workspace { views { image * "Remote" { svg "file:///etc/passwd" } } }"#)
            .unwrap_err();
        assert!(error.contains("image views are not supported"), "{error}");
    }

    #[test]
    fn page_titles_are_escaped_and_large_view_sets_are_bounded() {
        let properties = ViewProperties::new("<Work & flow>");
        let page = titled_page(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"></svg>"#,
            &properties.key,
        )
        .unwrap();
        assert!(page.contains("&lt;Work &amp; flow&gt;"));
        assert!(page.contains("height=\"92\""));
        let mut source = String::from("workspace { views { ");
        for index in 0..17 {
            source.push_str(&format!("systemLandscape \"View{index}\" {{}} "));
        }
        source.push_str("} }");
        assert!(svg(&source).unwrap_err().contains("sixteen"));
    }

    #[test]
    fn model_only_workspaces_get_an_explicitly_generated_overview() {
        let (_, warnings) =
            svg(r#"workspace { model { app = softwareSystem "Library" } }"#).unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("generated system landscape"))
        );
    }

    #[test]
    fn style_only_workspaces_show_authored_color_schemes_and_base_shapes() {
        let source = r#"workspace { views { styles {
            element "Element" { shape ellipse background #326ba1 }
            relationship "Relationship" { style dotted }
            light {
                element "Element" { colour #19283f }
                relationship "Relationship" { color #35434b }
            }
            dark {
                element "Element" { colour #ddebfa }
                relationship "Relationship" { color #f3edd9 }
            }
        } } }"#;
        let ast = structurizr_dsl::parser::parse_to_ast(source).unwrap();
        let styles = ast.views.unwrap().styles.unwrap();
        let light = structurizr_dsl::parser::resolve_style_palette(&styles, false);
        let dark = structurizr_dsl::parser::resolve_style_palette(&styles, true);
        let raw = SvgRenderer::render_style_samples(Some(&light), Some(&dark)).unwrap();
        for value in [
            ">Light<",
            ">Dark<",
            ">Element<",
            ">Relationship<",
            r##"fill="#19283f""##,
        ] {
            assert!(raw.contains(value), "{value}");
        }
        let document = roxmltree::Document::parse(&raw).unwrap();
        assert_eq!(
            document
                .descendants()
                .filter(|node| {
                    node.has_tag_name("ellipse") && node.attribute("fill") == Some("#326ba1")
                })
                .count(),
            2
        );
        assert_eq!(raw.matches(r#"stroke-dasharray="2,2""#).count(), 2);
        assert!(raw.contains(r##"fill="#ddebfa""##));
        assert!(raw.contains(r##"stroke="#35434b""##));
        assert!(raw.contains(r##"stroke="#f3edd9""##));
        let rendered = super::super::render_inline(
            little_clip_core::diagram::Format::Structurizr,
            source,
            None,
        )
        .unwrap();
        assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
        let image = image::load_from_memory(&rendered.png).unwrap().to_rgb8();
        assert!(image.pixels().any(|pixel| pixel.0 == [0x32, 0x6b, 0xa1]));
        assert!(image.pixels().any(|pixel| pixel.0 == [0x1a, 0x1a, 0x1a]));
    }

    #[test]
    fn empty_component_discovery_notice_is_limited_to_its_container() {
        let source = r#"workspace { model {
            s = softwareSystem "System" {
                api = container "API" {
                    !components {
                        classes "file:///unavailable.jar"
                    }
                }
                db = container "Database"
            }
        } views {
            component api "Discovery" { include * }
            component db "Ordinary" { include * }
        } }"#;
        let workspace = structurizr_dsl::parse(source).unwrap();
        let renderer = SvgRenderer::new(0, 0);
        let views = &workspace.views().component_views;
        let discovery = renderer.render_component(&workspace, &views[0]).unwrap();
        assert!(discovery.contains("Component discovery unavailable"));
        assert!(discovery.contains("external project files"));
        assert!(!discovery.contains("unavailable.jar"));
        assert!(
            !renderer
                .render_component(&workspace, &views[1])
                .unwrap()
                .contains("Component discovery unavailable")
        );
        let declared = source.replace(
            "!components {",
            "controller = component \"A declared component\"\n                    !components {",
        );
        let workspace = structurizr_dsl::parse(&declared).unwrap();
        let declared = renderer
            .render_component(&workspace, &workspace.views().component_views[0])
            .unwrap();
        assert!(declared.contains("A declared component"));
        assert!(!declared.contains("Component discovery unavailable"));
    }

    #[test]
    fn unsupported_views_execution_and_ambiguous_keys_report_errors() {
        for source in [
            r#"workspace { views { image * "Remote" { svg "file:///etc/passwd" } } }"#,
            r#"workspace { !include "/etc/passwd" }"#,
            r#"workspace { model {} views { systemLandscape "Same" {} systemLandscape "Same" {} } }"#,
            r#"workspace { model { app = softwareSystem "Library" } views { systemContext missing "Wrong" { include * } } }"#,
            "workspace { model {",
        ] {
            assert!(svg(source).is_err(), "{source}");
        }
    }
}
