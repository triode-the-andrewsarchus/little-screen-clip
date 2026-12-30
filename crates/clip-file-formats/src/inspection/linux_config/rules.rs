//! Parse quoted rule expressions into declared matches and assignments.
//! Commands, substitutions, control flow and device attributes remain inert.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

// An anchored token consumes quoted commas and escaped quotes as value data.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^([A-Z_]+)(?:\{[^}\n]*\})?\s*(==|!=|\+=|-=|:=|=)\s*[ie]{0,2}"(?:[^"\\]|\\.)*""#)
        .expect("constant udev token expression")
});

fn known(key: &str) -> bool {
    matches!(
        key,
        "ACTION"
            | "DEVPATH"
            | "KERNEL"
            | "KERNELS"
            | "SYMLINK"
            | "NAME"
            | "ENV"
            | "CONST"
            | "TAG"
            | "TAGS"
            | "SUBSYSTEM"
            | "SUBSYSTEMS"
            | "DRIVER"
            | "DRIVERS"
            | "ATTR"
            | "ATTRS"
            | "SYSCTL"
            | "TEST"
            | "PROGRAM"
            | "RESULT"
            | "OWNER"
            | "GROUP"
            | "MODE"
            | "SECLABEL"
            | "RUN"
            | "LABEL"
            | "GOTO"
            | "IMPORT"
            | "OPTIONS"
            | "DEVLINKS"
            | "LOG"
    )
}

pub(super) fn recognizes(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .and_then(|line| TOKEN.captures(line))
        .is_some_and(|c| known(&c[1]))
}

#[derive(Default)]
struct Rule<'a> {
    matches: Vec<&'a str>,
    assignments: Vec<&'a str>,
}

impl<'a> Rule<'a> {
    fn parse(mut line: &'a str) -> Option<Self> {
        let mut rule = Self::default();
        line = line.trim();
        while !line.is_empty() {
            let c = TOKEN.captures(line)?;
            let key = &c[1];
            if !known(key) {
                return None;
            }
            let token = c.get(0)?.as_str();
            if matches!(&c[2], "==" | "!=") || matches!(key, "PROGRAM" | "IMPORT") {
                rule.matches.push(token);
            } else {
                rule.assignments.push(token);
            }
            line = line[token.len()..].trim_start();
            if line.is_empty() || line.starts_with('#') {
                break;
            }
            line = line.strip_prefix(',')?.trim_start_matches([',', ' ', '\t']);
        }
        Some(rule)
    }

    fn draw(&self, diagram: &mut Diagram, index: usize, line: &str) -> Result<()> {
        let y = (index % 8) as f32 * 40.;
        if index.is_multiple_of(8) {
            diagram.sheet(&format!("Rules from {}", index + 1))?;
        }
        let matches = label(&self.matches, "Any device");
        let actions = label(&self.assignments, "No assignment");
        let detail = format!(
            "Matches\n{}\n\nAssignments\n{}\n\nSaved rule\n{line}",
            self.matches.join("\n"),
            self.assignments.join("\n")
        );
        let id = diagram.node(&matches, &actions, &detail, None, Some([0., y]))?;
        diagram.node(
            &actions,
            &format!("Rule {}", index + 1),
            line,
            Some(id),
            Some([205., y]),
        )?;
        Ok(())
    }
}

fn label(tokens: &[&str], default: &str) -> String {
    let Some(first) = tokens.first() else {
        return default.into();
    };
    let short = &first[..first.floor_char_boundary(100)];
    if tokens.len() == 1 {
        short.into()
    } else {
        format!("{short}  +{}", tokens.len() - 1)
    }
}

pub(super) fn render(source: &mut Source, token: &AtomicBool) -> Result<(Diagram, String)> {
    let mut diagram = Diagram::new("udev rules");
    let (mut count, mut matches, mut assignments) = (0usize, 0, 0);
    for line in &source.statements {
        check(token)?;
        // Reserve sheets for preserved comments and unparsed lines.
        if count >= 254 * 8 {
            source.partial = true;
            break;
        }
        let Some(rule) = Rule::parse(line) else {
            source.unknown.push(line.clone());
            continue;
        };
        rule.draw(&mut diagram, count, line)?;
        count += 1;
        matches += rule.matches.len();
        assignments += rule.assignments.len();
    }
    if count == 0 {
        return Err("No complete udev rules".into());
    }
    let summary = format!("Rules {count} · Matches {matches} · Assignments {assignments}");
    Ok((diagram, summary))
}
