//! Bounded, Hugo-aware local asset resolution for rendered Markdown documents.
use crate::{
    file_source::FileSource,
    kernel_interface::{DocumentResources, pin_content_directory},
};
use std::{
    borrow::Cow,
    path::{Component, Path, PathBuf},
};

const MAX_HUGO_ANCESTORS: usize = 8;
const MAX_THEME_DIRS: usize = 16;
const MAX_DIR_SCAN: usize = 1024;

fn document_base_dir(doc_path: &Path) -> &Path {
    if doc_path.is_dir() {
        doc_path
    } else {
        doc_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
}

/// Locate a passive image beneath the document directory or a Hugo resource root.
/// A leading slash names a site resource. Never interpret it as a host filename.
pub fn resolve_document_asset(doc_path: &Path, reference: &str) -> Option<FileSource> {
    let dir = document_base_dir(doc_path);
    let resources = DocumentResources::in_directory(dir).ok()?;
    for name in clean_reference_variants(reference)? {
        if !name.starts_with('/')
            && let Ok(file) = resources.pin(Path::new(&name))
        {
            return FileSource::capture_file(&file).ok();
        }
        if let Some(found) = resolve_in_hugo_ancestors(dir, &name, true) {
            return Some(found);
        }
    }
    None
}

/// Resolves an internal Markdown or HTML document link relative to `doc_path`.
///
/// Relative links check beside the document first (clamped to the enclosing Hugo
/// site root when present), supporting omitted Markdown extensions, case-insensitive
/// Hugo segments, and `_index.md` / `index.md` / `_index.html` section bundles.
/// Site-root links (`/...`) and rootless Hugo `ref`/`relref` targets search up to
/// [`MAX_HUGO_ANCESTORS`] `content/` directories. Links to the originating file
/// resolve when they include a fragment. Fragment-only links belong to the
/// current viewer. External URIs and traversal escapes return `None`.
pub fn resolve_document_link(doc_path: &Path, reference: &str) -> Option<PathBuf> {
    let candidates = clean_reference_variants(reference)?;
    let doc_dir = document_base_dir(doc_path);
    let hugo_roots = collect_hugo_content_roots(doc_dir);
    let site_ceiling = hugo_roots
        .iter()
        .find(|(_, content)| doc_dir.starts_with(content))
        .map(|(site, _)| site.as_path());
    let self_identity = (!doc_path.is_dir()).then(|| canonical_or_normalized(doc_path));

    for cleaned in candidates {
        let found = (!cleaned.starts_with('/'))
            .then(|| resolve_relative_target(doc_dir, site_ceiling, &cleaned))
            .flatten()
            .or_else(|| {
                hugo_roots
                    .iter()
                    .find_map(|(_, content)| resolve_content_target(content, content, &cleaned))
            })
            .or_else(|| {
                resolve_in_hugo_ancestors(doc_dir, &cleaned, false)
                    .map(|source| source.path().to_owned())
            });
        if let Some(path) = found
            && (reference
                .split_once('#')
                .is_some_and(|(_, fragment)| !fragment.is_empty())
                || self_identity
                    .as_ref()
                    .is_none_or(|self_id| canonical_or_normalized(&path) != *self_id))
        {
            return Some(path);
        }
    }
    None
}

/// Decodes a nonempty fragment without changing its case or interpreting it as a path.
pub fn document_link_fragment(reference: &str) -> Option<String> {
    let (_, fragment) = reference.split_once('#')?;
    (!fragment.is_empty()).then(|| percent_decode(fragment).into_owned())
}

fn clean_reference_variants(reference: &str) -> Option<Vec<String>> {
    let mut trimmed = reference.trim();
    if trimmed.starts_with('<') && trimmed.ends_with('>') && trimmed.len() >= 2 {
        trimmed = trimmed[1..trimmed.len() - 1].trim();
    }
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.contains('\0') {
        return None;
    }
    if is_blocked_uri_scheme(trimmed) {
        return None;
    }

    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);

    let mut out = Vec::new();
    for raw in [without_query, trimmed] {
        let decoded = percent_decode(raw);
        let decoded = decoded.trim();
        if decoded.is_empty()
            || decoded.starts_with('#')
            || decoded.contains('\0')
            || is_blocked_uri_scheme(decoded)
        {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == decoded) {
            out.push(decoded.to_owned());
        }
    }
    (!out.is_empty()).then_some(out)
}

