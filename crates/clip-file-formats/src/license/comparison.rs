//! Prepare highlights once, on the file load or accepted save worker. Keep
//! every edited token, including line endings and a missing final newline.
use super::{Match, Quality, recognize};
pub use similar::ChangeTag as Side;
use similar::TextDiff;
use std::{path::Path, time::Duration};

#[derive(Debug)]
pub struct Comparison {
    pub matched: Match,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug)]
pub struct Hunk {
    pub template_line: usize,
    pub saved_line: usize,
    pub fragments: Vec<Fragment>,
}

#[derive(Debug)]
pub struct Fragment {
    pub side: Side,
    pub text: String,
}

pub fn compare(path: &Path, text: &str) -> Option<Comparison> {
    let matched = recognize(path, text)?;
    let hunks = if matched.quality == Quality::Exact {
        Vec::new()
    } else {
        differences(&matched.template.text, text)
    };
    Some(Comparison { matched, hunks })
}

fn lines<'a>(tokens: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let mut result = vec![1];
    for token in tokens {
        result.push(result.last().unwrap() + token.matches('\n').count());
    }
    result
}

fn differences(template: &str, text: &str) -> Vec<Hunk> {
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(100))
        .diff_words(template, text);
    let old = lines(diff.iter_old_slices());
    let new = lines(diff.iter_new_slices());
    let mut result = Vec::new();
    for group in diff.grouped_ops(16) {
        let Some(first) = group.iter().find(|op| op.tag() != similar::DiffTag::Equal) else {
            continue;
        };
        let mut fragments: Vec<Fragment> = Vec::new();
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            if let Some(last) = fragments.last_mut()
                && last.side == change.tag()
            {
                last.text.push_str(change.value());
            } else {
                fragments.push(Fragment {
                    side: change.tag(),
                    text: change.value().to_owned(),
                });
            }
        }
        result.push(Hunk {
            template_line: old[first.old_range().start],
            saved_line: new[first.new_range().start],
            fragments,
        });
    }
    result
}
