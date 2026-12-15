//! Recipe storage, default presets, and script scaffolding.
//!
//! Handles disk persistence of recipes in YAML format (`~/.config/little-screen-clip/recipes`),
//! default recipe generation ("Pad and Caption", "Normalize Audio", "Clean and Slugify"),
//! and external Python/Bash script file generation and synchronization.

use super::catalog::{find_template, instantiate_template};
use super::types::{Connection, NodeGraph, NodeKind, Recipe, RecipeInputType};
use little_clip_core::{
    file_source::{FileSource, create_file_in, open_regular_file},
    kernel_interface::pin_content_directory,
};
use std::fs;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use tracing::{info, warn};

const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;

/// Resolves a recipe script filename without accepting directory components.
pub fn recipe_script_path(dir: &Path, filename: &str) -> io::Result<PathBuf> {
    let mut components = Path::new(filename).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) if name == std::ffi::OsStr::new(filename) => {
            Ok(dir.join(name))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Recipe script must be a filename within the recipes directory",
        )),
    }
}

fn open_script_in(
    directory: &little_clip_core::kernel_interface::PinnedContentDir,
    filename: &str,
) -> io::Result<fs::File> {
    let parent = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let path = recipe_script_path(&parent, filename)?;
    open_regular_file(&path, false)
}

pub(super) fn open_recipe_script(dir: &Path, filename: &str) -> io::Result<fs::File> {
    let directory = pin_content_directory(dir)?;
    open_script_in(&directory, filename)
}

/// Reads an ordinary recipe script without traversing symlinks at the filename.
pub fn read_recipe_script(dir: &Path, filename: &str) -> io::Result<(String, FileSource)> {
    read_script(open_recipe_script(dir, filename)?)
}

fn read_script(mut file: fs::File) -> io::Result<(String, FileSource)> {
    let source = FileSource::capture_file(&file).map_err(io::Error::other)?;
    let mut content = String::new();
    (&mut file)
        .take(MAX_SCRIPT_BYTES as u64 + 1)
        .read_to_string(&mut content)?;
    if content.len() > MAX_SCRIPT_BYTES {
        return Err(io::Error::other(
            "Recipe script exceeds the 2 MiB read limit",
        ));
    }
    source.check_file(&file).map_err(io::Error::other)?;
    Ok((content, source))
}

/// Returns the configuration directory path where custom recipes and scripts are stored.
pub fn get_recipes_dir() -> PathBuf {
    if let Ok(config_home) = std::env::var("XDG_CONFIG_HOME") {
        PathBuf::from(config_home)
            .join("little-screen-clip")
            .join("recipes")
    } else if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home)
            .join(".config")
            .join("little-screen-clip")
            .join("recipes")
    } else {
        PathBuf::from("/tmp/little-screen-clip/recipes")
    }
}

/// Ensures the recipe storage directory exists and initializes default recipes if empty.
pub fn ensure_recipes_dir_and_defaults() -> Result<PathBuf, std::io::Error> {
    ensure_recipes_dir_and_defaults_in(&get_recipes_dir())
}

/// Ensures an explicit recipe directory exists and contains the default recipes if empty.
pub fn ensure_recipes_dir_and_defaults_in(dir: &Path) -> Result<PathBuf, std::io::Error> {
    let dir = dir.to_path_buf();
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
        init_default_recipes(&dir)?;
    } else {
        // If directory exists but is empty, initialize default recipes
        let is_empty = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext == "yaml" || ext == "yml")
            })
            .count()
            == 0;
        if is_empty {
            init_default_recipes(&dir)?;
        }
    }
    Ok(dir)
}

/// Loads all recipes from the recipes directory, sorted alphabetically by name.
pub fn load_all_recipes() -> Vec<Recipe> {
    load_recipes_in_dir(&get_recipes_dir())
}

