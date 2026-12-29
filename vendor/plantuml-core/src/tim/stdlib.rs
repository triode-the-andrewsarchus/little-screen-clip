//! Standard library files bundled with the library, for `!include <lib/name>`.
//!
//! The sources are vendored from upstream projects, see `stdlib/README.md`.

// Use one path for lookup and embedding. Only these files exist to the preprocessor.
macro_rules! bundled {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_str!(concat!("../../stdlib/", $name)))),+]
    };
}

/// Bundled stdlib files, with their upstream path and content.
pub const FILES: &[(&str, &str)] = bundled![
    "c4/C4.puml",
    "c4/C4_Component.puml",
    "c4/C4_Container.puml",
    "c4/C4_Context.puml",
    "c4/C4_Deployment.puml",
    "c4/C4_Dynamic.puml",
    "c4/C4_Sequence.puml",
    "archimate/Archimate.puml",
    "archimate/ArchimateSequenceDiagramSupport.puml",
    "archimate/themes/shared_style.puml",
    "office/Clouds/azure.puml",
    "office/Clouds/cloud.puml",
    "office/Clouds/private_cloud.puml",
    "office/Clouds/public_cloud.puml",
    "office/Concepts/application_generic.puml",
    "office/Concepts/application_web.puml",
    "office/Concepts/email.puml",
    "office/Concepts/node_generic.puml",
    "office/Concepts/windows_powershell.puml",
    "office/Concepts/firewall.puml",
    "office/Devices/device_laptop.puml",
    "office/Devices/load_balancer.puml",
    "office/Devices/router.puml",
    "office/Devices/switch.puml",
    "office/Devices/workstation.puml",
    "office/Devices/workstation_pc.puml",
    "office/Security/active_directory.puml",
    "office/Security/certificate.puml",
    "office/Security/lock_protected.puml",
    "office/Servers/application_server.puml",
    "office/Servers/database_server.puml",
    "office/Servers/domain_controller.puml",
    "office/Servers/file_server.puml",
    "office/Servers/server_farm.puml",
    "office/Servers/server_generic.puml",
    "office/Servers/sql_server.puml",
    "office/Servers/web_server.puml",
    "office/Users/administrator.puml",
    "office/Users/user.puml",
    "office/Users/users.puml",
    "office/Users/user_external.puml",
];

/// Resolve only the canonical upstream names of bundled C4 files. Never
/// follow redirects, substitute an unrelated revision, or try the network.
pub fn read_url(url: &str) -> Option<String> {
    let file =
        url.strip_prefix("https://raw.githubusercontent.com/plantuml-stdlib/C4-PlantUML/master/")?;
    FILES
        .iter()
        .find(|(name, _)| name.strip_prefix("c4/") == Some(file))
        .map(|(_, content)| (*content).to_owned())
}

/// Normalizes a stdlib reference: strips the `<`/`>`, lowercases and adds the extension.
fn key(name: &str) -> String {
    let mut key = name
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_lowercase();
    if !key.ends_with(".puml") {
        key.push_str(".puml");
    }
    key
}

/// Content of a bundled stdlib file (`<C4/C4_Container>` or `C4_Container`), if present.
pub fn read(name: &str) -> Option<String> {
    let key = key(name);
    // PlantUML also accepts bare C4 names such as <C4_Container>.
    let path = if key.contains('/') {
        key
    } else {
        format!("c4/{key}")
    };
    FILES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&path))
        .map(|(_, content)| (*content).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bundled_files() {
        assert!(read("C4/C4_Container")
            .unwrap()
            .contains("procedure Container"));
        assert!(read("<c4/c4_context>")
            .unwrap()
            .contains("procedure Person"));
        assert!(read("C4_Container.puml").is_some());
        assert!(read("C4/Nope").is_none());
        assert!(read("EBNF/Ebnf").is_none());
    }

    #[test]
    fn upstream_names_are_exact_offline_aliases_only() {
        let base = "https://raw.githubusercontent.com/plantuml-stdlib/C4-PlantUML/master/";
        for (path, content) in FILES {
            assert_eq!(read(path).as_deref(), Some(*content));
            if let Some(file) = path.strip_prefix("c4/") {
                assert_eq!(read_url(&format!("{base}{file}")).as_deref(), Some(*content));
            }
        }
        for file in ["../C4.puml", "C4.puml?q", "C4.puml.other", "C4", "C4_Unknown.puml", "../../office/Users/user.puml"] {
            assert!(read_url(&format!("{base}{file}")).is_none());
        }
        assert!(read_url("https://example.org/C4.puml").is_none());
    }

    #[test]
    fn vendored_files_include_each_other_within_the_bundle() {
        let container = read("C4/C4_Container").unwrap();
        assert!(container.contains("!include <c4/C4_Context.puml>"));
    }
}
