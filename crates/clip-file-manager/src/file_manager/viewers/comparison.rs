use super::{Loaded, Viewers};
use crate::file_manager::{engineering_compare, search::SourceGuard};
use little_clip_ops::diff::resolve_diff_target_from_path;
use std::{collections::HashMap, path::PathBuf};

impl Viewers {
    pub(in crate::file_manager) fn open_comparison(
        &mut self,
        paths: [PathBuf; 2],
        guards: HashMap<PathBuf, SourceGuard>,
    ) {
        if self.active() {
            return;
        }
        self.start_loading(paths[0].clone(), false, false, move |cancelled| {
            let ordinary = guards.is_empty();
            let engineering = || {
                engineering_compare::Viewer::load(paths.to_vec(), cancelled)
                    .map(|view| (Loaded::EngineeringComparison(Box::new(view)), None))
            };
            if ordinary
                && paths
                    .iter()
                    .any(|path| engineering_compare::supports_semantic_comparison(path, cancelled))
            {
                return engineering();
            }

            let read = |path: &PathBuf| {
                SourceGuard::read_checked(guards.get(path), cancelled, || {
                    resolve_diff_target_from_path(path).ok_or_else(|| {
                        format!(
                            "Cannot compare '{}'. Expected a readable image or text file.",
                            path.display()
                        )
                    })
                })
            };
            let pair =
                read(&paths[0]).and_then(|base| read(&paths[1]).map(|revised| [base, revised]));
            match pair {
                Ok(pair) if pair[0].is_image() == pair[1].is_image() => {
                    Ok((Loaded::Comparison(pair), None))
                }
                // The ordinary-file viewer can compare bytes when a pair has no shared studio.
                _ if ordinary => engineering(),
                Err(error) => Err(error),
                _ => Err("Select two image files or two text files to compare.".into()),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ViewerSession, tests::finish_loading};
    use super::*;

    #[test]
    fn compare_opens_svg_and_svgz_in_the_shared_vector_viewer() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("base.svgz");
        let revised = root.path().join("revised.svg");
        std::fs::write(
            &base,
            include_bytes!("../../../../little-clip-core/tests/fixtures/panels.svgz"),
        )
        .unwrap();
        std::fs::write(
            &revised,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect x=".125" width="32" height="32"/></svg>"#,
        )
        .unwrap();
        let mut viewers = Viewers::default();
        viewers.open_comparison([base, revised], HashMap::new());
        finish_loading(&mut viewers, &egui::Context::default());
        let Some(ViewerSession::Comparison(state)) = &viewers.session else {
            panic!("expected compare viewer, got {:?}", viewers.error);
        };
        assert!(state.is_svg());
        assert!(viewers.request_close());
        assert!(!viewers.active());
    }

    #[test]
    fn compare_routes_asc_signatures_to_text_and_keeps_binary_pairs_available() {
        let root = tempfile::tempdir().unwrap();
        let signatures = ["base.asc", "revised.asc"].map(|name| root.path().join(name));
        for (path, body) in signatures.iter().zip(["QmFzZQ==", "UmV2aXNlZA=="]) {
            std::fs::write(
                path,
                format!("-----BEGIN PGP SIGNATURE-----\n\n{body}\n-----END PGP SIGNATURE-----\n"),
            )
            .unwrap();
        }
        let binary = ["base.bin", "revised.bin"].map(|name| root.path().join(name));
        for (path, bytes) in binary.iter().zip([[0xff, 0], [0xff, 1]]) {
            std::fs::write(path, bytes).unwrap();
        }

        let ctx = egui::Context::default();
        let mut viewers = Viewers::default();
        viewers.open_comparison(signatures, HashMap::new());
        finish_loading(&mut viewers, &ctx);
        assert!(matches!(
            viewers.session,
            Some(ViewerSession::Comparison(_))
        ));
        assert!(viewers.request_close());

        viewers.open_comparison(binary, HashMap::new());
        finish_loading(&mut viewers, &ctx);
        assert!(matches!(
            viewers.session,
            Some(ViewerSession::EngineeringComparison(_))
        ));
    }
}