fn is_blocked_uri_scheme(value: &str) -> bool {
    value.starts_with("//")
        || value
            .split('/')
            .next()
            .is_some_and(|head| head.contains(':'))
}

fn percent_decode(input: &str) -> Cow<'_, str> {
    percent_encoding::percent_decode_str(input)
        .decode_utf8()
        .unwrap_or(Cow::Borrowed(input))
}

fn try_regular_file(path: PathBuf) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(&path).ok()?;
    if is_system_path(&canon) {
        return None;
    }
    crate::file_source::FileSource::capture(&path)
        .ok()
        .map(|_| path)
}

fn resolve_in_hugo_ancestors(
    doc_dir: &Path,
    rel: &str,
    include_public: bool,
) -> Option<FileSource> {
    let name = DocumentResources::relative(rel.trim_start_matches('/')).ok()?;
    let roots: &[&str] = if include_public {
        &["static", "assets", "public"]
    } else {
        &["static", "assets"]
    };
    for site in doc_dir.ancestors().take(MAX_HUGO_ANCESTORS + 1) {
        // Do not search unrelated ancestor trees for an ordinary local document.
        if !site.join("content").is_dir() {
            continue;
        }
        let resources = DocumentResources::in_directory(site).ok()?;
        let lookup = |path: &Path| {
            let file = resources.pin(path).ok()?;
            FileSource::capture_file(&file).ok()
        };
        for root in roots {
            if let Some(file) = lookup(&Path::new(root).join(name)) {
                return Some(file);
            }
            if name.starts_with(root)
                && let Some(file) = lookup(name)
            {
                return Some(file);
            }
        }
        if let Ok(themes) = pin_content_directory(&site.join("themes"))
            && let Ok(entries) = std::fs::read_dir(themes.anchor())
        {
            for theme in entries.take(MAX_THEME_DIRS).flatten() {
                let dir = Path::new("themes").join(theme.file_name());
                for root in ["static", "assets"] {
                    if let Some(file) = lookup(&dir.join(root).join(name)) {
                        return Some(file);
                    }
                }
            }
        }
        break;
    }
    None
}

fn is_system_path(path: &Path) -> bool {
    const SYSTEM_PREFIXES: &[&str] = &[
        "/etc", "/proc", "/sys", "/dev", "/run", "/var", "/bin", "/sbin", "/usr", "/boot", "/lib",
        "/lib64",
    ];
    SYSTEM_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

fn collect_hugo_content_roots(doc_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut roots = Vec::new();
    for ancestor in doc_dir.ancestors().take(MAX_HUGO_ANCESTORS + 1) {
        let content = ancestor.join("content");
        if content.is_dir() {
            roots.push((ancestor.to_path_buf(), content));
        }
    }
    roots
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        let mut out = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    })
}

fn resolve_relative_target(doc_dir: &Path, ceiling: Option<&Path>, rel: &str) -> Option<PathBuf> {
    if let Some(root) = ceiling {
        return resolve_content_target(doc_dir, root, rel);
    }
    let joined = doc_dir.join(rel);
    if is_system_path(&joined) {
        return None;
    }
    let parent = std::fs::canonicalize(joined.parent()?).ok()?;
    let leaf = joined.file_name()?.to_str()?;
    resolve_document_leaf(&parent, leaf)
}

