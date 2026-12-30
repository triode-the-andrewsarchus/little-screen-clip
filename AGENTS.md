# Working in Little Screen Clip

Linux, Rust 2024, Cargo workspace. Run commands from the repository root.
See [README.md](README.md) for native dependencies. Check the owning crate's
manifest, entry point and nearby tests before changing behavior. Some hosts
re-export shared code for compatibility.

## Where changes belong

- `little-clipd` owns clipboard state, routing, IPC and display scheduling.
  `clipctl` is the CLI client. `little-clip-driver` handles USB and
  `little-clip-render` draws display cards and text.
- `clip-workbench/src/lib.rs` starts the single-instance, undecorated,
  resizable popup. Keep sizing and placement under window-manager control.
  `clip-file-manager/src/main.rs` starts Files, an independent application
  with its own navigation, selection and operation lifecycle. Neither host
  should depend on the other. Dispatch internal worker modes before normal
  argument parsing in both.
- Share egui controls, tabs, fonts and appearance in `clip-ui`, viewer and
  editor sessions in `clip-studios`. Keep window, device and native dialog
  ownership with the host. Use the existing controls and Light/Dark palette.
- The guides use native Files and workbench controls via their `docs`
  features. `clip-docs` paints the egui output in WebAssembly. Use the
  [README](README.md) embedding syntax in `-user.md`, sample inputs in
  `scripts/doc_fixtures.py` and a [catalog row](docs/File%20Manager/file-strips-user.md)
  for new strips. Keep full screens sandboxed. Check links and fixtures
  with `scripts/test_build_docs.py` and build to verify tool coverage.
- `little-clip-core` owns shared models, configuration, IPC types, file
  guards, jobs and media readers. `little-clip-ops` owns transformations and
  pipelines. Reuse the domain crates listed in [Cargo.toml](Cargo.toml)
  before adding logic to core or a desktop host. For example, Files owns
  search UI and transfer queues, while `clip-search` indexes and ranks,
  `clip-transfers` installs files and `clip-system` collects system facts.
- Prefer Rust for format parsing and orchestration. Before adding a Python
  reader, document which capability requires it, measure startup on a small
  fixture and explain the fallback when it is unavailable. See the
  [reader audit](docs/format-readers-dev.md).
- Keep native media, diagram and scene engines behind their existing worker
  interfaces. Preserve protocol compatibility, helper discovery, licenses
  and corresponding source when changing packaging in `scripts/`.

## Invariants that cross crate boundaries

- Keep decoding, scans and blocking I/O off UI and async executor threads.
  Use bounded jobs, cancel obsolete reads and check source identity,
  revision and request generation before publishing a result.
- Route ordinary files through core's `kernel_interface` guards. Keep pinned
  handles through decoding and child handoff. Device and kernel interfaces
  need explicit, bounded semantic helpers. Passive previews must never probe
  hardware or read arbitrary kernel payloads.
- Use core's `CommandRequest` for external processes. Retain cancellation,
  timeout and child ownership until exit and reaping. Sandbox and resource
  limits belong in disposable helpers.
- For edits use `FileSource` and `ReadCheck`. Hold validated output directories
  through staging and atomic installation. Recheck identities after conflict
  waits. Retry queue admission only. Once a write is accepted, preserve its
  completion, including partial success, through navigation and close.
- Preserve lossless Unix paths, persisted formats and config reloads.
  Cancel only the requesting client's clipboard override. Keep USB calls on
  the display-owner thread and support virtual operation without hardware.

## Verification

- Add focused regression tests beside the owning code. Run
  `cargo test -p <crate>` there and test affected hosts for integration or
  lifecycle changes. After a partial build, prepare the workers needed by
  the renderer's scene tests and the daemon's diagram tests with
  `cargo build -p little-clip-scene --bin clip-scene-worker` and
  `cargo build -p clip-diagrams --bin clip-diagram-worker`, respectively.
- Run `cargo fmt --check`. For broad changes run `cargo test --workspace` and
  `cargo clippy --workspace --all-targets -- -D warnings`. Check free space
  first. Serialize `./launch.sh build` and `./launch.sh sweep` with all Cargo
  jobs because they prune artifacts. Sweep can clear the debug build.
- Use the private Weston/Niri harness in `scripts/ui_acceptance_capture.py`
  and the relevant acceptance script for desktop automation. Use owned
  fixtures and private input sockets. Avoid the interactive desktop,
  clipboard and real Trash. `./launch.sh test` stops the daemon and exercises
  physical USB hardware. Run it only for an explicit hardware test.

Keep this file focused on durable, repository-wide constraints. Put feature
details in nearby tests or existing docs. Under `docs/`, use `-user.md` for
usage and `-dev.md` for internals. Keep screenshots out of the repository
and test fixtures with their owning crate.
