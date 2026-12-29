//! Shared resource boundary for trusted diagram bundles and data-only calls.
use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Runtime, promise::MaybePromise};
use rustix::time::{ClockId, Timespec, clock_gettime};
use std::{cell::Cell, rc::Rc, time::Instant};

// Preserve the interpreter's CPU allowance when it is descheduled during
// a busy folder scan. A separate wall bound still covers stalled callbacks.
pub(super) struct Deadline {
    wall: Instant,
    cpu: Timespec,
    large_input: Cell<bool>,
}

impl Deadline {
    fn start() -> Self {
        Self {
            wall: Instant::now(),
            cpu: clock_gettime(ClockId::ThreadCPUTime),
            large_input: Cell::new(false),
        }
    }

    // Only the trusted loader can account for a table it actually decoded.
    // Multiple reads never restart the clock or compound the allowance.
    pub(super) fn record_bundled_table(&self, bytes: usize) {
        if bytes > super::MAX_SOURCE {
            self.large_input.set(true);
        }
    }

    fn expired(&self) -> bool {
        let (cpu, wall) = if self.large_input.get() {
            (4, 7)
        } else {
            (3, 5)
        };
        let elapsed = self.wall.elapsed().as_secs();
        elapsed >= wall
            || elapsed >= cpu
                && (clock_gettime(ClockId::ThreadCPUTime) - self.cpu).tv_sec >= cpu as i64
    }
}

type Setup = for<'js> fn(&Ctx<'js>, Rc<Deadline>) -> rquickjs::Result<()>;

pub(super) struct Program<'a> {
    pub name: &'a str,
    pub stack_bytes: usize,
    pub scripts: &'a [&'a str],
    pub bridge: &'a str,
    pub entry: &'a str,
}
impl Program<'_> {
    pub fn call(&self, input: &str) -> Result<String, String> {
        self.call_configured(input, |_, _| Ok(()))
    }

    /// Install a trusted, program-specific capability in the fresh context.
    pub fn call_configured(&self, input: &str, setup: Setup) -> Result<String, String> {
        // Interpreter stack use varies with the embedded language (SCI has
        // deeper frames than the diagram-only bundles). Give QuickJS a known
        // native stack even when called from Rust's smaller test/worker threads.
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("diagram-script".into())
                .stack_size(self.stack_bytes + 1024 * 1024)
                .spawn_scoped(scope, || self.evaluate(input, setup))
                .map_err(|error| format!("{}: {error}", self.name))?
                .join()
                .map_err(|_| format!("{}: interpreter thread failed", self.name))?
        })
    }

    fn evaluate(&self, input: &str, setup: Setup) -> Result<String, String> {
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        runtime.set_memory_limit(128 * 1024 * 1024);
        runtime.set_max_stack_size(self.stack_bytes);
        let started = Rc::new(Deadline::start());
        let interrupt = Rc::clone(&started);
        runtime.set_interrupt_handler(Some(Box::new(move || interrupt.expired())));
        // No module loader, libc, filesystem, network or native DOM.
        // Only pinned trusted bundles and our bridge are evaluated; untrusted
        // diagram source is always a string argument, never script source.
        let context = Context::full(&runtime).map_err(|error| error.to_string())?;
        let output: String = context.with(|context| {
            (|| -> rquickjs::Result<String> {
                setup(&context, Rc::clone(&started))?;
                for script in self.scripts {
                    context.eval::<(), _>(*script)?;
                }
                context.eval::<(), _>(self.bridge)?;
                let render: Function = context.globals().get(self.entry)?;
                finish_output(&context, render.call((input,))?, &started)
            })()
            .catch(&context)
            .map_err(|error| self.diagnostic(error))
        })?;
        if output.len() > super::MAX_SVG {
            return Err(format!(
                "{}: generated SVG exceeds the preview budget",
                self.name
            ));
        }
        Ok(output)
    }

    // Preserve the error message and omit interpreter stack frames pointing
    // into minified library code. Bound authored content on character edges.
    fn diagnostic(&self, error: rquickjs::CaughtError<'_>) -> String {
        let message = match error {
            rquickjs::CaughtError::Exception(exception) => exception
                .message()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Diagram script failed".into()),
            other => other.to_string(),
        };
        format!(
            "{}: {}",
            self.name,
            message.chars().take(2048).collect::<String>()
        )
    }
}