fn resolve_content_target(base: &Path, ceiling: &Path, rel: &str) -> Option<PathBuf> {
    let mut segments: Vec<_> = base.strip_prefix(ceiling).ok()?.iter().collect();
    for component in Path::new(rel.trim_start_matches('/')).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                segments.pop()?;
            }
            Component::Normal(part) => segments.push(part),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let path = if let Some((leaf, parents)) = segments.split_last() {
        let mut dir = ceiling.to_path_buf();
        for segment in parents {
            dir = match segment.to_str() {
                Some(name) => find_subdir_ci(&dir, name)?,
                None => dir.join(segment),
            };
        }
        resolve_document_leaf(&dir, leaf.to_str()?)?
    } else {
        find_bundle_index(ceiling)?
    };
    let root = DocumentResources::in_directory(ceiling).ok()?;
    root.pin(path.strip_prefix(ceiling).ok()?).ok()?;
    Some(path)
}

/// Prefer exact spellings, then scan once for the first usable name in
/// candidate order. A missing bundle should not rescan a directory per suffix.
fn find_entry_ci(
    dir: &Path,
    names: &[impl AsRef<str>],
    accept: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(found) = names
        .iter()
        .find_map(|name| accept(dir.join(name.as_ref())))
    {
        return Some(found);
    }
    let pinned = pin_content_directory(dir).ok()?;
    let entries = std::fs::read_dir(pinned.anchor()).ok()?;
    let mut best = None;
    let mut limit = names.len();
    for entry in entries.take(MAX_DIR_SCAN).flatten() {
        let name = entry.file_name();
        if let Some(actual) = name.to_str()
            && let Some(rank) = names[..limit]
                .iter()
                .position(|s| actual.eq_ignore_ascii_case(s.as_ref()))
            && let Some(found) = accept(dir.join(&name))
        {
            if rank == 0 {
                return Some(found);
            }
            best = Some(found);
            limit = rank;
        }
    }
    best
}

fn find_subdir_ci(dir: &Path, segment: &str) -> Option<PathBuf> {
    find_entry_ci(dir, &[segment], |path| {
        (!is_system_path(&path) && pin_content_directory(&path).is_ok()).then_some(path)
    })
}

fn find_bundle_index(dir: &Path) -> Option<PathBuf> {
    const INDEX_CANDIDATES: &[&str] = &[
        "_index.md",
        "index.md",
        "_index.markdown",
        "index.markdown",
        "_index.mdx",
        "index.mdx",
        "_index.html",
        "index.html",
        "_index.htm",
        "index.htm",
        "README.md",
        "readme.md",
    ];
    find_entry_ci(dir, INDEX_CANDIDATES, try_regular_file)
}

