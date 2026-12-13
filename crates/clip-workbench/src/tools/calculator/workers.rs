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
    pub samples: Vec<Option<f64>>,
    pub warning: String,
    error: Option<String>,
    #[serde(skip)]
    pub check: check::Check,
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
                    answer.check = check::test(&job.expr,answer);
                }
                let _ = job.reply.send(result);
            }
        } => {}
    }
    retire(&mut session).await;
}