/// Loads recipes from an explicit directory, initializing defaults there if it is empty.
pub fn load_recipes_in_dir(dir: &Path) -> Vec<Recipe> {
    let dir = match ensure_recipes_dir_and_defaults_in(dir) {
        Ok(d) => d,
        Err(e) => {
            warn!("Failed to ensure recipes dir: {}", e);
            return vec![make_pad_and_caption_recipe()];
        }
    };

    let mut recipes = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|ext| ext == "yaml" || ext == "yml")
                && let Ok(content) = fs::read_to_string(&path)
            {
                match Recipe::from_yaml(&content) {
                    Ok(recipe) => recipes.push(recipe),
                    Err(e) => warn!("Failed to parse recipe {}: {}", path.display(), e),
                }
            }
        }
    }

    if recipes.is_empty() {
        recipes.push(make_pad_and_caption_recipe());
    }

    // Sort alphabetically by name
    recipes.sort_by(|a, b| a.name.cmp(&b.name));
    recipes
}

/// Serializes a recipe into its YAML file on disk.
/// If an existing file with the same slug belongs to a recipe with a different name,
/// an incrementing numeric suffix is appended to prevent silent data overwrite.
pub fn save_recipe(recipe: &Recipe) -> Result<PathBuf, std::io::Error> {
    save_recipe_in_dir(recipe, &get_recipes_dir())
}

/// Saves a recipe in an explicit directory using the production slug and collision rules.
pub fn save_recipe_in_dir(recipe: &Recipe, dir: &Path) -> Result<PathBuf, std::io::Error> {
    let dir = ensure_recipes_dir_and_defaults_in(dir)?;
    let safe_name: String = recipe
        .name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base_slug = if safe_name.trim_matches('_').is_empty() {
        "recipe".to_string()
    } else {
        safe_name.to_lowercase()
    };

    let mut path = dir.join(format!("{}.yaml", base_slug));
    let mut counter = 1;

    while path.exists() {
        if let Ok(content) = fs::read_to_string(&path)
            && let Ok(existing) = Recipe::from_yaml(&content)
            && existing.name == recipe.name
        {
            break;
        }
        path = dir.join(format!("{}_{}.yaml", base_slug, counter));
        counter += 1;
    }

    let yaml = serde_saphyr::to_string(recipe)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    fs::write(&path, yaml)?;
    info!("Saved recipe {} to {}", recipe.name, path.display());
    Ok(path)
}

/// Looks up a recipe by name or slugified name match.
pub fn find_recipe_by_name(name: &str) -> Option<Recipe> {
    if name.trim().is_empty() {
        return None;
    }
    let recipes = load_all_recipes();
    recipes.into_iter().find(|r| {
        r.name.eq_ignore_ascii_case(name)
            || r.name
                .to_lowercase()
                .replace(' ', "_")
                .contains(&name.to_lowercase().replace(' ', "_"))
    })
}

/// Populates default YAML recipes into the target directory if not present.
fn init_default_recipes(dir: &Path) -> Result<(), std::io::Error> {
    let defaults = vec![
        make_pad_and_caption_recipe(),
        make_normalize_audio_recipe(),
        make_clean_and_slugify_recipe(),
    ];

    for r in defaults {
        let safe_name: String = r
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{}.yaml", safe_name.to_lowercase()));
        if !path.exists() {
            let yaml = serde_saphyr::to_string(&r)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
            fs::write(path, yaml)?;
        }
    }
    Ok(())
}

