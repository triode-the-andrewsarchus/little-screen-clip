//! Canonical, data-only UMLet rendering in the separate local companion.
pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let svg = super::companion::svg(
        "UMLet",
        source,
        env!("LITTLE_CLIP_UMLET_HELPER_NAME"),
        env!("LITTLE_CLIP_UMLET_HELPER_PATH"),
        // This one-shot Swing export spends more time optimizing Java
        // methods than it recovers before exiting. Use the first JIT tier.
        super::companion::Launcher::Java(&["-XX:TieredStopAtLevel=1"]),
    )?;
    super::compose_svg(
        [svg],
        super::fonts::metric_fonts(),
        "Arimo",
        super::ImagePolicy::Block,
        super::ViewportPolicy::Preserve,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_positioned_elements_and_relations_render() {
        let (svg, warnings) = svg(include_str!(
            "../../../../docs/examples/diagrams/umlet/class-relations.uxf"
        ))
        .unwrap();
        crate::diagram::companion::assert_outlined(&svg, &warnings);
    }

    #[test]
    fn historic_envelope_and_builtin_class_alias_render() {
        let source = "<umlet_diagram><element><type>com.umlet.element.custom.State</type>\
            <coordinates><x>0</x><y>0</y><w>100</w><h>50</h></coordinates>\
            <panel_attributes>Waiting</panel_attributes></element></umlet_diagram>";
        let (svg, warnings) = svg(source).unwrap();
        crate::diagram::companion::assert_outlined(&svg, &warnings);
        let error = super::svg(&source.replace(".State", ".UntrustedCustomClass")).unwrap_err();
        assert!(error.contains("Unsupported legacy UMLet type"));
    }

    #[test]
    fn executable_custom_elements_and_external_xml_fail() {
        for source in [
            "<!DOCTYPE diagram [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><diagram>&x;</diagram>",
            "<diagram><element><id>UMLClass</id><custom_code>System.exit(0);</custom_code></element></diagram>",
            "<diagram><element><id>UMLClass</id><coordinates><x>0</x><y>0</y><w>100</w><h>100</h></coordinates><panel_attributes>_umletcode=\njava.lang.System.exit(0);</panel_attributes></element></diagram>",
            "<diagram><element><id>CustomElement</id></element></diagram>",
            "<umlet_diagram><element><type>com.umlet.element.custom.State</type><custom_code>System.exit(0);</custom_code></element></umlet_diagram>",
        ] {
            assert!(svg(source).is_err(), "{source}");
        }
    }

    #[test]
    fn malformed_xml_and_geometry_report_errors() {
        for source in [
            "",
            "<diagram>",
            "<svg/>",
            "<diagram><element><id>DoesNotExist</id></element></diagram>",
            "<diagram><element><id>UMLClass</id><coordinates><x>0</x><y>0</y><w>999999</w><h>100</h></coordinates></element></diagram>",
        ] {
            assert!(svg(source).is_err(), "{source}");
        }
    }
}