/// Settle synchronous or asynchronous output inside the same isolated runtime.
fn finish_output<'js>(
    context: &Ctx<'js>,
    output: MaybePromise<'js>,
    started: &Deadline,
) -> rquickjs::Result<String> {
    // Canonical chart engines finish through promises even with inline data.
    // Drive only interpreter jobs: no event loop, timers or host hooks. The job
    // cap also bounds microtasks that yield before the bytecode interrupt fires.
    for _ in 0..50_000 {
        if let Some(result) = output.result::<String>() {
            return result;
        }
        if started.expired() {
            return Err(Exception::throw_message(
                context,
                "render deadline exceeded",
            ));
        }
        if !context.execute_pending_job() {
            return Err(rquickjs::Error::WouldBlock);
        }
    }
    Err(Exception::throw_message(
        context,
        "render microtask budget exceeded",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_diagram_protocol::MAX_SOURCE;
    use std::time::Duration;

    #[test]
    fn only_large_bundled_tables_extend_the_original_deadline_once() {
        let mut clock = Deadline::start();
        clock.wall -= Duration::from_secs(5);
        clock.record_bundled_table(MAX_SOURCE);
        assert!(clock.expired());
        clock.record_bundled_table(MAX_SOURCE + 1);
        assert!(!clock.expired());
        clock.wall -= Duration::from_secs(2);
        clock.record_bundled_table(10_000_000);
        assert!(clock.expired());
    }

    #[test]
    fn calls_are_isolated_data_only_and_have_no_external_host() {
        let program = Program {
            name: "fixture",
            stack_bytes: 512 * 1024,
            scripts: &[],
            entry: "render",
            bridge: r#"globalThis.render = input => {
                if ([typeof require, typeof document, typeof fetch, typeof std, typeof os].some(x => x !== 'undefined')) throw Error('host installed');
                globalThis.counter = (globalThis.counter || 0) + 1;
                return counter + ':' + input;
            };"#,
        };
        assert_eq!(
            program.call("throw new Error('executed')").unwrap(),
            "1:throw new Error('executed')"
        );
        assert_eq!(program.call("next").unwrap(), "1:next");
    }
    #[test]
    fn interrupts_nonterminating_layout_and_bounds_generated_output() {
        let mut program = Program {
            name: "fixture",
            stack_bytes: 512 * 1024,
            scripts: &[],
            entry: "render",
            bridge: "globalThis.render = () => { while(true) {} };",
        };
        let started = Instant::now();
        assert!(program.call("").is_err());
        assert!(started.elapsed() < Duration::from_secs(6));
        program.bridge = "globalThis.render = () => 'x'.repeat(2097153);";
        assert!(program.call("").unwrap_err().contains("budget"));
        program.bridge = "globalThis.render = async () => 'x'.repeat(2097153);";
        assert!(program.call("").unwrap_err().contains("budget"));
    }

    #[test]
    fn asynchronous_calls_keep_data_arguments_and_propagate_errors_without_a_host() {
        let mut program = Program {
            name: "async fixture",
            stack_bytes: 512 * 1024,
            scripts: &[],
            entry: "render",
            bridge: "globalThis.render = async input => { await Promise.resolve(); return input; };",
        };
        assert_eq!(
            program.call("throw Error('data')").unwrap(),
            "throw Error('data')"
        );
        program.bridge = "globalThis.render = async () => { throw Error('invalid series'); };";
        assert_eq!(
            program.call("").unwrap_err(),
            "async fixture: invalid series"
        );
        program.bridge = "globalThis.render = () => { throw Error('波'.repeat(3000)); };";
        assert_eq!(
            program.call("").unwrap_err(),
            format!("async fixture: {}", "波".repeat(2048))
        );
        program.bridge = "globalThis.render = () => new Promise(() => {});";
        assert!(
            program.call("").is_err(),
            "no external host can settle this promise"
        );
    }

    #[test]
    fn infinitely_replenished_microtasks_cannot_bypass_render_limits() {
        let program = Program {
            name: "microtask fixture",
            stack_bytes: 512 * 1024,
            scripts: &[],
            entry: "render",
            bridge: "globalThis.render = () => { const pump = () => { Promise.resolve().then(pump); }; pump(); return new Promise(() => {}); };",
        };
        let started = Instant::now();
        assert!(program.call("").unwrap_err().contains("microtask budget"));
        assert!(started.elapsed() < Duration::from_secs(6));
    }
}