/// The canonical Section 7.1 blueprint recipe:
/// Left Hand (Picture) + Right Hand (Text) -> Pad with frame -> Add caption -> Set in Left Hand
pub fn make_pad_and_caption_recipe() -> Recipe {
    let t_lh = find_template("source_lh").unwrap();
    let t_caption_source = find_template("source_prompt_or_hand")
        .unwrap_or_else(|| find_template("source_rh").unwrap());
    let t_pad = find_template("img_pad_frame").unwrap();
    let t_caption = find_template("img_add_title").unwrap();
    let t_sink = find_template("sink_lh").unwrap();

    let node_lh = instantiate_template(t_lh, [60.0, 100.0]);
    let node_caption_src = instantiate_template(t_caption_source, [60.0, 300.0]);
    let node_pad = instantiate_template(t_pad, [320.0, 100.0]);
    let node_caption = instantiate_template(t_caption, [580.0, 180.0]);
    let node_sink = instantiate_template(t_sink, [860.0, 180.0]);

    let connections = vec![
        // LH Out -> Pad Image In
        Connection {
            from_node: node_lh.id,
            from_pin: "Out".to_string(),
            to_node: node_pad.id,
            to_pin: "Image In".to_string(),
        },
        // Pad Image Out -> Caption Image In
        Connection {
            from_node: node_pad.id,
            from_pin: "Image Out".to_string(),
            to_node: node_caption.id,
            to_pin: "Image In".to_string(),
        },
        // Caption Source Text -> Caption Caption
        Connection {
            from_node: node_caption_src.id,
            from_pin: "Text".to_string(),
            to_node: node_caption.id,
            to_pin: "Caption".to_string(),
        },
        // Caption Image Out -> Sink In
        Connection {
            from_node: node_caption.id,
            from_pin: "Image Out".to_string(),
            to_node: node_sink.id,
            to_pin: "In".to_string(),
        },
    ];

    Recipe {
        name: "Pad and Caption".to_string(),
        description: "Add stylish border padding and embed caption text at bottom (ImageMagick)"
            .to_string(),
        input_type: crate::pipeline::types::RecipeInputType::Image,
        tags: vec![
            "image".to_string(),
            "frame".to_string(),
            "caption".to_string(),
            "dual-wield".to_string(),
        ],
        graph: NodeGraph {
            nodes: vec![node_lh, node_caption_src, node_pad, node_caption, node_sink],
            connections,
            pan: [0.0, 0.0],
            zoom: 1.0,
        },
    }
}

/// Creates default recipe: Left Hand Audio -> Loudness Normalize (-14 LUFS) -> Set in Left Hand.
pub fn make_normalize_audio_recipe() -> Recipe {
    let t_lh = find_template("source_lh").unwrap();
    let t_norm = find_template("audio_normalize").unwrap();
    let t_sink = find_template("sink_lh").unwrap();

    let node_lh = instantiate_template(t_lh, [80.0, 140.0]);
    let node_norm = instantiate_template(t_norm, [360.0, 140.0]);
    let node_sink = instantiate_template(t_sink, [640.0, 140.0]);

    let connections = vec![
        Connection {
            from_node: node_lh.id,
            from_pin: "Out".to_string(),
            to_node: node_norm.id,
            to_pin: "Audio In".to_string(),
        },
        Connection {
            from_node: node_norm.id,
            from_pin: "Audio Out".to_string(),
            to_node: node_sink.id,
            to_pin: "In".to_string(),
        },
    ];

    Recipe {
        name: "Normalize Audio (14 LUFS)".to_string(),
        description: "Broadcast-standard loudness normalization for audio in Left Hand (FFmpeg)"
            .to_string(),
        input_type: crate::pipeline::types::RecipeInputType::Audio,
        tags: vec![
            "audio".to_string(),
            "normalize".to_string(),
            "loudness".to_string(),
            "lufs".to_string(),
        ],
        graph: NodeGraph {
            nodes: vec![node_lh, node_norm, node_sink],
            connections,
            pan: [0.0, 0.0],
            zoom: 1.0,
        },
    }
}

