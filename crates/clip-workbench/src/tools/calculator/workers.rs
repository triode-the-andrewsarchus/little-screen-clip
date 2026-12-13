use super::{Result, check, expression::Expr};
use little_clip_core::process::CommandRequest;
use std::{io, process::Stdio, time::Duration};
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
}
impl Answer {
    // Only compare flat, finite real solutions of one variable. Preserve
    // the engine order for display and sort a separate copy for voting.
    fn prepare_roots(&mut self, variable: &str) {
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
    pub fn submit(&self, e: &Expr) -> State {
        let line = serde_json::json!({"expr":e,"points":check::points(e),"variable":e.variable()})
            .to_string()
            + "\n";
        let (reply, rx) = oneshot::channel();
        match self.tx.try_send(Job {
            line,
            reply,
            expr: e.clone(),
        }) {
            Ok(()) => State::Pending(rx),
            Err(_) => State::Error("Worker unavailable or busy. Try again shortly.".into()),
        }
    }
}
struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Session {
    fn launch(engine: Engine) -> io::Result<Self> {
        let request = if matches!(engine, Engine::Sage) {
            CommandRequest::new("python3").args(["-I", "-u", "-c", include_str!("sage_worker.py")])
        } else {
            CommandRequest::new(
                std::env::current_exe()?
                    .with_file_name(format!("clip-{}", engine.name().to_lowercase())),
            )
        };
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
    if let Some(mut s) = session.take() {
        if let Some(pid) = rustix::process::Pid::from_raw(s.child.id().unwrap_or(0) as i32) {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        let _ = s.child.kill().await;
    }
}
async fn run(session: &mut Option<Session>, engine: Engine, line: &str) -> Result<Answer> {
    let hint = match engine {
        Engine::Sage => "Sage needs sage.all in python3",
        Engine::Woxi => "Build clip-woxi beside clip-workbench",
        Engine::Giac => "Optional · build clip-giac with libgiac",
    };
    if session.is_none() {
        *session = Some(Session::launch(engine).map_err(|e| format!("{hint} · {e}"))?)
    }
    let exchange = session.as_mut().unwrap().exchange(line);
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
            while let Some(job) = rx.recv().await {
                let mut result = run(&mut session, engine, &job.line).await;
                if let Ok(answer) = &mut result {
                    answer.prepare_decimal();
                    if job.expr.0=="solve" { answer.prepare_roots(job.expr.variable()); }
                    answer.check = check::test(&job.expr,answer);
                }
                let _ = job.reply.send(result);
            }
        } => {}
    }
    retire(&mut session).await;
}

#[cfg(test)]
mod tests {
    use super::*;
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
    }
}
