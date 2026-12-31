//! Evaluate once, then choose the mesh or outline writer from the actual result.
use eval::{
    Node, Options,
    limits::{Guard, Limits},
    node::NodeKind,
};
use geom::{Geometry, RenderOptions, Renderer};
use lang::{
    Program, deps,
    diag::{DiagCode, Diagnostic, Severity},
    loader::LibraryPath,
    vfs::{MemFs, Overlay},
};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Instant, SystemTime},
};

const DIRECTORY: &str = "/project";
const LIBRARIES: &str = "/libraries";
// OpenSCAD terminates the main file and each used library before -D overrides.
const SUFFIX: &[u8] = b"\n\x03\n";

#[derive(Debug, PartialEq)]
pub(super) enum Failure {
    Unsupported,
    Failed,
}

// Keep warning output bounded independently of the size of echo() messages.
#[derive(Default)]
struct Diagnostics {
    errors: bool,
    unsupported: bool,
    printed: usize,
    libraries: BTreeSet<String>,
}

impl Diagnostics {
    fn report(&mut self, severity: Severity, line: u32, message: &str) {
        self.errors |= severity == Severity::Error;
        if self.printed >= 6
            || !matches!(
                severity,
                Severity::Error | Severity::Warning | Severity::Deprecated
            )
        {
            return;
        }
        self.printed += 1;
        let label = severity.openscad_label();
        let text = message.floor_char_boundary(message.len().min(512));
        eprintln!("{label}: line {line}: {}", &message[..text]);
    }

    fn check(&mut self, program: &Program) {
        for (_, file) in program.sources.iter() {
            if let Ok(path) = file.path.strip_prefix(LIBRARIES) {
                self.libraries.insert(path.to_string_lossy().into_owned());
            }
        }
        self.errors |= program.has_syntax_errors();
        for d in program.openscad_diags() {
            self.report(d.severity, d.line, &d.message);
        }
    }
}

impl eval::Output for Diagnostics {
    fn message(&mut self, m: &eval::Message<'_>) {
        let Diagnostic {
            code,
            severity,
            line,
            message,
            ..
        } = &m.diag;
        match code {
            DiagCode::UnknownModule
            | DiagCode::UnknownFunction
            | DiagCode::ArgumentMismatch
            | DiagCode::ExperimentalFeature => self.unsupported = true,
            DiagCode::ResourceLimit | DiagCode::RecursionLimit | DiagCode::IterationLimit => {
                self.errors = true
            }
            _ => (),
        }
        self.report(*severity, *line, message);
    }
}

fn options(files: Arc<MemFs>) -> Options {
    let start = Instant::now();
    let interrupt = Arc::new(AtomicBool::new(false));
    let guard = Guard::new(
        Limits {
            time: Some(12.),
            memory: Some(768 << 20),
            triangles: Some(1_000_000),
            ..Limits::AGENT
        },
        interrupt.clone(),
        Some(Arc::new(move || start.elapsed().as_secs_f64() * 1000.)),
    );
    Options {
        preview: false,
        fs: Arc::new(Overlay::new(
            files,
            LIBRARIES,
            assets::LIBRARIES
                .iter()
                .filter(|(name, _)| name.ends_with(".scad")),
        )),
        interrupt: Some(interrupt),
        guard: Some(Arc::new(guard)),
        rng_seed: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos(),
        ..Options::default()
    }
}