/// Creates default recipe: Left Hand Text -> Regex Separator Normalize -> Slugify -> Set in Left Hand.
pub fn make_clean_and_slugify_recipe() -> Recipe {
    let t_lh = find_template("source_lh").unwrap();
    let t_regex = find_template("text_regex_replace").unwrap();
    let t_slug = find_template("text_slugify").unwrap();
    let t_sink = find_template("sink_lh").unwrap();

    let node_lh = instantiate_template(t_lh, [80.0, 140.0]);
    let mut node_regex = instantiate_template(t_regex, [320.0, 140.0]);
    node_regex
        .props
        .insert("pattern".to_string(), r"[-_\s]+".to_string());
    node_regex
        .props
        .insert("replacement".to_string(), " ".to_string());

    let node_slug = instantiate_template(t_slug, [580.0, 140.0]);
    let node_sink = instantiate_template(t_sink, [820.0, 140.0]);

    let connections = vec![
        Connection {
            from_node: node_lh.id,
            from_pin: "Out".to_string(),
            to_node: node_regex.id,
            to_pin: "In".to_string(),
        },
        Connection {
            from_node: node_regex.id,
            from_pin: "Out".to_string(),
            to_node: node_slug.id,
            to_pin: "In".to_string(),
        },
        Connection {
            from_node: node_slug.id,
            from_pin: "Out".to_string(),
            to_node: node_sink.id,
            to_pin: "In".to_string(),
        },
    ];

    Recipe {
        name: "Clean and Slugify".to_string(),
        description: "Normalize separators and transform Left Hand string into URL-safe kebab slug"
            .to_string(),
        input_type: crate::pipeline::types::RecipeInputType::TextOrPrompt,
        tags: vec![
            "text".to_string(),
            "slug".to_string(),
            "kebab".to_string(),
            "url".to_string(),
        ],
        graph: NodeGraph {
            nodes: vec![node_lh, node_regex, node_slug, node_sink],
            connections,
            pan: [0.0, 0.0],
            zoom: 1.0,
        },
    }
}

/// Basic starting template for new custom recipes:
/// Left Hand Source \[LH] -> Set in Left Hand \[LH]
pub fn make_basic_template_recipe() -> Recipe {
    let t_lh = find_template("source_lh").expect("source_lh template not found");
    let t_sink = find_template("sink_lh").expect("sink_lh template not found");

    let node_lh = instantiate_template(t_lh, [80.0, 180.0]);
    let node_sink = instantiate_template(t_sink, [480.0, 180.0]);

    let connections = vec![Connection {
        from_node: node_lh.id,
        from_pin: "Out".to_string(),
        to_node: node_sink.id,
        to_pin: "In".to_string(),
    }];

    Recipe {
        name: "Untitled Recipe".to_string(),
        description: "Pass-through template for new custom workflows".to_string(),
        input_type: RecipeInputType::Any,
        tags: vec!["template".to_string(), "custom".to_string()],
        graph: NodeGraph {
            nodes: vec![node_lh, node_sink],
            connections,
            pan: [0.0, 0.0],
            zoom: 1.0,
        },
    }
}

/// Generates a unique script file in the recipes directory pre-populated with
/// scaffolding to receive input from STDIN and emit output to STDOUT.
pub fn create_script_file_scaffold(
    recipe_name: &str,
    is_python: bool,
) -> Result<String, std::io::Error> {
    create_script_file_scaffold_in_dir(recipe_name, is_python, &get_recipes_dir())
}

/// Creates a script scaffold in an explicit recipe directory.
pub fn create_script_file_scaffold_in_dir(
    recipe_name: &str,
    is_python: bool,
    dir: &Path,
) -> Result<String, std::io::Error> {
    let dir = ensure_recipes_dir_and_defaults_in(dir)?;
    let directory = pin_content_directory(&dir)?;
    create_script_scaffold(recipe_name, is_python, &directory)
}

fn script_filename(recipe_name: &str, is_python: bool) -> String {
    let safe_recipe: String = recipe_name
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c == ' ' || c == '-' || c == '_' {
                Some('_')
            } else {
                None
            }
        })
        .collect();
    let safe_recipe = if safe_recipe.trim_matches('_').is_empty() {
        "recipe".to_string()
    } else {
        safe_recipe.trim_matches('_').to_string()
    };

    let short_id = &uuid::Uuid::new_v4().to_string()[..8];
    if is_python {
        format!("{safe_recipe}_python_{short_id}.py")
    } else {
        format!("{safe_recipe}_bash_{short_id}.sh")
    }
}

