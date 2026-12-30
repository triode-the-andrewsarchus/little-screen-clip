use super::{Result, check, expression::Expr};
use little_clip_core::process::CommandRequest;
use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    sync::{mpsc, oneshot},
};

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Answer {
    pub plain: String,
    pub latex: Option<String>,
    pub value: Option<f64>,
    pub approximation: Option<String>,
    pub samples: Vec<Option<f64>>,
    pub warning: String,
    error: Option<String>,
    #[serde(skip)]
    pub check: check::Check,
    #[serde(skip)]
    pub roots: Option<Vec<f64>>,
    #[serde(skip)]
    pub(super) solution_source: Option<String>,
}
impl Answer {
    fn finish(mut self, job: &Job) -> Result<Self> {
        self.prepare_decimal();
        if job.expr.0 == "solve" {
            let variable = job.expr.variable();
            self.prepare_roots(variable);
            if !job.post.constraints.is_empty() {
                if self.roots.is_none() {
                    return Err(
                        "Cannot check the where constraint on complex or symbolic solutions."
                            .into(),
                    );
                }
                super::modifiers::filter_roots_by_constraints(
                    &mut self,
                    variable,
                    &job.post.constraints,
                );
            }
        }
        self.check = check::test(&job.expr, &self);
        // An empty solution set has no magnitude to format or attach units to.
        if self.roots.as_ref().is_some_and(Vec::is_empty) {
            return Ok(self);
        }
        if job.expr.0 == "solve" {
            self.solution_source = super::units::solution_reference(
                &self,
                job.expr.variable(),
                job.unit_output.as_ref(),
            );
        }
        let modifier = job.post.modifier.as_ref();
        if let Some(m) = modifier {
            super::modifiers::apply_output_modifier(&mut self, m, job.unit_output.as_ref());
        } else if job.expr.0 == "factorint" {
            super::modifiers::normalize_factorization(&mut self);
        }
        if let Some(output) = &job.unit_output {
            super::units::format_unit_answer_with_modifier(&mut self, output, modifier);
        }
        // Use the engine's approximation after root filtering and unit
        // conversion. A literal already carries all its decimal digits.
        if modifier == Some(&super::modifiers::OutputModifier::Decimal)
            && self.warning.is_empty()
            && let Some(decimal) = self.approximation.take()
        {
            self.plain = decimal;
            self.latex = None;
        }
        Ok(self)
    }

