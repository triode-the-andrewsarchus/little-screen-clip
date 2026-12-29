//! Typed math input only. Herbie runs locally as a cancellable command.
use super::super::calculator::expression::{Expr, parse};
use super::{Ui, card, copy, field};
use little_clip_core::{CommandRequest, command_available, jobs::task::Task};
use std::{collections::BTreeSet, path::PathBuf, sync::atomic::AtomicBool, time::Duration};

const EXAMPLES: [(&str, &str, &str, &str); 3] = [
    ("Cancellation", "sqrt(x + 1) - sqrt(x)", "0", "1e20"),
    ("Near zero", "exp(x) - 1", "1e-12", "0.01"),
    ("Overflow", "sqrt(x^2 + y^2)", "1", "1e200"),
];
#[derive(Clone, PartialEq)]
struct Problem {
    source: String,
    lo: String,
    hi: String,
    single: bool,
}
impl Problem {
    fn example(i: usize) -> Self {
        let (_, source, lo, hi) = EXAMPLES[i];
        Self {
            source: source.into(),
            lo: lo.into(),
            hi: hi.into(),
            single: false,
        }
    }
    fn fpcore(&self) -> Result<String, String> {
        let bound = |s: &str| {
            s.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && (!self.single || (*v as f32).is_finite()))
                .ok_or("Enter finite numeric bounds for this precision.")
        };
        let (lo, hi) = (bound(&self.lo)?, bound(&self.hi)?);
        if lo >= hi || (self.single && lo as f32 >= hi as f32) {
            return Err("Choose a lower limit below the upper limit.".into());
        }
        let mut vars = BTreeSet::new();
        let body = lower(&parse(&self.source)?, &mut vars)?;
        if vars.is_empty() || vars.len() > 8 {
            return Err("Use one to eight variables in the expression.".into());
        }
        let mut conditions = vars
            .iter()
            .map(|v| format!("(<= {lo:e} {v} {hi:e})"))
            .collect::<Vec<_>>()
            .join(" ");
        if vars.len() > 1 {
            conditions = format!("(and {conditions})");
        }
        let args = vars.into_iter().collect::<Vec<_>>().join(" ");
        let precision = if self.single { "binary32" } else { "binary64" };
        Ok(format!(
            "(FPCore ({args}) :precision {precision} :pre {conditions} {body})"
        ))
    }
}
fn lower(expr: &Expr, vars: &mut BTreeSet<String>) -> Result<String, String> {
    let name = expr.0.as_str();
    if expr.1.is_empty() {
        return match name {
            "pi" | "PI" => Ok("PI".into()),
            "e" | "E" => Ok("E".into()),
            "set" | "list" => Err("Herbie requires scalar expressions.".into()),
            n if let Ok(value) = n.parse::<f64>() => {
                if value.is_finite() {
                    Ok(n.into())
                } else {
                    Err("Use finite numeric constants.".into())
                }
            }
            n if n.starts_with(|c: char| c.is_ascii_lowercase())
                && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                vars.insert(n.into());
                Ok(n.into())
            }
            _ => Err("Use variables beginning with a lowercase letter.".into()),
        };
    }
    let op = match (name, expr.1.len()) {
        ("neg", 1) => "-",
        ("abs", 1) => "fabs",
        ("ln", 1) => "log",
        ("^", 2) => "pow",
        (
            "sqrt" | "cbrt" | "fabs" | "exp" | "exp2" | "expm1" | "log" | "log1p" | "log2"
            | "log10" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh"
            | "erf" | "erfc" | "floor" | "ceil",
            1,
        )
        | ("+" | "-" | "*" | "/" | "pow" | "hypot" | "atan2" | "fmin" | "fmax", 2)
        | ("fma", 3) => name,
        _ => {
            return Err(format!(
                "Unsupported function or argument count for {name}."
            ));
        }
    };
    let args = expr
        .1
        .iter()
        .map(|e| lower(e, vars))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("({op} {})", args.join(" ")))
}
fn command() -> Result<CommandRequest, String> {
    let local = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join(".local/share/little-screen-clip/herbie/racket/bin/herbie"));
    if let Some(path) = command_available("herbie").or_else(|| local.filter(|p| p.is_file())) {
        return Ok(CommandRequest::new(path));
    }
    command_available("racket")
        .map(|r| CommandRequest::new(r).args(["-l", "herbie", "--"]))
        .ok_or_else(|| "Install Racket and run raco pkg install --auto herbie, then retry.".into())
}
struct Answer {
    core: String,
    expression: String,
}
fn improve(source: String, cancel: &AtomicBool) -> Result<Answer, String> {
    let output = command()?
        .args([
            "improve",
            "--threads",
            "1",
            "--seed",
            "42",
            "--timeout",
            "30",
            "-",
            "-",
        ])
        .stdin_bytes(format!("{source}\n"))
        .max_output_bytes(262144)
        .timeout(Duration::from_secs(50))
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    let stdout = output.stdout_lossy();
    if !output.status.success() || output.stdout_truncated || !stdout.contains("(FPCore ") {
        let reason = format!("{}\n{stdout}", output.stderr_lossy());
        return Err(format!(
            "Herbie returned no candidate. {}",
            reason.chars().take(1200).collect::<String>()
        ));
    }
    let core = stdout[stdout.find("(FPCore ").unwrap()..].trim().to_owned();
    let body = last_form(&core).ok_or("Incomplete Herbie output.")?;
    let tokens = body.replace('(', " ( ").replace(')', " ) ");
    let expression =
        pretty(&mut tokens.split_whitespace().peekable(), 0).unwrap_or_else(|| body.to_owned());
    Ok(Answer { core, expression })
}
// The last child is the optimized expression. Ignore metadata such as :name and :spec.
fn last_form(core: &str) -> Option<&str> {
    let s = core.strip_suffix(')')?.trim_end();
    if !s.ends_with(')') {
        return s.split_whitespace().next_back();
    }
    let mut depth = 0;
    for (i, c) in s.char_indices().rev() {
        if c == ')' {
            depth += 1;
        }
        if c == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(&s[i..]);
            }
        }
    }
    None
}
fn pretty(
    tokens: &mut std::iter::Peekable<std::str::SplitWhitespace<'_>>,
    level: usize,
) -> Option<String> {
    if level > 64 {
        return None;
    }
    let head = tokens.next()?;
    if head != "(" {
        return Some(head.into());
    }
    let op = tokens.next()?;
    if matches!(op, "let" | "let*" | "!" | "(") {
        return None;
    }
    let mut args = Vec::new();
    while *tokens.peek()? != ")" {
        args.push(pretty(tokens, level + 1)?);
    }
    tokens.next();
    Some(match (op, args.as_slice()) {
        ("-", [a]) => format!("(-{a})"),
        ("+" | "-" | "*" | "/" | "==" | "<" | ">" | "<=" | ">=", [a, b]) => {
            format!("({a} {op} {b})")
        }
        _ => format!("{op}({})", args.join(", ")),
    })
}
pub(super) struct Herbie {
    problem: Problem,
    pending: Option<Task<Result<Answer, String>>>,
    result: Option<Result<Answer, String>>,
}
impl Default for Herbie {
    fn default() -> Self {
        Self {
            problem: Problem::example(0),
            pending: None,
            result: None,
        }
    }
}
impl Problem {
    fn explanation(&self) -> &'static str {
        match self.source.trim() {
            s if s == EXAMPLES[0].1 => {
                "Large square roots can round to the same number. Subtracting them then gives zero."
            }
            s if s == EXAMPLES[1].1 => {
                "Near zero, exp(x) rounds close to 1. Subtracting 1 can erase significant digits."
            }
            s if s == EXAMPLES[2].1 => {
                "Squaring large values can overflow even when the final distance fits."
            }
            _ => {
                "Herbie searches for expressions with less rounding error over the input range. Angles use radians."
            }
        }
    }
    fn editor(&mut self, ui: &mut Ui) -> bool {
        let submit = ui
            .horizontal(|ui| {
                ui.strong("Expression");
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.source)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .hint_text("Enter an expression in one or more variables")
                        .char_limit(512),
                );
                edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            })
            .inner;
        ui.columns(2, |cols| {
            card(&mut cols[0], "Input range", |ui| {
                field(ui, "Minimum", &mut self.lo);
                field(ui, "Maximum", &mut self.hi);
                ui.weak("The same bounds apply to each variable.");
            });
            card(&mut cols[1], "Floating-point precision", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.single, false, "64-bit double");
                    ui.selectable_value(&mut self.single, true, "32-bit single");
                });
                ui.label(self.explanation());
            });
        });
        submit
    }
}
impl Herbie {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let before = self.problem.clone();
        if let Some(done) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            self.result = Some(done.unwrap_or_else(|e| Err(e.to_string())));
        }
        let submit = self.problem.editor(ui);
        if before != self.problem {
            self.pending = None;
            self.result = None;
        }
        let core = self.problem.fpcore();
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if self.pending.is_some() {
                if ui.button("Cancel").clicked() {
                    self.pending = None;
                }
                ui.spinner();
                ui.label("Testing rewrites locally…");
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            } else if (ui
                .add_enabled(
                    core.is_ok(),
                    egui::Button::new(
                        egui::RichText::new("Find rewrite")
                            .color(ui.visuals().selection.stroke.color),
                    )
                    .fill(ui.visuals().selection.bg_fill),
                )
                .clicked()
                || submit)
                && let Ok(input) = core.clone()
            {
                self.result = None;
                self.pending = Some(Task::start_unbounded(
                    crate::BackgroundJobs::global(),
                    move |cancel| improve(input, cancel),
                ));
                ui.ctx().request_repaint();
            }
            if let Err(e) = &core {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
        ui.add_space(8.);
        match &self.result {
            Some(Ok(answer)) => {
                ui.columns(2, |cols| {
                    card(&mut cols[0], "Original", |ui| {
                        copy(ui, &self.problem.source)
                    });
                    card(&mut cols[1], "Suggested rewrite", |ui| {
                        copy(ui, &answer.expression)
                    });
                });
                ui.weak("Herbie tests sample points. Check singularities and boundary cases before using a rewrite.");
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            None => {}
        }
        if let Ok(input) = core {
            ui.collapsing("FPCore source", |ui| {
                ui.label("Original");
                copy(ui, &input);
                if let Some(Ok(answer)) = &self.result {
                    ui.label("Optimized");
                    copy(ui, &answer.core);
                }
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricted_input() {
        let mut p = Problem::example(2);
        assert!(
            p.fpcore()
                .unwrap()
                .contains("(sqrt (+ (pow x 2) (pow y 2)))")
        );
        for s in [
            "a;quit",
            "system(x)",
            "x == 1",
            "sqrt(x,y)",
            "sqrt(2)",
            "x + []",
            "set() + x",
            "inf + x",
            "nan * x",
        ] {
            p.source = s.into();
            assert!(p.fpcore().is_err());
        }
    }
    #[test]
    fn multiline_output() {
        assert_eq!(
            last_form("(FPCore (x) :spec (exp x) (expm1\n x))"),
            Some("(expm1\n x)")
        );
        assert_eq!(last_form("(FPCore (x) x)"), Some("x"));
    }
    #[test]
    #[ignore = "requires a local Herbie installation"]
    fn local_backend() {
        for i in 0..EXAMPLES.len() {
            let a = improve(
                Problem::example(i).fpcore().unwrap(),
                &AtomicBool::new(false),
            )
            .unwrap();
            println!("{}", a.expression);
            assert!(a.core.starts_with("(FPCore "));
        }
    }
}