fn create_script_scaffold(
    recipe_name: &str,
    is_python: bool,
    directory: &little_clip_core::kernel_interface::PinnedContentDir,
) -> io::Result<String> {
    let filename = script_filename(recipe_name, is_python);
    let recipe_name = recipe_name.replace(['\r', '\n'], " ");
    let content = if is_python {
        format!(
            r#"# Recipe: {}
# Script Node: Python
#
# Inputs: Passed via standard input (sys.stdin).
# Outputs: Write results to standard output (sys.stdout).

import sys

def main():
    # Read input from preceding node (text string, file path, or empty)
    input_data = sys.stdin.read()

    # Transform data here (e.g. process text or JSON)
    output_data = input_data

    # Emit output to downstream nodes
    sys.stdout.write(output_data)

if __name__ == "__main__":
    main()
"#,
            recipe_name
        )
    } else {
        format!(
            r#"#!/usr/bin/env bash
# Recipe: {}
# Script Node: Bash Command
#
# Inputs: Passed via standard input (STDIN).
# Outputs: Write results to standard output (STDOUT).

set -euo pipefail

# Read input from preceding node
input_data=$(cat)

# Transform data here (e.g. jq, sed, awk, or shell commands)
output_data="$input_data"

# Emit output to downstream nodes
printf "%s" "$output_data"
"#,
            recipe_name
        )
    };

    create_script_file(directory, &filename, &content)?;
    info!("Created recipe script scaffolding {filename}");
    Ok(filename)
}

/// Publishes an inline editor draft as a new recipe script in the given directory.
pub fn create_recipe_script_from_draft(
    recipe_name: &str,
    is_python: bool,
    dir: &Path,
    content: &str,
) -> io::Result<(String, FileSource)> {
    let dir = ensure_recipes_dir_and_defaults_in(dir)?;
    let directory = pin_content_directory(&dir)?;
    let filename = script_filename(recipe_name, is_python);
    let file = create_script_file(&directory, &filename, content)?;
    let source = FileSource::capture_file(&file).map_err(io::Error::other)?;
    Ok((filename, source))
}

fn create_script_file(
    directory: &little_clip_core::kernel_interface::PinnedContentDir,
    filename: &str,
    content: &str,
) -> io::Result<fs::File> {
    let file = create_file_in(Path::new(filename), content.as_bytes(), directory)
        .map_err(io::Error::other)?;
    if let Err(error) = file.set_permissions(fs::Permissions::from_mode(0o755)) {
        warn!(%error, filename, "Could not set executable permissions on recipe script");
    }
    Ok(file)
}

/// Updates the `# Recipe: <new_recipe_name>` comment on line 1 of script files
/// referenced by script nodes in the graph. If `duplicate_files` is true (e.g. Save As),
/// copies the script file to a new unique filename and updates `node.props["script_file"]`.
pub fn sync_recipe_script_headers(
    graph: &mut NodeGraph,
    new_recipe_name: &str,
    duplicate_files: bool,
) -> Result<(), std::io::Error> {
    sync_recipe_script_headers_in_dir(graph, new_recipe_name, duplicate_files, &get_recipes_dir())
}

/// Synchronizes script headers using an explicit recipe directory.
pub fn sync_recipe_script_headers_in_dir(
    graph: &mut NodeGraph,
    new_recipe_name: &str,
    duplicate_files: bool,
    dir: &Path,
) -> Result<(), std::io::Error> {
    let script_nodes = graph.nodes.iter_mut().filter(|node| {
        matches!(node.kind, NodeKind::PythonScript | NodeKind::BashCommand)
            && node.props.contains_key("script_file")
    });
    let mut script_nodes: Vec<_> = script_nodes.collect();
    for node in &script_nodes {
        recipe_script_path(dir, &node.props["script_file"])?;
    }
    let dir = ensure_recipes_dir_and_defaults_in(dir)?;
    let directory = pin_content_directory(&dir)?;
    let header = format!("# Recipe: {}", new_recipe_name.replace(['\r', '\n'], " "));

    for node in &mut script_nodes {
        let filename = &node.props["script_file"];
        let is_python = node.kind == NodeKind::PythonScript;
        let file = match open_script_in(&directory, filename) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let filename = create_script_scaffold(new_recipe_name, is_python, &directory)?;
                node.props.insert("script_file".into(), filename);
                continue;
            }
            Err(error) => return Err(error),
        };
        let (content, source) = read_script(file)?;
        let content = updated_script_header(&content, &header);
        if duplicate_files {
            let filename = script_filename(new_recipe_name, is_python);
            create_script_file(&directory, &filename, &content)?;
            node.props.insert("script_file".into(), filename);
        } else {
            source
                .write_in(source.path(), content.as_bytes(), &directory)
                .map_err(io::Error::other)?;
        }
    }
    Ok(())
}