fn resolve_document_leaf(dir: &Path, leaf: &str) -> Option<PathBuf> {
    if is_system_path(dir) {
        return None;
    }
    if let Some(exact) = find_entry_ci(dir, &[leaf], try_regular_file) {
        return Some(exact);
    }

    const DOC_EXTENSIONS: [&str; 6] = ["md", "markdown", "mdx", "html", "htm", "txt"];
    let stem = leaf
        .strip_suffix(".html")
        .or_else(|| leaf.strip_suffix(".HTML"))
        .or_else(|| leaf.strip_suffix(".htm"))
        .or_else(|| leaf.strip_suffix(".HTM"))
        .unwrap_or(leaf);
    let candidates = DOC_EXTENSIONS.map(|ext| format!("{stem}.{ext}"));
    find_entry_ci(dir, &candidates, try_regular_file)
        .or_else(|| find_bundle_index(&find_subdir_ci(dir, stem)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_hugo_static_assets_across_nested_content_dirs() {
        let root = tempfile::tempdir().unwrap();
        let nested_md = root
            .path()
            .join("content/Engineering/Networking/security.md");
        let bundle_md = root.path().join("content/projects/floppytron/index.md");
        std::fs::create_dir_all(nested_md.parent().unwrap()).unwrap();
        std::fs::create_dir_all(bundle_md.parent().unwrap()).unwrap();
        std::fs::write(&nested_md, "# Security\n").unwrap();
        std::fs::write(&bundle_md, "# Floppytron\n").unwrap();

        let static_img = root
            .path()
            .join("static/nonfree/permissiongranted/phyxius.webp");
        let space_img = root.path().join("static/design/my diagram.png");
        let asset_img = root.path().join("assets/diagrams/arch.svg");
        let bundle_img = root.path().join("content/projects/floppytron/floppy.jpg");
        std::fs::create_dir_all(static_img.parent().unwrap()).unwrap();
        std::fs::create_dir_all(space_img.parent().unwrap()).unwrap();
        std::fs::create_dir_all(asset_img.parent().unwrap()).unwrap();
        std::fs::write(&static_img, b"webp").unwrap();
        std::fs::write(&space_img, b"png").unwrap();
        std::fs::write(&asset_img, b"<svg/>").unwrap();
        std::fs::write(&bundle_img, b"jpg").unwrap();

        assert_eq!(
            resolve_document_asset(
                &nested_md,
                "/nonfree/permissiongranted/phyxius.webp?v=2#hero"
            ),
            FileSource::capture(&static_img).ok()
        );
        assert_eq!(
            resolve_document_asset(&nested_md, "nonfree/permissiongranted/phyxius.webp"),
            FileSource::capture(&static_img).ok()
        );
        assert_eq!(
            resolve_document_asset(&nested_md, "/design/my%20diagram.png"),
            FileSource::capture(&space_img).ok()
        );
        assert_eq!(
            resolve_document_asset(&nested_md, "/diagrams/arch.svg"),
            FileSource::capture(&asset_img).ok()
        );
        assert_eq!(
            resolve_document_asset(&bundle_md, "floppy.jpg"),
            FileSource::capture(&bundle_img).ok()
        );
    }

    #[test]
    fn rejects_external_schemes_and_traversal_escapes() {
        let root = tempfile::tempdir().unwrap();
        let md = root.path().join("site/content/post.md");
        std::fs::create_dir_all(md.parent().unwrap()).unwrap();
        std::fs::create_dir_all(root.path().join("site/static")).unwrap();
        std::fs::write(&md, "# Test\n").unwrap();
        let outside = root.path().join("secret.png");
        std::fs::write(&outside, b"png").unwrap();

        std::os::unix::fs::symlink(&outside, md.parent().unwrap().join("alias.png")).unwrap();
        std::os::unix::fs::symlink(&outside, root.path().join("site/static/alias.png")).unwrap();
        for blocked in [
            "alias.png",
            "/alias.png",
            "../../secret.png",
            outside.to_str().unwrap(),
            "https://example.com/a.png",
            "http://example.com/a.png",
            "file:///etc/passwd",
            "data:image/png;base64,AAAA",
            "javascript:alert(1)",
            "/../../../../etc/passwd",
            "/../../secret.png",
            "#section-anchor",
        ] {
            assert_eq!(
                resolve_document_asset(&md, blocked),
                None,
                "reference {blocked:?} must be rejected"
            );
        }
    }

    #[test]
    fn resolves_internal_hugo_and_relative_document_links_and_blocks_self_or_escapes() {
        let root = tempfile::tempdir().unwrap();
        let site = root.path().join("site");
        let content = site.join("content");
        let home = content.join("_index.md");
        let webdev = content.join("webdev.md");
        let eng_index = content.join("Engineering/_index.html");
        let eng_page = content.join("Engineering/Engineering.md");
        let plugin = content.join("Music/Software/plugin.md");
        let bundle = content.join("musiclog/uniquode/index.md");
        let toki = content.join("Other/Conlangs/tokipona.md");
        let outside = site.join("README.md");
        let parent_secret = root.path().join("secret.md");

        for p in [
            &home,
            &webdev,
            &eng_index,
            &eng_page,
            &plugin,
            &bundle,
            &toki,
            &outside,
            &parent_secret,
        ] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "# Doc\n").unwrap();
        }

        // Case-insensitive Hugo content routes, trailing slashes, anchors, and bundles.
        assert_eq!(
            resolve_document_link(&webdev, "/engineering/engineering"),
            Some(eng_page.clone())
        );
        assert_eq!(
            resolve_document_link(&webdev, "/engineering/#int"),
            Some(eng_index.clone())
        );
        assert_eq!(
            resolve_document_link(&webdev, "/music/software/plugin/"),
            Some(plugin.clone())
        );
        assert_eq!(
            resolve_document_link(&webdev, "/musiclog/uniquode/"),
            Some(bundle.clone())
        );
        assert_eq!(resolve_document_link(&webdev, "/"), Some(home.clone()));
        // Rootless `relref`-style paths resolve against `content/`.
        assert_eq!(
            resolve_document_link(&plugin, "Other/conlangs/tokipona#grammar"),
            Some(toki.clone())
        );
        // Relative navigation between docs inside the site.
        assert_eq!(
            resolve_document_link(&plugin, "../../Engineering/Engineering.md"),
            Some(eng_page.clone())
        );
        // Hugo static assets linked directly resolve, while stale build outputs in `public/` do not.
        let static_diagram = site.join("static/images/cpu.svg");
        let public_stale = site.join("public/stale.html");
        std::fs::create_dir_all(static_diagram.parent().unwrap()).unwrap();
        std::fs::create_dir_all(public_stale.parent().unwrap()).unwrap();
        std::fs::write(&static_diagram, b"<svg/>").unwrap();
        std::fs::write(&public_stale, b"<html/>").unwrap();
        assert_eq!(
            resolve_document_link(&webdev, "/images/cpu.svg"),
            Some(static_diagram)
        );
        assert_eq!(resolve_document_link(&webdev, "/stale.html"), None);

        assert_eq!(
            resolve_document_link(&webdev, "/webdev/#section"),
            Some(webdev.clone())
        );
        assert_eq!(
            document_link_fragment("/webdev/#caf%C3%A9"),
            Some("café".into())
        );
        let outside = root.path().join("outside.md");
        std::fs::write(&outside, "outside").unwrap();
        std::os::unix::fs::symlink(&outside, content.join("alias.md")).unwrap();
        assert_eq!(resolve_document_link(&webdev, "/alias"), None);
        std::fs::remove_file(&home).unwrap();
        std::os::unix::fs::symlink(&outside, &home).unwrap();
        assert_eq!(resolve_document_link(&webdev, "/"), None);
        // Without a destination fragment, opening the current file again is unnecessary.
        for non_navigable in [
            "/webdev",
            "#section",
            "https://example.com/engineering",
            "mailto:user@example.com",
            "youtube.com",
            "/missing/page",
            "/../../../../etc/passwd",
            "../../../secret.md",
        ] {
            assert_eq!(
                resolve_document_link(&webdev, non_navigable),
                None,
                "reference {non_navigable:?} should not resolve internally"
            );
        }

        // Non-Hugo relative docs still resolve sibling and parent markdown files.
        let repo_dir = root.path().join("repo");
        let repo_readme = repo_dir.join("README.md");
        let repo_guide = repo_dir.join("docs/guide.md");
        std::fs::create_dir_all(repo_guide.parent().unwrap()).unwrap();
        std::fs::write(&repo_readme, "# Repo\n").unwrap();
        std::fs::write(&repo_guide, "# Guide\n").unwrap();
        assert_eq!(
            resolve_document_link(&repo_guide, "../README.md"),
            Some(repo_readme)
        );
        assert_eq!(resolve_document_link(&repo_guide, "guide.md"), None);
        assert_eq!(document_base_dir(Path::new("README.md")), Path::new("."));

        #[cfg(unix)]
        {
            let sys_link = repo_dir.join("docs/hosts.png");
            if std::path::Path::new("/etc/hosts").exists()
                && std::os::unix::fs::symlink("/etc/hosts", &sys_link).is_ok()
            {
                assert_eq!(resolve_document_asset(&repo_guide, "hosts.png"), None);
                assert_eq!(resolve_document_link(&repo_guide, "hosts.png"), None);
            }
        }
    }
}