fn evaluate(options: &Options, log: &mut Diagnostics) -> Result<eval::Evaluation, Failure> {
    let fs = &*options.fs;
    let dir = Path::new(DIRECTORY);
    // Project snapshots take priority over the read-only bundled MCAD tree.
    let libs = LibraryPath(vec![dir.into(), LIBRARIES.into()]);
    let path = dir.join(super::MAIN);
    let mut source = fs.read(&path).map_err(|_| Failure::Failed)?;
    source.extend_from_slice(SUFFIX);
    let program = lang::parse_program(path, source, fs, &libs);
    log.check(&program);
    if log.errors {
        return Err(Failure::Failed);
    }
    let uses = deps::resolve_uses(&program, fs, &libs);
    let dependencies = deps::load_dependencies(&program, SUFFIX, fs, &libs);
    let imported: Vec<_> = dependencies
        .iter()
        .map(|library| {
            if let Some(p) = &library.program {
                log.check(p);
            }
            eval::Library {
                path: &library.path,
                program: library.program.as_ref(),
                uses: &library.uses,
            }
        })
        .collect();
    if log.errors {
        return Err(Failure::Failed);
    }
    let ev = eval::evaluate(&program, &uses, &imported, dir.into(), options, log);
    if log.errors
        || ev.aborted
        || ev.interrupted
        || options
            .guard
            .as_ref()
            .is_some_and(|guard| guard.exceeded().is_some())
    {
        return Err(Failure::Failed);
    }
    Ok(ev)
}

// Inspect the selected, evaluated tree, so modules, computed strings and
// parameter edits all choose the font family the model actually requested.
fn needs_system_font(root: &Node) -> bool {
    let mut todo = vec![root];
    while let Some(node) = todo.pop() {
        if let NodeKind::Text(label) = &node.kind
            && !label.font.is_empty()
        {
            let known = text::pattern::parse(&label.font).is_some_and(|pattern| {
                pattern.families.first().is_some_and(|name| {
                    matches!(
                        text::pattern::family_key(name).as_str(),
                        "liberationsans" | "liberationmono" | "liberationserif"
                    )
                })
            });
            if !known {
                return true;
            }
        }
        todo.extend(&node.children);
    }
    false
}

fn build(
    root: &Node,
    options: Options,
    log: &mut Diagnostics,
    system_fonts: bool,
) -> Result<Geometry, Failure> {
    // A ! modifier selects a subtree. Its node indices still address the
    // original tree, including siblings outside the rendered part.
    let top = root.find_root_tag().0.unwrap_or(root);
    if needs_system_font(top) {
        if system_fonts {
            eprintln!("This design requests a system font");
            log.unsupported = true;
        } else {
            eprintln!("WARNING: Using bundled fonts for a custom font request");
        }
    }
    let mut fonts = text::FontDb::new();
    assets::add_fonts(&mut fonts);
    let keys = eval::dump::Keys::new(root, &*options.fs);
    let render = RenderOptions {
        fs: options.fs,
        fonts: Arc::new(fonts),
        work_dir: DIRECTORY.into(),
        guard: options.guard.clone(),
        interrupt: options.interrupt,
        ..RenderOptions::default()
    };
    let result = Renderer::new().render(top, &keys, render);
    if let Some(limit) = options.guard.and_then(|guard| guard.exceeded()) {
        eprintln!("ERROR: {}", limit.message());
        return Err(Failure::Failed);
    }
    let output = result.map_err(|e| {
        eprintln!("ERROR: {}", e.what);
        if e.is_interrupted() {
            Failure::Failed
        } else {
            Failure::Unsupported
        }
    })?;
    for m in output.messages {
        if let Some(severity) = m.severity {
            log.report(severity, m.loc.map_or(0, |loc| loc.line), &m.text);
        }
    }
    if log.errors {
        return Err(Failure::Failed);
    }
    // Geometry checks tessellation limits after evaluation. An unrelated
    // unknown module must never turn a limit refusal into a second attempt.
    if log.unsupported {
        return Err(Failure::Unsupported);
    }
    output.geometry.filter(|g| !g.is_empty()).ok_or_else(|| {
        eprintln!("No top-level geometry");
        Failure::Failed
    })
}

pub(super) struct Rendered {
    pub geometry: Geometry,
    pub libraries: BTreeSet<String>,
}

pub(super) fn render(files: MemFs, system_fonts: bool) -> Result<Rendered, Failure> {
    eval::with_stack(eval::DEFAULT_THREAD_STACK, move || {
        let options = options(Arc::new(files));
        let mut log = Diagnostics::default();
        let ev = evaluate(&options, &mut log)?;
        let geometry = build(&ev.root, options, &mut log, system_fonts)?;
        Ok(Rendered {
            geometry,
            libraries: log.libraries,
        })
    })
}