fn updated_script_header(content: &str, header: &str) -> String {
    let mut lines: Vec<&str> = content.lines().collect();
    if let Some(line) = lines
        .iter_mut()
        .take(3)
        .find(|line| line.starts_with("# Recipe:"))
    {
        *line = header;
    } else {
        let index = usize::from(content.starts_with("#!"));
        lines.insert(index, header);
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::types::RecipeInputType;
    use little_clip_core::item::ClipItem;

    #[test]
    fn test_recipe_applicability() {
        let pad_recipe = make_pad_and_caption_recipe();
        assert_eq!(pad_recipe.input_type, RecipeInputType::Image);

        let slug_recipe = make_clean_and_slugify_recipe();
        assert_eq!(slug_recipe.input_type, RecipeInputType::TextOrPrompt);

        let text_item = ClipItem::from_text("Hello world".to_string());
        let img_item = ClipItem::from_image(vec![0; 16], 100, 100, "image/png");

        // Pad and caption expects image
        assert!(pad_recipe.is_applicable(&[&img_item]));
        assert!(!pad_recipe.is_applicable(&[&text_item]));
        assert!(!pad_recipe.is_applicable(&[]));

        // Clean & slugify allows text or prompt (empty or non-text)
        assert!(slug_recipe.is_applicable(&[&text_item]));
        assert!(slug_recipe.is_applicable(&[]));
        assert!(slug_recipe.is_applicable(&[&img_item]));
    }

    #[test]
    fn test_basic_template_recipe() {
        let recipe = make_basic_template_recipe();
        assert_eq!(recipe.name, "Untitled Recipe");
        assert_eq!(recipe.graph.nodes.len(), 2);
        assert_eq!(recipe.graph.connections.len(), 1);
    }

    #[test]
    fn test_script_scaffold_and_sync() {
        let py_file = create_script_file_scaffold("My Cool Recipe", true).unwrap();
        let sh_file = create_script_file_scaffold("My Cool Recipe", false).unwrap();

        let dir = get_recipes_dir();
        let py_path = dir.join(&py_file);
        let sh_path = dir.join(&sh_file);

        let py_content = fs::read_to_string(&py_path).unwrap();
        assert!(py_content.contains("# Recipe: My Cool Recipe"));
        assert!(py_content.contains("import sys"));

        let sh_content = fs::read_to_string(&sh_path).unwrap();
        assert!(sh_content.contains("# Recipe: My Cool Recipe"));

        // Test sync headers without duplicating
        let mut node = instantiate_template(find_template("script_python").unwrap(), [0.0, 0.0]);
        node.props
            .insert("script_file".to_string(), py_file.clone());
        let mut graph = NodeGraph {
            nodes: vec![node],
            connections: vec![],
            pan: [0.0, 0.0],
            zoom: 1.0,
        };

        sync_recipe_script_headers(&mut graph, "Renamed Recipe", false).unwrap();
        let updated_py = fs::read_to_string(&py_path).unwrap();
        assert!(updated_py.starts_with("# Recipe: Renamed Recipe"));

        // Clean up test files
        let _ = fs::remove_file(py_path);
        let _ = fs::remove_file(sh_path);
    }

    #[test]
    fn script_sync_rejects_out_of_directory_references_without_changing_files() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("recipes");
        fs::create_dir(&dir).unwrap();
        let outside = temp.path().join("outside.py");
        let original = "# Recipe: Before\nprint('unchanged')\n";
        fs::write(&outside, original).unwrap();
        fs::write(dir.join("local.py"), original).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("alias.py")).unwrap();

        let mut node = instantiate_template(find_template("script_python").unwrap(), [0.0, 0.0]);
        for filename in [outside.to_str().unwrap(), "../outside.py", "alias.py"] {
            node.props.insert("script_file".into(), filename.into());
            let mut graph = NodeGraph {
                nodes: vec![node.clone()],
                connections: vec![],
                pan: [0.0, 0.0],
                zoom: 1.0,
            };
            for copy in [false, true] {
                assert!(
                    sync_recipe_script_headers_in_dir(&mut graph, "After", copy, &dir).is_err()
                );
                assert_eq!(graph.nodes[0].props["script_file"], filename);
            }
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), original);
        assert_eq!(fs::read_to_string(dir.join("local.py")).unwrap(), original);
        assert!(read_recipe_script(&dir, "alias.py").is_err());
        assert!(open_recipe_script(&dir, "alias.py").is_err());
        assert_eq!(read_recipe_script(&dir, "local.py").unwrap().0, original);
    }

    #[test]
    fn test_save_recipe_collision_prevention() {
        let recipe1 = Recipe {
            name: "Collision Test".to_string(),
            description: "First recipe".to_string(),
            input_type: RecipeInputType::Any,
            tags: vec![],
            graph: NodeGraph {
                nodes: vec![],
                connections: vec![],
                pan: [0.0, 0.0],
                zoom: 1.0,
            },
        };
        let recipe2 = Recipe {
            name: "Collision_Test".to_string(),
            description: "Second recipe differing only in slug separator".to_string(),
            input_type: RecipeInputType::Any,
            tags: vec![],
            graph: NodeGraph {
                nodes: vec![],
                connections: vec![],
                pan: [0.0, 0.0],
                zoom: 1.0,
            },
        };

        let path1 = save_recipe(&recipe1).expect("saved first recipe");
        let path2 = save_recipe(&recipe2).expect("saved second recipe");

        assert_ne!(path1, path2, "Colliding names must produce distinct files");
        assert!(path1.exists());
        assert!(path2.exists());

        // Resaving recipe1 should update path1 in place without creating a new file
        let path1_again = save_recipe(&recipe1).expect("resaved first recipe");
        assert_eq!(path1, path1_again);

        // Cleanup
        let _ = fs::remove_file(path1);
        let _ = fs::remove_file(path2);
    }

    #[test]
    fn explicit_recipe_directory_saves_loads_and_syncs_script_nodes() {
        let temp_dir = tempfile::tempdir().unwrap();
        let dir = temp_dir.path();
        let script_name = create_script_file_scaffold_in_dir("Before", true, dir).unwrap();
        let mut script_node =
            instantiate_template(find_template("script_python").unwrap(), [0.0, 0.0]);
        script_node
            .props
            .insert("script_file".to_string(), script_name);
        let mut graph = NodeGraph {
            nodes: vec![script_node],
            connections: Vec::new(),
            pan: [0.0, 0.0],
            zoom: 1.0,
        };

        sync_recipe_script_headers_in_dir(&mut graph, "After", true, dir).unwrap();
        let script_name = graph.nodes[0].props.get("script_file").unwrap();
        let script_text = fs::read_to_string(dir.join(script_name)).unwrap();
        assert!(script_text.starts_with("# Recipe: After"));

        let recipe = Recipe {
            name: "After".to_string(),
            description: "Explicit directory test".to_string(),
            input_type: RecipeInputType::Any,
            tags: vec!["custom".to_string()],
            graph: graph.clone(),
        };
        let path = save_recipe_in_dir(&recipe, dir).unwrap();
        assert_eq!(path.parent(), Some(dir));
        let loaded = load_recipes_in_dir(dir)
            .into_iter()
            .find(|saved| saved.name == "After")
            .expect("saved recipe reloads from explicit directory");
        assert_eq!(loaded.graph, graph);
    }
}