    // Only compare flat, finite real solutions of one variable. Preserve
    // the engine order for display and sort a separate copy for voting.
    fn prepare_roots(&mut self, variable: &str) {
        if matches!(self.plain.trim(), "[]" | "{}" | "list[]") {
            self.roots = Some(Vec::new());
            return;
        }
        let Some(text) = self.approximation.as_deref() else {
            return;
        };
        let Some(inner) = text
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .or_else(|| text.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")))
        else {
            return;
        };
        let fields = inner.split(',').map(|field| {
            let field = field.trim().trim_matches(['{', '}']).trim();
            let number = match field.split_once('=') {
                Some((var, n)) if var.trim() == variable => n.trim(),
                None => field,
                _ => return None,
            };
            number.parse::<f64>().ok().filter(|n| n.is_finite())
        });
        if let Some(mut roots) = fields.collect::<Option<Vec<_>>>() {
            let values = roots
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            self.approximation = Some(format!("{variable} ∈ {{{values}}}"));
            roots.sort_by(f64::total_cmp);
            self.roots = Some(roots);
        }
    }
    fn prepare_decimal(&mut self) {
        // An exact nonzero fraction or decimal can underflow in a worker's
        // optional f64 field. Do not offer zero as its decimal or use it
        // for comparisons and unit conversions.
        if self.value == Some(0.) && check::nonzero_scalar(&self.plain) {
            self.value = None;
            self.approximation = None;
        }
        // Scalar literals already show their numeric value. For structured
        // results the worker preserves each solution's variable and order.
        self.approximation = if !self.warning.is_empty() || self.plain.parse::<f64>().is_ok() {
            None
        } else if let Some(v) = self.value {
            Some(if v != 0. && !(1e-6..1e15).contains(&v.abs()) {
                format!("{v:e}")
            } else {
                v.to_string()
            })
        } else {
            self.approximation
                .take()
                .filter(|text| text != &self.plain && text.len() <= 16384)
        };
    }
}
pub enum State {
    Pending(oneshot::Receiver<Result<Answer>>),
    Done(Answer),
    Error(String),
}
impl State {
    pub fn poll(&mut self) -> bool {
        let Self::Pending(rx) = self else {
            return false;
        };
        *self = match rx.try_recv() {
            Ok(Ok(a)) => Self::Done(a),
            Ok(Err(e)) => Self::Error(e),
            Err(oneshot::error::TryRecvError::Empty) => return false,
            Err(_) => Self::Error("Worker stopped".into()),
        };
        true
    }
    pub fn answer(&self) -> Option<&Answer> {
        if let Self::Done(a) = self {
            Some(a)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
pub enum Engine {
    Woxi,
    Sage,
    Giac,
}
pub const ENGINES: [Engine; 3] = [Engine::Woxi, Engine::Sage, Engine::Giac];
impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Self::Woxi => "Woxi",
            Self::Sage => "Sage",
            Self::Giac => "Giac",
        }
    }
}
struct Job {
    expr: Expr,
    line: String,
    unit_output: Option<super::units::UnitOutput>,
    post: super::modifiers::PostProcess,
    reply: oneshot::Sender<Result<Answer>>,
}
pub struct Worker {
    tx: mpsc::Sender<Job>,
    _stop: oneshot::Sender<()>,
}
impl Worker {
    pub fn start(engine: Engine) -> Self {
        let (tx, rx) = mpsc::channel(8);
        let (stop, shutdown) = oneshot::channel();
        let _ = std::thread::Builder::new()
            .name(engine.name().into())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(serve(engine, rx, shutdown))
                }
            });
        Self { tx, _stop: stop }
    }
    pub fn submit(
        &self,
        e: &Expr,
        unit_output: Option<super::units::UnitOutput>,
        post: super::modifiers::PostProcess,
    ) -> State {
        let line = serde_json::json!({"expr":e,"points":check::points(e),"variable":e.variable()})
            .to_string()
            + "\n";
        let (reply, rx) = oneshot::channel();
        match self.tx.try_send(Job {
            line,
            reply,
            unit_output,
            post,
            expr: e.clone(),
        }) {
            Ok(()) => State::Pending(rx),
            Err(_) => State::Error("Worker unavailable or busy. Try again shortly.".into()),
        }
    }
}
fn sage_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(env_py) = std::env::var_os("CLIP_SAGE_PYTHON")
        && !env_py.is_empty()
    {
        candidates.push(PathBuf::from(env_py));
    }
    candidates.push(PathBuf::from("python3"));
    if let Some(conda) = std::env::var_os("CONDA_PREFIX")
        && !conda.is_empty()
    {
        candidates.push(PathBuf::from(conda).join("bin/python3"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        let home = PathBuf::from(home);
        for rel in [
            "miniforge3/envs/sage/bin/python3",
            "mambaforge/envs/sage/bin/python3",
            "miniconda3/envs/sage/bin/python3",
            "anaconda3/envs/sage/bin/python3",
            ".conda/envs/sage/bin/python3",
        ] {
            candidates.push(home.join(rel));
        }
    }
    candidates
}

// Keep even a half-started process in the caller's session. If the request is
// cancelled or times out during import, the same retirement path reaps it.
async fn start_sage(session: &mut Option<Session>, candidates: Vec<PathBuf>) -> io::Result<()> {
    for candidate in candidates {
        let request = CommandRequest::new(candidate).args([
            "-I",
            "-u",
            "-c",
            include_str!("sage_worker.py"),
            "--ready",
        ]);
        let Ok(child) = Session::launch(request) else {
            continue;
        };
        let starting = session.insert(child);
        let mut ready = [0; 6];
        if starting.output.read_exact(&mut ready).await.is_ok() && &ready == b"ready\n" {
            return Ok(());
        }
        retire(session).await;
    }
    Err(io::Error::other(
        "No interpreter could start the Sage worker",
    ))
}

fn resolve_engine_binary(engine: Engine) -> io::Result<PathBuf> {
    let bin_name = format!("clip-{}", engine.name().to_lowercase());
    let exe = std::env::current_exe()?;
    let direct = exe.with_file_name(&bin_name);
    if direct.is_file() {
        return Ok(direct);
    }
    if cfg!(test) {
        let mut dir: Option<&Path> = exe.parent();
        while let Some(ancestor) = dir {
            if ancestor.file_name().is_some_and(|n| n == "deps")
                && let Some(parent) = ancestor.parent()
            {
                let candidate = parent.join(&bin_name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
            if ancestor
                .file_name()
                .is_some_and(|n| n == "debug" || n == "release")
            {
                let candidate = ancestor.join(&bin_name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
            dir = ancestor.parent();
        }
    }
    Ok(direct)
}

struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Session {
    fn launch(request: CommandRequest) -> io::Result<Self> {
        let command = request
            .die_with_parent()
            .own_process_group()
            .resource_limit(rustix::process::Resource::As, 4 << 30)
            .env("OPENBLAS_NUM_THREADS", "1")
            .env("OMP_NUM_THREADS", "1")
            .build_command();
        let mut child = tokio::process::Command::from(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        })
    }
    async fn exchange(&mut self, line: &str) -> io::Result<Answer> {
        self.input.write_all(line.as_bytes()).await?;
        let mut buf = String::new();
        (&mut self.output)
            .take(256 * 1024)
            .read_line(&mut buf)
            .await?;
        if !buf.ends_with('\n') {
            return Err(io::Error::other("Worker exited or result exceeded 256 KiB"));
        }
        Ok(serde_json::from_str(&buf)?)
    }
}
async fn retire(session: &mut Option<Session>) {
    if let Some(s) = session.as_mut() {
        if let Some(pid) = rustix::process::Pid::from_raw(s.child.id().unwrap_or(0) as i32) {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        let _ = s.child.start_kill();
        let _ = s.child.wait().await;
        *session = None;
    }
}
async fn run(session: &mut Option<Session>, engine: Engine, line: &str) -> Result<Answer> {
    let hint = match engine {
        Engine::Sage => "Sage needs sage.all in python3",
        Engine::Woxi => "Build clip-woxi beside clip-workbench",
        Engine::Giac => "Optional · build clip-giac with libgiac",
    };
    let exchange = async {
        if session.is_none() {
            if matches!(engine, Engine::Sage) {
                start_sage(session, sage_candidates()).await?;
            } else {
                let request = CommandRequest::new(resolve_engine_binary(engine)?);
                *session = Some(Session::launch(request)?);
            }
        }
        session.as_mut().unwrap().exchange(line).await
    };
    let failure = match tokio::time::timeout(Duration::from_secs(12), exchange).await {
        Ok(Ok(mut a)) => {
            return match a.error.take() {
                Some(e) => Err(e),
                None => Ok(a),
            };
        }
        Ok(Err(e)) => format!("{e} · {hint}"),
        Err(_) => "Calculation timed out after 12 seconds".into(),
    };
    retire(session).await;
    Err(failure)
}
async fn serve(engine: Engine, mut rx: mpsc::Receiver<Job>, shutdown: oneshot::Receiver<()>) {
    let mut session = None;
    tokio::select! {
        _ = shutdown => {},
        _ = async {
            while let Some(mut job) = rx.recv().await {
                let result = tokio::select! {
                    biased;
                    _ = job.reply.closed() => {
                        retire(&mut session).await;
                        continue;
                    }
                    result = run(&mut session, engine, &job.line) => result,
                };
                let result = result.and_then(|answer| answer.finish(&job));
                let _ = job.reply.send(result);
            }
        } => {}
    }
    retire(&mut session).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn missing_interpreters_leave_no_session() {
        let mut session = None;
        let missing = tempfile::tempdir().unwrap().path().join("missing-python");
        assert!(start_sage(&mut session, vec![missing]).await.is_err());
        assert!(session.is_none());
        let unavailable = State::Error("Optional worker unavailable".into());
        let available = State::Done(Answer {
            plain: "4".into(),
            value: Some(4.),
            ..Default::default()
        });
        assert!(matches!(
            check::vote(&[unavailable, available, State::Error("missing".into())]),
            check::Vote::Single
        ));
    }

    #[tokio::test]
    async fn sage_startup_yields_and_keeps_the_process_for_cleanup() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join("python");
        std::fs::write(&python, "#!/bin/sh\nexec /bin/sleep 30\n").unwrap();
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut session = None;
        let result = tokio::time::timeout(
            Duration::from_millis(100),
            start_sage(&mut session, vec![python]),
        )
        .await;
        assert!(result.is_err());
        let child = session.as_ref().unwrap().child.id().unwrap();
        retire(&mut session).await;
        assert!(!Path::new(&format!("/proc/{child}")).exists());
    }

    fn finish(input: &str, answer: Answer) -> Result<Answer> {
        let input = super::super::expression::Scope::default().compile(input)?;
        let (reply, _) = oneshot::channel();
        answer.finish(&Job {
            reply,
            line: String::new(),
            expr: input.expr,
            unit_output: input.unit_output,
            post: input.post,
        })
    }

    #[test]
    fn single_solution_references_keep_the_filtered_root_and_its_base_units() {
        for (text, plain, decimal, followup, expected) in [
            ("x^2=4 where x>0", "list[-2,2]", "[-2,2]", "#1+1", 3.),
            (
                "2*x+5 m=15 m to cm",
                "[x == 5]",
                "[x = 5]",
                "ans+1 m to m",
                6.,
            ),
            (
                "1 m/s+v=3 m/s",
                "{{v -> 2}}",
                "{{v = 2}}",
                "#1*5 s to m",
                10.,
            ),
        ] {
            let answer = finish(
                text,
                Answer {
                    plain: plain.into(),
                    approximation: Some(decimal.into()),
                    ..Default::default()
                },
            )
            .unwrap();
            let mut scope = super::super::expression::Scope::default();
            scope.refs.insert(1, answer.solution_source.unwrap());
            let input = scope.compile(followup).unwrap();
            assert_eq!(check::value(&input.expr, "", 0.), Some(expected), "{text}");
        }
        for (plain, decimal) in [("list[-2,2]", "[-2,2]"), ("[]", "[]")] {
            let answer = finish(
                "x^2=4 where x<10",
                Answer {
                    plain: plain.into(),
                    approximation: Some(decimal.into()),
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(answer.solution_source.is_none());
        }
    }

    #[test]
    fn constrained_votes_require_real_roots_and_formats_keep_physical_units() {
        let scope = super::super::expression::Scope::default();
        for text in [
            "1 m to dms",
            "1 percent to dms",
            "1 kg to hex",
            "1 m to ?s",
            "x^2=4 where y>0",
            "1+1 where x>0",
        ] {
            assert!(scope.compile(text).is_err(), "{text}");
            assert!(scope.interpret_plain(text).error.is_some(), "{text}");
        }
        let complex = Answer {
            plain: "[x == I, x == -I]".into(),
            approximation: Some("[x = 1i, x = -1i]".into()),
            ..Default::default()
        };
        assert!(finish("x^2+1=0 where x>0", complex).is_err());
        let pair = || Answer {
            plain: "list[-2,2]".into(),
            approximation: Some("[-2,2]".into()),
            ..Default::default()
        };
        let one = finish("x^2=4 where x>0 to hex", pair()).unwrap();
        assert_eq!(one.plain, "0x2");
        assert!(one.warning.is_empty());
        assert_eq!(one.solution_source.as_deref(), Some("2"));
        let many = finish("x^2=4 to hex", pair()).unwrap();
        assert!(many.warning.contains("integer"));
        let empty = finish("x^2=4 m^2 where x>7 to cm", pair()).unwrap();
        assert_eq!(empty.plain, "No roots match constraint");
        assert_eq!(empty.latex.as_deref(), Some(r"\emptyset"));
        assert!(empty.solution_source.is_none());
        let tiny = Answer {
            plain: "1/10000000000000000".into(),
            value: Some(1e-16),
            ..Default::default()
        };
        let answer = finish("1/10000000000000000 to hex", tiny).unwrap();
        assert!(answer.warning.contains("integer"));
        assert_eq!(answer.plain, "1/10000000000000000");
        for (text, value, expected) in [
            ("3.5 kg to frac", 3.5, "7/2 kg"),
            ("3.5 kg to decimal", 3.5, "3.5 kg"),
            ("1e-15 to rect", 1e-15, "1e-15"),
            ("90 deg to dms", std::f64::consts::FRAC_PI_2, "90° 0′ 0″"),
            ("90° to dms", std::f64::consts::FRAC_PI_2, "90° 0′ 0″"),
            ("pi rad to dms", std::f64::consts::PI, "180° 0′ 0″"),
            ("12.5 to dms", 12.5, "12° 30′ 0″"),
        ] {
            let a = Answer {
                plain: value.to_string(),
                value: Some(value),
                ..Default::default()
            };
            assert_eq!(finish(text, a).unwrap().plain, expected, "{text}");
        }
    }

    #[test]
    fn solution_set_order_does_not_change_the_vote() {
        let mut a = Answer {
            plain: "a".into(),
            approximation: Some("{{x = -1.414}, {x = 1.414}}".into()),
            ..Default::default()
        };
        let mut b = Answer {
            plain: "b".into(),
            approximation: Some("[1.414,-1.414]".into()),
            ..Default::default()
        };
        a.prepare_roots("x");
        b.prepare_roots("x");
        assert_eq!(check::agree(&a, &b), Some(true));
        assert_eq!(b.approximation.as_deref(), Some("x ∈ {1.414, -1.414}"));
    }
    #[test]
    fn decimal_is_visible_for_closed_forms_and_hidden_for_literals_or_warnings() {
        let mut answer = Answer {
            plain: "sin(3)".into(),
            value: Some(3f64.sin()),
            ..Default::default()
        };
        answer.prepare_decimal();
        assert_eq!(answer.approximation, Some(3f64.sin().to_string()));
        answer.warning = "No conclusive result".into();
        answer.prepare_decimal();
        assert!(answer.approximation.is_none());
        answer.warning.clear();
        answer.plain = "42".into();
        answer.value = Some(42.);
        answer.prepare_decimal();
        assert!(answer.approximation.is_none());
        for plain in ["-1.234e-400".to_owned(), format!("1/1{}", "0".repeat(400))] {
            answer.plain = plain;
            answer.value = Some(0.);
            answer.approximation = Some("0".into());
            answer.prepare_decimal();
            assert_eq!(answer.value, None);
            assert_eq!(answer.approximation, None);
        }
    }

    fn check_unit_answers(
        workers: &[(Engine, Worker)],
        source: &str,
        input: &super::super::expression::Input,
        expected: f64,
        tolerance: f64,
        unit: &str,
    ) -> Vec<String> {
        let mut failures = Vec::new();
        let mut answers = Vec::new();
        for (engine, worker) in workers {
            let name = engine.name();
            let reply = eval_with_worker_post(
                worker,
                &input.expr,
                input.unit_output.clone(),
                input.post.clone(),
            );
            let answer = match reply {
                Ok(answer) => answer,
                Err(error) => {
                    failures.push(format!("{name} failed on {source}: {error}"));
                    continue;
                }
            };
            if !answer.warning.is_empty() {
                failures.push(format!("{name} warned on {source}: {}", answer.warning));
            }
            let value = match answer.roots.as_deref() {
                Some([root]) => Some(*root),
                Some(_) => None,
                None => answer.value,
            };
            if !answer.plain.contains(unit)
                || !value.is_some_and(|v| (v - expected).abs() <= tolerance)
            {
                failures.push(format!(
                    "{name} on {source}: expected {expected} {unit}, got {} (value {:?}, roots {:?})",
                    answer.plain, answer.value, answer.roots,
                ));
            }
            answers.push((*engine, answer));
        }
        failures.extend(check_agreement(source, &answers).err());
        failures
    }

    fn check_agreement(source: &str, answers: &[(Engine, Answer)]) -> Result<()> {
        if answers.len() != ENGINES.len() {
            return Err(format!("Missing engine results for {source}"));
        }
        let mut failures = Vec::new();
        for (i, (left, a)) in answers.iter().enumerate() {
            for (right, b) in &answers[i + 1..] {
                if check::agree(a, b) != Some(true) {
                    failures.push(format!(
                        "{} ({}) disagreed with {} ({}) on {source}",
                        left.name(),
                        a.plain,
                        right.name(),
                        b.plain
                    ));
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    fn eval_with_worker(worker: &Worker, expr: &Expr) -> Result<Answer> {
        eval_with_worker_post(
            worker,
            expr,
            None,
            super::super::modifiers::PostProcess::default(),
        )
    }

    fn eval_with_worker_units(
        worker: &Worker,
        expr: &Expr,
        unit_output: Option<super::super::units::UnitOutput>,
    ) -> Result<Answer> {
        eval_with_worker_post(
            worker,
            expr,
            unit_output,
            super::super::modifiers::PostProcess::default(),
        )
    }

    fn eval_with_worker_post(
        worker: &Worker,
        expr: &Expr,
        unit_output: Option<super::super::units::UnitOutput>,
        post: super::super::modifiers::PostProcess,
    ) -> Result<Answer> {
        let mut state = worker.submit(expr, unit_output, post);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if state.poll() {
                return match state {
                    State::Done(ans) => Ok(ans),
                    State::Error(err) => Err(err),
                    State::Pending(_) => unreachable!(),
                };
            }
            if std::time::Instant::now() >= deadline {
                return Err("Timed out waiting for worker response".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_preserve_values_across_lowering_and_precision_changes() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));
        for (text, expected) in [
            ("N(1.234567e-400,6)", "1.23457e-400"),
            ("N(exp(1),20)", "2.7182818284590452354"),
            ("N(1.44999999999999999999,2)", "1.4"),
            ("N(1.45000000000000000001,2)", "1.5"),
            ("N(-2.675,3)", "-2.68"),
            ("N(0.00995,2)", "0.010"),
            ("N(9.95,2)", "10"),
        ] {
            let expr = scope.compile(text).unwrap().expr;
            for (engine, worker) in &workers {
                let a = eval_with_worker(worker, &expr).unwrap();
                assert_eq!(a.plain, expected, "{}: {text}", engine.name());
                assert!(a.approximation.is_none());
                assert_eq!(a.value, expected.parse().ok().filter(|&v| v != 0.));
            }
        }
        for (text, expected) in [
            ("N(pi,1)", 3.),
            ("N(1/7,6)", 0.142857),
            ("N(2.1-2,30)", 0.1),
            ("N(10^20,30)", 1e20),
            ("N(pi*10^(-40),50)", std::f64::consts::PI * 1e-40),
            ("binomcdf(0,100,0.5)", 2_f64.powi(-100)),
            ("poissoncdf(0,40)", (-40_f64).exp()),
            ("poissoncdf(500,800)", 2.796425356971385e-30),
            ("binomcdf(250,500,0.95)", 1.8365915252399646e-182),
            ("-5 >> 1", -3.),
            ("binompdf(0,0,0)", 1.),
            ("binompdf(0,1,1-10^-20)", 1e-20),
            ("binomcdf(0,1,1-10^-20)", 1e-20),
            ("binompdf(2,2,1)", 1.),
            ("poissonpdf(0,0)", 1.),
            ("sin'(0)", 1.),
            ("cos''(0)", -1.),
            ("100/2+10%", 55.),
            ("sqrt(100)+10%", 11.),
        ] {
            let expr = scope.compile(text).unwrap().expr;
            for (engine, worker) in &workers {
                let answer = eval_with_worker(worker, &expr).unwrap();
                let value = answer.value.unwrap();
                assert!(
                    (value / expected - 1.).abs() < 1e-9,
                    "{}: {text} gave {}",
                    engine.name(),
                    answer.plain
                );
            }
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_evaluate_and_agree() {
        let add_expr = Expr(
            "+".into(),
            vec![Expr("2".into(), vec![]), Expr("3".into(), vec![])],
        );
        let diff_expr = Expr(
            "diff".into(),
            vec![
                Expr(
                    "^".into(),
                    vec![Expr("x".into(), vec![]), Expr("3".into(), vec![])],
                ),
                Expr("x".into(), vec![]),
            ],
        );

        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        for expr in [&add_expr, &diff_expr] {
            let answers: Vec<(Engine, Answer)> = workers
                .iter()
                .map(|(engine, worker)| {
                    let ans = eval_with_worker(worker, expr).unwrap_or_else(|err| {
                        panic!("{} failed on {}: {err}", engine.name(), expr.source())
                    });
                    (*engine, ans)
                })
                .collect();
            check_agreement(&expr.source(), &answers).unwrap();
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_evaluate_subst_diff_and_power_shorthand() {
        let mut scope = super::super::expression::Scope::default();
        let def = scope.compile("f(x) = x^3 + 2x").unwrap();
        let (name, fdef) = def.func_binding.unwrap();
        scope.funcs.insert(name, fdef);

        let prime_at_two = scope.compile("f'(2)").unwrap().expr;
        let power_tower = scope.compile("2**3**2").unwrap().expr;

        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        for (expr, expected_val) in [(&prime_at_two, 14.0), (&power_tower, 512.0)] {
            let answers: Vec<(Engine, Answer)> = workers
                .iter()
                .map(|(engine, worker)| {
                    let ans = eval_with_worker(worker, expr).unwrap_or_else(|err| {
                        panic!("{} failed on {}: {err}", engine.name(), expr.source())
                    });
                    assert_eq!(
                        ans.value,
                        Some(expected_val),
                        "{} produced {:?} (plain={}) for {}",
                        engine.name(),
                        ans.value,
                        ans.plain,
                        expr.source()
                    );
                    (*engine, ans)
                })
                .collect();
            check_agreement(&expr.source(), &answers).unwrap();
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_evaluate_implicit_solve_and_constant_equalities() {
        let scope = super::super::expression::Scope::default();
        let linear = scope.compile("3*x+2=0").unwrap().expr;
        let quad = scope.compile("x^2 - 5x + 6 = 0").unwrap().expr;
        let const_true = scope.compile("2 + 2 = 4").unwrap().expr;
        let const_false = scope.compile("2 + 2 = 5").unwrap().expr;

        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        for (expr, expected_roots) in [(&linear, vec![-2.0 / 3.0]), (&quad, vec![2.0, 3.0])] {
            let answers: Vec<(Engine, Answer)> = workers
                .iter()
                .map(|(engine, worker)| {
                    let ans = eval_with_worker(worker, expr).unwrap_or_else(|err| {
                        panic!("{} failed on {}: {err}", engine.name(), expr.source())
                    });
                    assert_eq!(
                        ans.check,
                        check::Check::Passed,
                        "{} failed root check on {} (plain={}, approx={:?})",
                        engine.name(),
                        expr.source(),
                        ans.plain,
                        ans.approximation
                    );
                    let roots = ans.roots.as_ref().expect("expected numeric roots");
                    assert_eq!(roots.len(), expected_roots.len());
                    for (got, want) in roots.iter().zip(&expected_roots) {
                        assert!((got - want).abs() < 1e-9, "got {got}, expected {want}");
                    }
                    (*engine, ans)
                })
                .collect();
            check_agreement(&expr.source(), &answers).unwrap();
        }

        for (expr, expected_bool) in [(&const_true, "true"), (&const_false, "false")] {
            let answers: Vec<(Engine, Answer)> = workers
                .iter()
                .map(|(engine, worker)| {
                    let ans = eval_with_worker(worker, expr).unwrap_or_else(|err| {
                        panic!("{} failed on {}: {err}", engine.name(), expr.source())
                    });
                    assert_eq!(ans.plain.to_ascii_lowercase(), expected_bool);
                    (*engine, ans)
                })
                .collect();
            check_agreement(&expr.source(), &answers).unwrap();
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_solve_flagship_units_and_conversions() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        // 1. Flagship equation: 10*J/(196x^2) = 4*kW/s -> x = ±25/7 ms
        let flagship = scope.compile("10*J/(196x^2)=4*kW/s").unwrap();
        let flagship_answers: Vec<(Engine, Answer)> = workers
            .iter()
            .map(|(engine, worker)| {
                let ans =
                    eval_with_worker_units(worker, &flagship.expr, flagship.unit_output.clone())
                        .unwrap_or_else(|err| {
                            panic!("{} failed on flagship: {err}", engine.name())
                        });
                assert_eq!(
                    ans.check,
                    check::Check::Passed,
                    "{} root check failed on flagship: plain={}, approx={:?}",
                    engine.name(),
                    ans.plain,
                    ans.approximation
                );
                assert!(
                    ans.plain.contains("-25/7 ms") && ans.plain.contains("25/7 ms"),
                    "{} expected exact '±25/7 ms', got plain='{}' approx={:?}",
                    engine.name(),
                    ans.plain,
                    ans.approximation
                );
                (*engine, ans)
            })
            .collect();
        check_agreement("flagship", &flagship_answers).unwrap();

        // 2. Broad conversions across all 3 engines
        for (src, expected_val, expected_unit) in [
            ("72 pt to in", 1.0, "in"),
            ("1 KiB to B", 1024.0, "B"),
            ("100 degC to degF", 212.0, "°F"),
            ("30 dBm to W", 1.0, "W"),
            ("30 mpg to L/100km", 7.840486111, "L/100km"),
            ("32 mi + 5 km to km", 56.499008, "km"),
        ] {
            let input = scope.compile(src).unwrap();
            let answers: Vec<(Engine, Answer)> = workers
                .iter()
                .map(|(engine, worker)| {
                    let ans =
                        eval_with_worker_units(worker, &input.expr, input.unit_output.clone())
                            .unwrap_or_else(|err| {
                                panic!("{} failed on {src}: {err}", engine.name())
                            });
                    assert!(
                        ans.plain.contains(expected_unit),
                        "{} missing unit '{expected_unit}' on {src}: plain='{}'",
                        engine.name(),
                        ans.plain
                    );
                    let val = ans.value.unwrap_or_else(|| {
                        panic!(
                            "{} missing numeric value on {src}: {:?}",
                            engine.name(),
                            ans.plain
                        )
                    });
                    assert!(
                        (val - expected_val).abs() < 1e-5,
                        "{} expected {expected_val}, got {val} on {src}",
                        engine.name()
                    );
                    (*engine, ans)
                })
                .collect();
            check_agreement(src, &answers).unwrap();
        }
    }

    #[test]
    #[ignore = "live calculator test requires Sage and clip-giac"]
    fn sage_and_giac_solve_odes_and_sage_limit_regression() {
        let scope = super::super::expression::Scope::default();
        let sage = Worker::start(Engine::Sage);
        let giac = Worker::start(Engine::Giac);

        // Regression test for restored `if op == "limit":` in sage_worker.py.
        let lim_expr = scope.compile("limit(sin(x)/x, x = 0)").unwrap().expr;
        let sage_lim = eval_with_worker(&sage, &lim_expr).unwrap();
        assert_eq!(sage_lim.value, Some(1.0), "sage limit: {}", sage_lim.plain);

        // 1st order ODE
        let ode1 = scope.compile("dsolve(y' + 2y = 0)").unwrap().expr;
        let s1 = eval_with_worker(&sage, &ode1).unwrap();
        let g1 = eval_with_worker(&giac, &ode1).unwrap();
        assert_eq!(s1.check, check::Check::Passed, "sage ode1: {}", s1.plain);
        assert_eq!(g1.check, check::Check::Passed, "giac ode1: {}", g1.plain);
        assert_eq!(check::agree(&s1, &g1), Some(true));

        // 2nd order forced ODE + IVP
        let ode2 = scope
            .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t))")
            .unwrap()
            .expr;
        let s2 = eval_with_worker(&sage, &ode2).unwrap();
        let g2 = eval_with_worker(&giac, &ode2).unwrap();
        assert_eq!(s2.check, check::Check::Passed, "sage ode2: {}", s2.plain);
        assert_eq!(g2.check, check::Check::Passed, "giac ode2: {}", g2.plain);
        assert_eq!(check::agree(&s2, &g2), Some(true));

        let ivp = scope
            .compile("dsolve(y'' - 4y' - 12y = 3*exp(5t), y(0) = 1, y'(0) = 0)")
            .unwrap()
            .expr;
        let si = eval_with_worker(&sage, &ivp).unwrap();
        let gi = eval_with_worker(&giac, &ivp).unwrap();
        assert_eq!(si.check, check::Check::Passed, "sage ivp: {}", si.plain);
        assert_eq!(gi.check, check::Check::Passed, "giac ivp: {}", gi.plain);
        assert_eq!(check::agree(&si, &gi), Some(true));

        // LaTeX equivalent
        let latex_ode = super::super::latex::compile(
            r"\operatorname{dsolve}(y'' - 4y' - 12y = 3e^{5t})",
            &scope,
        )
        .unwrap()
        .expr;
        let sl = eval_with_worker(&sage, &latex_ode).unwrap();
        assert_eq!(
            sl.check,
            check::Check::Passed,
            "sage latex ode: {}",
            sl.plain
        );
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_handle_where_constraints_and_to_modifiers() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        // 1. Local substitution does not mutate Scope.vars.
        let local = scope.compile("x^2 + y where x = 3 and y = 4").unwrap();
        assert!(scope.vars.is_empty());
        for (engine, w) in &workers {
            let ans = eval_with_worker_post(
                w,
                &local.expr,
                local.unit_output.clone(),
                local.post.clone(),
            )
            .unwrap();
            assert_eq!(
                ans.value,
                Some(13.0),
                "{} failed local where: {}",
                engine.name(),
                ans.plain
            );
        }

        // 2. Domain constraint on flagship unit solve filters negative root -> 25/7 ms only.
        let pos_flagship = scope.compile("10*J/(196x^2) = 4*kW/s where x > 0").unwrap();
        for (engine, w) in &workers {
            let ans = eval_with_worker_post(
                w,
                &pos_flagship.expr,
                pos_flagship.unit_output.clone(),
                pos_flagship.post.clone(),
            )
            .unwrap();
            assert!(
                ans.plain.contains("25/7 ms") && !ans.plain.contains("-25/7"),
                "{} got '{}' for positive flagship",
                engine.name(),
                ans.plain
            );
            let mut replay = super::super::expression::Scope::default();
            replay.refs.insert(1, ans.solution_source.unwrap());
            let input = replay.compile("#1 + 1 ms to ms").unwrap();
            let added = eval_with_worker_units(w, &input.expr, input.unit_output).unwrap();
            assert_eq!(added.plain, "32/7 ms", "{}", engine.name());
        }

        // 3. Factors, mixed units, auto-prefix, binary/decimal prefixes, hex/bin/oct/roman/dms/frac.
        for (src, expected_sub) in [
            ("360 to factors", "2^3 * 3^2 * 5"),
            ("1.75 h to mixed", "1 h 45 min"),
            ("67 in to mixed", "5 ft 7 in"),
            ("0.0025 m to ?m", "2.5 mm"),
            ("1024 B to b", "1 KiB"),
            ("1024 B to d", "1.024 kB"),
            ("255 to hex", "0xFF"),
            ("2^127 to hex", "0x80000000000000000000000000000000"),
            ("10 to bin", "0b1010"),
            ("493 to oct", "0o755"),
            ("2026 to roman", "MMXXVI"),
            ("12.5 to dms", "12° 30′ 0″"),
            ("90 deg to dms", "90° 0′ 0″"),
            ("pi rad to dms", "180° 0′ 0″"),
            ("3.5 kg to frac", "7/2 kg"),
            ("1/2 kg to g", "500 g"),
            ("25/7 ms to s", "1/280 s"),
            ("100/2+10%", "55"),
            ("sum(x,t,1,3) where x=t", "3*t"),
            ("0.375 to frac", "3/8"),
            ("1e-17 to frac", "1/100000000000000000"),
            ("1/8 to decimal", "0.125"),
            ("1024 B to decimal", "1.024 kB"),
        ] {
            let inp = scope
                .compile(src)
                .unwrap_or_else(|e| panic!("compile failed for '{src}': {e}"));
            for (engine, w) in &workers {
                let ans =
                    eval_with_worker_post(w, &inp.expr, inp.unit_output.clone(), inp.post.clone())
                        .unwrap_or_else(|e| panic!("{} failed on {src}: {e}", engine.name()));
                assert!(
                    ans.plain.contains(expected_sub),
                    "{} expected '{expected_sub}' in '{}' for '{src}'",
                    engine.name(),
                    ans.plain
                );
            }
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_handle_codata_constants_bitwise_and_arbitrary_precision() {
        let mut scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        // 1. CODATA dimensional calculations
        let me_c2 = scope.compile("m_e * c^2 to MeV").unwrap();
        let photon = scope.compile("h * c / (532 nm) to eV").unwrap();
        for (src, inp, expected, tol) in [
            ("m_e * c^2 to MeV", &me_c2, 0.51099895, 1e-4),
            ("h * c / (532 nm) to eV", &photon, 2.3305, 1e-3),
        ] {
            for (engine, w) in &workers {
                let ans =
                    eval_with_worker_post(w, &inp.expr, inp.unit_output.clone(), inp.post.clone())
                        .unwrap_or_else(|e| panic!("{} failed on {src}: {e}", engine.name()));
                let v = ans.value.unwrap_or_else(|| {
                    panic!("{} missing value on {src}: {}", engine.name(), ans.plain)
                });
                assert!(
                    (v - expected).abs() < tol,
                    "{} expected ~{expected}, got {v} on {src}",
                    engine.name()
                );
            }
        }

        // Bound `c` shadows speed of light in live preview notes
        scope.vars.insert("c".into(), "5".into());
        let shadowed = scope.interpret_plain("m_e * c^2");
        assert!(
            shadowed
                .notes
                .iter()
                .any(|n| n.contains("c: bound variable (shadows speed of light)")),
            "{:?}",
            shadowed.notes
        );
        scope.vars.clear();

        // 2. Bitwise arithmetic & base literals across all 3 engines
        for (src, expected_sub) in [
            ("0xFF & 0x0F", "15"),
            ("(0b1010 << 2) | 0b11 to bin", "0b101011"),
            ("(3.5-0.5) & 1", "1"),
            ("(2^80 + 3) & 255", "3"),
            ("(2^54 + 3) >> 1", "9007199254740993"),
            (
                "(2^126+1) << 1 to hex",
                "0x80000000000000000000000000000002",
            ),
            ("0x200000000000000000000000000000000 >> 128", "2"),
            ("~0", "-1"),
            ("100 + 10%", "110"),
        ] {
            let inp = scope.compile(src).unwrap();
            for (engine, w) in &workers {
                let ans =
                    eval_with_worker_post(w, &inp.expr, inp.unit_output.clone(), inp.post.clone())
                        .unwrap_or_else(|e| panic!("{} failed on {src}: {e}", engine.name()));
                assert_eq!(
                    ans.plain,
                    expected_sub,
                    "{} evaluating '{src}'",
                    engine.name()
                );
            }
        }

        // Include a carry through several nines when rounding to 50 digits.
        for (text, prefix) in [
            (
                "N(pi, 50)",
                "3.141592653589793238462643383279502884197169399",
            ),
            (
                "N(exp(1), 50)",
                "2.718281828459045235360287471352662497757247093",
            ),
        ] {
            let input = scope.compile(text).unwrap();
            let mut answers = Vec::new();
            for (engine, w) in &workers {
                let ans = eval_with_worker(w, &input.expr)
                    .unwrap_or_else(|e| panic!("{} failed on {text}: {e}", engine.name()));
                assert!(
                    ans.plain.starts_with(prefix),
                    "{} truncated {text}: {}",
                    engine.name(),
                    ans.plain
                );
                answers.push((*engine, ans));
            }
            check_agreement(text, &answers).unwrap();
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_evaluate_number_theory_and_distributions() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        for (src, expected_sub) in [
            ("perm(5, 3)", "60"),
            ("comb(5, 2)", "10"),
            ("isprime(97)", "rue"),
            ("nextprime(97)", "101"),
            ("totient(36)", "12"),
            ("phi(36)", "12"),
            ("modpow(2, 10, 1000)", "24"),
            ("modinv(3, 11)", "4"),
            ("primefactors(360)", "2^3 * 3^2 * 5"),
        ] {
            let inp = scope.compile(src).unwrap();
            let mut answers = Vec::new();
            for (engine, w) in &workers {
                let ans = eval_with_worker(w, &inp.expr)
                    .unwrap_or_else(|e| panic!("{} failed on {src}: {e}", engine.name()));
                assert!(
                    ans.plain.contains(expected_sub),
                    "{} expected '{expected_sub}' in '{}' for '{src}'",
                    engine.name(),
                    ans.plain
                );
                answers.push((*engine, ans));
            }
            check_agreement(src, &answers).unwrap();
        }

        // Closed-form distribution evaluated across all 3 engines
        let ncdf = scope.compile("normcdf(0)").unwrap().expr;
        for (engine, w) in &workers {
            let ans = eval_with_worker(w, &ncdf).unwrap();
            let v = ans.value.unwrap_or_else(|| {
                panic!(
                    "{} missing value for normcdf(0): {}",
                    engine.name(),
                    ans.plain
                )
            });
            assert!((v - 0.5).abs() < 1e-10, "{} got {v}", engine.name());
        }
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_pass_complex_unit_stress_suite() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        // 1. Scalar unit math & conversions across Mechanics, EM/RF, Thermo/Quantum/Astro,
        //    Affine Temp, Reciprocal, Data, Typography, Area, and Unicode targets.
        let scalar_cases: &[(&str, f64, f64, &str)] = &[
            // (input, expected_value, relative_tol, expected_unit_substring)
            // Re-enter a fractional result and convert a unit-bearing fraction.
            ("25/7 ms to s", 1. / 280., 1e-13, "s"),
            ("1/2 kg to g", 500., 1e-13, "g"),
            // Mechanics & Kinematics
            ("100 m / 9.58 s to km/h", 37.578288, 1e-5, "km/h"),
            ("100 km/h to m/s", 27.777778, 1e-5, "m/s"),
            ("60 mph * 2.5 h to km", 241.4016, 1e-5, "km"),
            ("(5 + 3) km to m", 8000.0, 1e-9, "m"),
            ("20 m / (10 m/s)", 2.0, 1e-9, "s"),
            ("0.5 * 1500 kg * (100 km/h)^2 to MJ", 0.5787037, 1e-5, "MJ"),
            ("1000 kg/m^3 * g_0 * 10 m to kPa", 98.0665, 1e-6, "kPa"),
            ("100 N * 5 m / (2 s) to W", 250.0, 1e-9, "W"),
            // EM, Circuits & RF
            (
                "1 / (2*pi*sqrt(10 uH * 100 nF)) to kHz",
                159.154943,
                1e-5,
                "kHz",
            ),
            ("(12 V)^2 / (470 ohm) to mW", 306.382979, 1e-5, "mW"),
            ("500 W / (120 V) to A", 4.166667, 1e-5, "A"),
            ("1 / sqrt(eps0 * mu0) to m/s", 299792458.0, 1e-5, "m/s"),
            ("30 dBm + 3 dB to W", 1.995262, 1e-5, "W"),
            ("30 dBm - 3 dB to W", 0.501187, 1e-5, "W"),
            ("30 dBm + 30 dBm to dBm", 33.0103, 1e-5, "dBm"),
            ("20 dBm to mW", 100.0, 1e-6, "mW"),
            ("0 dBV + 6 dB to V", 1.995262, 1e-5, "V"),
            // Thermo, Quantum & Astro
            (
                "1 atm * 22.414 L / (1 mol * 273.15 K) to J/(mol*K)",
                8.314474,
                1e-5,
                "J/(mol*K)",
            ),
            ("k_B * 300 K to meV", 25.852, 1e-4, "meV"),
            ("m_e * c^2 to MeV", 0.510999, 1e-4, "MeV"),
            ("h * c / (532 nm) to eV", 2.33053, 1e-4, "eV"),
            ("G * M_earth / (6371 km)^2 to m/s^2", 9.8199, 5e-3, "m/s^2"),
            (
                "2*pi * sqrt((1 au)^3 / (G * M_sun)) to d",
                365.256,
                5e-3,
                "d",
            ),
            (
                "sigma_sb * (5778 K)^4 * 4*pi*(R_sun)^2 to W",
                3.84e26,
                2e-2,
                "W",
            ),
            // Affine Temp, Reciprocal, Data, Typography, Area & Unicode
            ("-40 degC to degF", -40.0, 1e-9, "°F"),
            ("-273.15 degC to K", 0.0, 1e-9, "K"),
            ("100 degC - 20 degC to K", 80.0, 1e-9, "K"),
            ("20 degC + 10 K to degC", 30.0, 1e-9, "°C"),
            ("30 mpg to L/100km", 7.840486, 1e-5, "L/100km"),
            ("7.840486 L/100km to mpg", 30.0, 1e-4, "mpg"),
            ("100 GiB / (100 Mbps) to s", 8589.934592, 1e-5, "s"),
            ("12 pica to in", 2.0, 1e-9, "in"),
            ("1440 twip to in", 1.0, 1e-9, "in"),
            ("10 acre to ha", 4.046856, 1e-5, "ha"),
            ("1000 ohm to kΩ", 1.0, 1e-9, "kΩ"),
            ("10 W/m^2 to µW/cm^2", 1000.0, 1e-9, "µW/cm^2"),
        ];

        // 2. Complex unit equations across all 3 engines
        let eq_cases: &[(&str, f64, f64, &str)] = &[
            (
                "10*J/(196x^2) = 4*kW/s where x > 0 to us",
                25000.0 / 7.0,
                1e-5,
                "us",
            ),
            (
                "0.5 * 2 kg * v^2 = 50 J where v > 0",
                50.0_f64.sqrt(),
                1e-5,
                "m/s",
            ),
            (
                "0.5 * 2 kg * v^2 = 100 J where v > 0 to km/h",
                36.0,
                1e-5,
                "km/h",
            ),
            ("2*x + 5 m = 15 m", 5.0, 1e-6, "m"),
            ("x^2 + 3 m * x - 10 m^2 = 0 where x > 0", 2.0, 1e-6, "m"),
            ("100 km/h * t - 50 km = 0", 1800.0, 1e-5, "s"),
            ("12 V = x * 1 kohm", 12.0, 1e-5, "mA"),
            ("10 W = (5 V)^2 / r", 2.5, 1e-5, "Ω"),
            // Use `x` for pendulum length because uppercase `L` is liter (volume).
            // Auto-prefix selects `mm` since 0.9936 m < 1 m.
            ("2*pi*sqrt(x / g_0) = 2 s", 993.621386, 1e-4, "mm"),
            (
                "0.5 * 2 kg * v^2 + 2 kg * g_0 * 5 m = 198.0665 J where v > 0",
                10.0,
                1e-4,
                "m/s",
            ),
        ];

        let mut failures = Vec::new();
        for &(src, expected, rel_tol, unit) in scalar_cases.iter().chain(eq_cases) {
            match scope.compile(src) {
                Ok(input) => failures.extend(check_unit_answers(
                    &workers,
                    src,
                    &input,
                    expected,
                    rel_tol * expected.abs().max(1.0),
                    unit,
                )),
                Err(e) => failures.push(format!("Compile failed on {src}: {e}")),
            }
        }

        // 3. LaTeX complex units across all 3 engines
        let latex_cases: &[(&str, f64, f64, &str)] = &[
            (
                r"\frac{10\,\text{J}}{196 x^2} = \frac{4\,\text{kW}}{\text{s}}",
                25.0 / 7.0,
                1e-5,
                "ms",
            ),
            (
                r"\frac{100\,\text{km}}{\text{h}} \to \text{m}/\text{s}",
                27.777778,
                1e-5,
                "m/s",
            ),
            (
                r"\frac{1}{2\pi\sqrt{10\,\text{uH}\cdot 100\,\text{nF}}} \to \text{kHz}",
                159.154943,
                1e-5,
                "kHz",
            ),
        ];

        for &(tex, expected_val, rel_tol, expected_unit) in latex_cases {
            let inp = match super::super::latex::compile(tex, &scope) {
                Ok(inp) => inp,
                Err(diags) => {
                    failures.push(format!("LATEX COMPILE FAIL [{tex}]: {diags:?}"));
                    continue;
                }
            };
            for (engine, w) in &workers {
                let ans = match eval_with_worker_post(
                    w,
                    &inp.expr,
                    inp.unit_output.clone(),
                    inp.post.clone(),
                ) {
                    Ok(a) => a,
                    Err(e) => {
                        failures.push(format!("LATEX EVAL FAIL [{} | {tex}]: {e}", engine.name()));
                        continue;
                    }
                };
                if !ans.plain.contains(expected_unit) {
                    failures.push(format!(
                        "LATEX UNIT FAIL [{} | {tex}]: expected '{expected_unit}' in '{}'",
                        engine.name(),
                        ans.plain
                    ));
                }
                if tex.contains('=') {
                    let ok = ans.roots.as_deref().is_some_and(|rs| {
                        rs.iter()
                            .any(|&r| (r - expected_val).abs() < rel_tol * expected_val)
                    });
                    if !ok {
                        failures.push(format!(
                            "LATEX ROOT FAIL [{} | {tex}]: expected ±{expected_val}, got plain='{}' roots={:?}",
                            engine.name(),
                            ans.plain,
                            ans.roots
                        ));
                    }
                } else if let Some(v) = ans.value {
                    let tol = rel_tol * expected_val.abs().max(1.0);
                    if (v - expected_val).abs() > tol {
                        failures.push(format!(
                            "LATEX VAL FAIL [{} | {tex}]: expected {expected_val}, got {v} (plain='{}')",
                            engine.name(),
                            ans.plain
                        ));
                    }
                } else {
                    failures.push(format!(
                        "LATEX NO VAL [{} | {tex}]: plain='{}'",
                        engine.name(),
                        ans.plain
                    ));
                }
            }
        }

        assert!(
            failures.is_empty(),
            "Unit stress test failures ({}):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    #[ignore = "live calculator test requires clip-woxi, Sage and clip-giac"]
    fn all_three_engines_handle_affine_temperature_semantics() {
        let scope = super::super::expression::Scope::default();
        let workers = ENGINES.map(|e| (e, Worker::start(e)));

        // (input, expected_value, expected_unit, expect_warning)
        let numeric_cases: &[(&str, f64, &str, bool)] = &[
            ("20 degC * 2", 313.15, "°C", true),
            ("68 degF * 2", 595.67, "°F", true),
            ("20 degC / 2", -126.575, "°C", true),
            ("20 degC * 2 to K", 586.3, "K", true),
            ("(20 degC + 30 degC) / 2", 25.0, "°C", false),
            ("mean(20 degC, 30 degC)", 25.0, "°C", false),
            ("avg(32 degF, 212 degF)", 122.0, "°F", false),
            ("median(10 degC, 30 degC, 20 degC)", 20.0, "°C", false),
            ("0.5 * (20 degC) + 0.5 * (30 degC)", 25.0, "°C", false),
            ("(100 degC - 20 degC) * 2", 160.0, "K", false),
            ("20 degC + 10 K", 30.0, "°C", false),
            ("min(20 degC, 80 degF)", 20.0, "°C", false),
        ];

        let mut failures = Vec::new();
        for &(src, expected_val, expected_unit, expect_warn) in numeric_cases {
            let inp = match scope.compile(src) {
                Ok(inp) => inp,
                Err(e) => {
                    failures.push(format!("COMPILE FAIL [{src}]: {e}"));
                    continue;
                }
            };
            let got_warn = inp.unit_output.as_ref().and_then(|u| u.warning.as_deref());
            let want_warn = expect_warn.then_some(super::super::units::AFFINE_TEMP_KELVIN_WARNING);
            if got_warn != want_warn {
                failures.push(format!(
                    "WARN FAIL [{src}]: expected {want_warn:?}, got {got_warn:?}"
                ));
            }
            failures.extend(check_unit_answers(
                &workers,
                src,
                &inp,
                expected_val,
                1e-4,
                expected_unit,
            ));
        }

        // Boolean comparison across different affine scales
        let cmp = scope.compile("20 degC < 80 degF").unwrap();
        assert!(cmp.unit_output.as_ref().unwrap().warning.is_none());
        for (engine, w) in &workers {
            let ans =
                eval_with_worker_post(w, &cmp.expr, cmp.unit_output.clone(), cmp.post.clone())
                    .unwrap_or_else(|e| {
                        panic!("{} failed on '20 degC < 80 degF': {e}", engine.name())
                    });
            if !ans.plain.eq_ignore_ascii_case("true") {
                failures.push(format!(
                    "CMP FAIL [{} | 20 degC < 80 degF]: got '{}'",
                    engine.name(),
                    ans.plain
                ));
            }
        }

        assert!(
            failures.is_empty(),
            "Affine temperature stress test failures ({}):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
