# Codebase Review & Agent Handoff — November 30, 2026

- **Repository**: `/home/vcarlson/little-screen-clip`
- **Branch**: `main`
- **Commit**: `e1ce0ce7`
- **Date**: `2026-11-30`
- **Scope**: First-party workspace (`crates/` — 15 crates, `scripts/`, root configs). `vendor/` is out of scope except workspace/patch hygiene checks.

## Finding Legend

- **ID**: `S<section>-<index>` (e.g. `S1-1`, `S10-3`)
- **Severity**:
  - `P0` — Crash/panic in normal runtime paths, data loss/corruption, security/sandbox bypass, UB/unsound `unsafe`, or deadlock
  - `P1` — Functional bug, race condition, `AGENTS.md` invariant violation, TOCTOU, resource/child-process leak, or unbounded OOM hazard
  - `P2` — Architectural boundary leak, significant duplication, anti-pattern, UI spin-loop, or scaling bottleneck
  - `P3` — Dead code, maintainability/god-file split candidate, minor perf or cleanup
- **Category**: `bug` | `safety` | `concurrency` | `arch` | `anti-pattern` | `perf` | `duplication` | `dead-code`
- **Entry fields**: Location (`path:start-end` + symbol), technical root cause / impact, concrete fix direction.

## Section Progress Checklist

- [x] **Section 0**: Workspace Health, Automated Signals & Cross-Crate Hygiene
- [x] **Section 1**: `little-clip-core` — Platform, IPC, Security, FileSource, Jobs, Kernel Interface & Media Core
- [x] **Section 2**: `little-clip-core` — Domain Parsers & Document/Media Decoders
- [x] **Section 3**: `little-clip-core` — Engineering, EDA & VCV Subsystems
- [x] **Section 4**: Daemon, Driver, CLI, Media Worker/Protocol & NKI (`little-clipd`, `little-clip-driver`, `clipctl`, `clip-media-worker`, `clip-media-protocol`, `little-clip-nki`)
- [x] **Section 5**: Operations, Render & Scene (`little-clip-ops`, `little-clip-render`, `little-clip-scene`)
- [x] **Section 6**: Search Engine & Indexer (`clip-search`)
- [x] **Section 7**: Shared UI & Workbench (`clip-ui`, `clip-workbench`)
- [x] **Section 8**: Studios — Image & Audio (`clip-studios/src/{image_preview,audio_preview}`)
- [x] **Section 9**: Studios — Text, PDF, MIDI, Diff, Binary Diff, Spreadsheet, 3D/Splat, Diagrams, Shell & Workers (`clip-studios` remainder)
- [x] **Section 10**: File Manager — Core App, UI Chrome, Viewers, Transfers, Edits, Native Drag, Mounts, Shelf & Search UI
- [x] **Section 11**: File Manager — System Interface Inspection (`system/`, `system_route.rs`)
- [x] **Section 12**: File Manager — Constellation, Geography & Downloader
- [ ] **Section 13**: File Manager — Engineering & Signal Views
- [ ] **Section 14**: File Manager — Media/Row Strips, Gallery, Music, Multisample, Notebook & Video Playback
- [ ] **Section 15**: Supporting Python Tooling, Build/Sweep & Acceptance Harnesses (`scripts/`)

## Inline Fixes Applied During Review

| ID | File:Lines | Issue & Fix | Verification |
| :--- | :--- | :--- | :--- |
| S0-FIX-1 | `crates/little-clip-core/src/engineering/analysis/filter.rs:201-202` | `clippy::approx_constant` hard error (`0.70710678` instead of `std::f64::consts::FRAC_1_SQRT_2`) blocked `cargo clippy --workspace --all-targets`. Replaced both literals with `std::f64::consts::FRAC_1_SQRT_2`. | `cargo clippy -p little-clip-core --tests --message-format=short` (0 errors) & `cargo test -p little-clip-core --lib four_shapes_respect_dc_center_and_nyquist` (passed) |
| S1-FIX-1 | `crates/little-clip-core/src/color.rs:21,51` | Added `is_ascii()` guard before byte slicing in `parse_hex_color` and `parse_hex_color_rgba_strict` to prevent multi-byte UTF-8 panics (`S1-1`). | `cargo test -p little-clip-core --lib color::` |
| S1-FIX-2 | `crates/little-clip-core/src/file_inventory.rs:288` | Classified `held.unwrap_or(&path)` instead of unpinned `&path` in `collect_directory` (`S1-5`). | `cargo test -p little-clip-core --lib file_inventory::` |
| S1-FIX-3 | `crates/little-clip-core/src/file_source.rs:287,385` | Filtered empty parent path for relative single-component destinations (`S1-6`) and used `saturating_add` in `read_file_bytes` (`S1-7`). | `cargo test -p little-clip-core --lib file_source::` |
| S1-FIX-4 | `crates/little-clip-core/src/kernel_interface.rs:323` & `zip_content.rs:103` | Replaced `limit as u64 + 1` with `(limit as u64).saturating_add(1)` (`S1-7`). | `cargo test -p little-clip-core --lib kernel_interface:: zip_content::` |
| S2-FIX-1 | `crates/little-clip-core/src/geography/basemap.rs:2464-2476` | Replaced sign-extending `i32 as usize` + `pos + needed` overflow in `parse_gshhg_b` with `usize::try_from`, `checked_mul(8)`, and `checked_add` (`S2-3`, P0 OOB fix). | `cargo test -p little-clip-core --lib basemap::` |
| S3-FIX-1 | `crates/little-clip-core/src/engineering/analysis/spectrum.rs:277-285` | Guarded degenerate/flat curvature (`!curvature.is_finite() \|\| curvature >= 0.0`) and `!delta.is_finite()` in `parabolic_peak` to prevent `NaN` propagation (`S3-1`). | `cargo test -p little-clip-core --lib` (80 passed, 0 failed) |
| S4-FIX-1 | `crates/little-clip-driver/src/device.rs:188-198` | Replaced unchecked `u8` additions on USB handshake response bytes with `.checked_add` (`S4-6`). | `cargo test -p little-clip-driver --lib` (2 passed) |
| S4-FIX-2 | `crates/clip-media-worker/src/audio_filter.rs:40-42` | Added `filter.filter_name.is_null()` guard before `CStr::from_ptr` (`S4-9`). | `cargo test -p clip-media-worker --bins` (10 passed, 0 failed) |
| S4-FIX-3 | `crates/little-clip-nki/src/reader.rs:86-94,115-119` | Switched FastLZ `len` and `out.len() + len + 3` arithmetic to `checked_add` (`S4-10`). | `cargo test -p little-clip-nki --bins` (5 passed, 0 failed) |
| S5-FIX-1 | `crates/little-clip-ops/src/{auto_actions.rs:36, pipeline/recipes.rs:148, creative_fx/color.rs:5}` | Fixed `"hsctatracking"` casing, guarded empty query in `find_recipe_by_name`, and guarded 0-dimension images in `sample_bilinear_channel` (`S5-5`). | `cargo test -p little-clip-ops --lib` (10 passed) |
| S5-FIX-2 | `crates/little-clip-render/src/{cards/rf_sweep.rs:17, cards/pulse_signals.rs:37, cards/logic_capture.rs:43, primitives.rs:55}` | Guarded empty slices/zero divisors in RF sweep, pulse signals, logic capture, and `cell_size <= 0` spin loop in `draw_checkerboard_pattern` (`S5-12`, `S5-13`). | `cargo test -p little-clip-render --lib` (1 passed) |
| S5-FIX-3 | `crates/little-clip-scene/src/glb.rs:131-138` | Normalized node quaternions cleanly (checking `q.is_finite() && q.length_squared() > 1e-12`, falling back to `Quat::IDENTITY`) to avoid `glam` panic (`S5-16`). | `cargo test -p little-clip-scene --lib` (4 passed, 1 ignored) |
| S6-FIX-1 | `crates/clip-search/src/{store/restore.rs:119, reader/video.rs:107}` | Released `self.lexical` cache on `Store::apply_restore` (`S6-1`) and guarded `!timestamp.is_finite()` in video reader (`S6-5`). | `cargo test -p clip-search --lib` (41 passed; 7 failed unrelated: 6 missing `ffmpeg`/`clip-media-worker` on `PATH` + 1 pre-existing `abandoned_staging` test) |
| S7-FIX-1 | `crates/clip-workbench/src/{workbench/update.rs:91-96,239, rolling_audio_strip.rs:473,684, shell/screen_mirror.rs:118, script_editor.rs:37}` | Removed 120 ms idle repaint spin and capped playback repaint to 33 ms (`S7-1`), checked `.mid`/`.midi` before `p.is_file()` (`S7-2`), guarded zero width divisions, and filtered empty `.parent()` in `script_editor` (`S7-7`). | `cargo test -p clip-workbench --lib` (50 passed, 0 failed, 1 ignored) |
| S8-FIX-1 | `crates/clip-studios/src/audio_preview/tools/{hf_analysis.rs:178,234, inspect/waveform.rs:132}` | Clamped `sr.max(1)` before highpass and replaced expired `0.0` toast timestamp with `feedback_time()`, and guarded `dur.max(0.0001)` in `t_to_x` (`S8-8`). | `cargo test -p clip-studios --lib` (182 passed, 0 failed) |
| S9-FIX-1 | `crates/clip-studios/src/{binary_diff_view/mod.rs:339, pdf_view/studio.rs:237, spreadsheet_view/studio.rs:14-21, midi_view/studio.rs:42-48,396, text_editor.rs:696, conversion_decode_worker.rs:73}` | Consumed `Escape` in `binary_diff_view` (`S9-1`), filtered empty `.parent()` in `text_editor` & `conversion_decode_worker` (`S9-3`), guarded zero-width thumbnail (`S9-4`), removed blank-frame early returns on cancelled/non-closing `Escape` (`S9-7`), and used `saturating_add(1)` on `min_key` (`S9-8`). | `cargo test -p clip-studios --lib` (182 passed, 0 failed) |

---

## Section 0: Workspace Health, Automated Signals & Cross-Crate Hygiene

### Automated Baseline Summary (at `main` @ `e1ce0ce7`)
- **Disk headroom**: `185G` free on `/` (`/dev/nvme1n1p2`, 59% used).
- **Cross-crate boundaries (`cargo metadata --no-deps`)**:
  - `clip-file-manager` does **not** depend on `clip-workbench` (AGENTS.md compliant).
  - `clip-search` does **not** depend on `egui`, `eframe`, `egui_extras`, `egui_glow`, `egui-winit`, `clip-ui`, `clip-studios`, `clip-file-manager`, or `clip-workbench` (AGENTS.md compliant).
  - `clip-ui` does **not** depend on `rodio`, `midir`, audio codecs, or native file-dialog crates in `[dependencies]` (note: `eframe` and `egui_kittest` are in `[dev-dependencies]` only).
- **Direct vendor path dependencies bypassing `[patch.crates-io]`**: 5 crates depend directly on `../../vendor/*` by relative path (`filmr` in `clip-studios`, `minedmap-render` in `little-clip-core`, `ntsc-rs` in `little-clip-ops`, `document-svg-drawio`/`structurizr-*`/`tikra` in `little-clip-render`), while 13 others go through `[patch.crates-io]`.
- **Workspace clippy (`--all-targets` before inline fix)**:
  - **2 compilation errors** in `little-clip-core (lib test)` from `clippy::approx_constant` (fixed inline as `S0-FIX-1`).
  - **Warnings**: `little-clip-core` (20 lib / 28 test), `clip-file-manager` (52 lib / 58 test), `little-clip-ops` (3 lib), `clip-studios` (3 lib), `clip-workbench` (2 lib / 3 test), `little-clip-render` (1 lib / 5 test), `clipctl` (1). Wait: `AGENTS.md` targets `cargo clippy --workspace --all-targets -- -D warnings`, which currently fails across these crates.
  - **Manifest unused deps**: `little-clip-core/Cargo.toml:36` declares `mime_guess = "2.0"` unused; vendored `filmr` has unused `futures`.

### S0-1 (`P2` / `arch`) — Direct `Command::new` bypassing `little_clip_core::process::CommandRequest`
- **Location**: Multiple call sites outside `crates/little-clip-core/src/process.rs:384` (see detailed per-crate sections for verified call sites):
  - `clip-file-manager`: `file_manager/external.rs:36`, `system/console.rs:316`, `system/processes/mod.rs:185`, `system/worker.rs:163`
  - `clip-search`: `answer/extraction/sandbox.rs:201`
  - `clip-studios`: `audio_preview/export.rs:497,1221`, `audio_preview/tools/stem_separation/editor.rs:72`, `barcode_worker.rs:144`, `binary_diff_view/handoff.rs:158`, `conversion_decode_worker.rs:113`, `diff_view/handoff.rs:11`, `image_preview/tools/background_removal.rs:493,696`, `image_preview/tools/creative_fx/masks.rs:206,306`, `image_preview/tools/depth_map.rs:265`, `image_preview/tools/ocr.rs:809`, `shell/escape_hatch.rs:86,99`
  - `clip-workbench`: `workbench/viewers.rs:22`
  - `little-clipd`: `rolling_capture.rs:30,73`
- **Root cause / impact**: Bypassing `CommandRequest` risks missing fd inheritance/closing, admission slots, timeout/kill-on-cancel/drop, and PATH/cwd hardening (to be individually audited in Sections 4, 6, 7, 8, 9, 10, 11).
- **Fix direction**: Migrate subprocess invocations that spawn tools/decoders/helpers onto `CommandRequest::build_command` or document intentionally detached GUI/terminal launchers explicitly.

### S0-2 (`P2` / `maintainability`) — Severe God-File & High Cyclomatic Complexity Hotspots
- **Location**: 38 `.rs` files in `crates/` exceed 1,500 LOC; top `architecture_hotspots` (first-party) flags:
  - `crates/clip-studios/src/audio_preview/tools/inspect/waveform.rs:78-1514` (`render_waveform_canvas`, CCN=205)
  - `scripts/ui_acceptance_capture.py:1743-1926` (`validate_cli`, CCN=195)
  - `crates/clip-studios/src/image_preview/studio.rs:201-589` (`render_ui`, CCN=145)
  - `crates/little-clip-core/src/syntax.rs:302-450` (`map_extension_to_language`, CCN=144)
  - Largest god-files: `little-clip-core/src/geography/basemap.rs` (3,975 LOC), `clip-file-manager/src/file_manager/constellation/generated_model.rs` (3,012 LOC), `clip-file-manager/src/file_manager/geography.rs` (2,919 LOC), `little-clip-core/src/vcv/layout.rs` (2,742 LOC), `little-clipd/src/main.rs` (2,559 LOC), `clip-file-manager/src/file_manager/ui.rs` (2,489 LOC), `viewers.rs` (2,440 LOC), `eda/mod.rs` (2,366 LOC), `little-clip-core/src/eda/spice.rs` (2,329 LOC).
- **Fix direction**: Break up UI render monoliths (`render_waveform_canvas`, `render_ui`) and dispatch tables (`syntax.rs`) as covered in crate-specific sections.

### S0-3 (`P2` / `perf` & `safety` surface) — Automated Scan Volume Signals
- **`unsafe` blocks/fns/impls (non-test)**: 200 occurrences across `crates/` (heavily concentrated in `clip-file-manager/src/file_manager/geography/gpu.rs`, `embroidery/gpu.rs`, `gl_mesh.rs`, `app.rs`, and `little-clip-scene`). Audited per section.
- **`std::fs::{read,read_to_string,write}` (non-test)**: 299 occurrences across `crates/`. Must distinguish safe cache/config/bundled-asset access from user-supplied content paths requiring `FileSource` / `kernel_interface::open_content`.
- **`panic!`/`todo!`/`unimplemented!` in production compilation units**: Wait — only 10 real hits exist in non-test files once `_tests.rs`/`tests.rs` are excluded, and several (`viewers/escape.rs:145`, `stem_separation.rs:761`, etc.) appear inside `#[cfg(test)]` helpers or opt-in benchmark code (`dadaspec/profile.rs:36`). Individual files checked in crate sections.
- **Duplicate license bundle in `crates/little-clip-render/third_party/`**: `excalidraw-fonts-LICENSE-BUNDLE.txt` and `excalidraw-render-LICENSE-BUNDLE.txt` (1,154 lines) are byte-identical duplicates per `architecture_hotspots`. Also `mime_guess` unused dep in `little-clip-core/Cargo.toml:36`.

## Section 1: `little-clip-core` — Platform, IPC, Security, FileSource, Jobs, Kernel Interface & Media Core

### S1-1 (`P1` / `bug`) — UTF-8 byte-slice panic on untrusted input in `parse_hex_color` and `parse_hex_color_rgba_strict`
- **Location**: `crates/little-clip-core/src/color.rs:16-41` (`parse_hex_color`), `crates/little-clip-core/src/color.rs:46-73` (`parse_hex_color_rgba_strict`)
- **Root cause / impact**: Both functions check byte length (`3`, `6`, or `8`) and slice `&hex[0..2]`, `&hex[1..2]`, etc. without checking `is_ascii()`. `parse_hex_color` is called directly from `ClipItem::from_text` (`item.rs:505`) on arbitrary clipboard text. Multi-byte UTF-8 inputs starting with `#` of byte length 3, 6, or 8 (e.g., `"#aé"`, `"#a€bc"`) split a codepoint and panic `little-clipd` or `clip-workbench`.
- **Fix direction**: Guard with `if !hex.is_ascii() { return None; }` and `if !s.is_ascii() { return None; }` before slicing, and add UTF-8 regression tests.

### S1-2 (`P1` / `safety`) — Out-of-bounds slice panic in `heif_thumbnail` on malformed HEIF plane stride or truncated buffer
- **Location**: `crates/little-clip-core/src/gallery_image.rs:40-57` (`heif_thumbnail`)
- **Root cause / impact**: Allocates `plane.width as usize * plane.height as usize * 4` and slices `&row[..plane.width as usize * 4]` inside `plane.data.chunks(plane.stride)` without verifying `plane.width`/`plane.height` against the 32 MP pixel limit or verifying `plane.stride >= row_bytes` and `row.len() >= row_bytes`. Malformed HEIF/AVIF buffers panic.
- **Fix direction**: Compute checked `row_bytes`, enforce pixel cap on `plane.width`/`plane.height` as well as `handle`, require `plane.stride >= row_bytes`, and use `row.get(..row_bytes)?`.

### S1-3 (`P1` / `concurrency`) — `CacheBudget::maintain` holds global `Mutex` across full-directory `sweep` I/O and re-sweeps on every thumbnail lookup
- **Location**: `crates/little-clip-core/src/staging/cache.rs:22-34` (`CacheBudget::maintain`), `crates/little-clip-core/src/gallery_image/thumbnail_cache.rs:10-25` (`thumbnail_cache::path`)
- **Root cause / impact**: `CacheBudget::maintain` holds `self.usage.lock()` across the entire `sweep(...)` (dir pin, `read_dir`, `stat`, sort, `try_lock`, `unlink`). Worse, `thumbnail_cache::path()` invokes `BUDGET.maintain` on every lookup—even cache hits (`gallery_image/thumbnail.rs:24-31`). When `over_budget` stays true (e.g., due to locked files), every thumbnail worker serializes on a global mutex while doing full-directory scans.
- **Fix direction**: Release the `Mutex` before `sweep()` (guarding concurrent sweeps with a `sweeping: bool` flag), and trigger budget maintenance on writes (`thumbnail_cache::save`) or rate-limited intervals rather than every `path()` lookup.

### S1-4 (`P1` / `safety`) — Unbounded `read_content` calls in `ClipItem` image/animation paths allow OOM on large files
- **Location**: `crates/little-clip-core/src/item.rs:621-624,1121-1122,1196-1198,1427,1436` (`ClipItem::from_image_file`, `from_animated_image`, `from_single_file`, `resolve_image_data`)
- **Root cause / impact**: Calls `kernel_interface::read_content(path)` (`kernel_interface.rs:314-318`), which performs an uncapped `read_to_end`. Copying a path or `file://` URI to a multi-GiB image/SVG/GIF/WebP loads the entire payload into RAM.
- **Fix direction**: Use `kernel_interface::read_content_bounded` (matching the 64 MiB limit in `gallery_image/thumbnail.rs:92`) and fall back to path-only `FileBatch` items for oversized files.

### S1-5 (`P2` / `arch`) — `file_inventory::collect_directory` re-resolves unpinned `&path` for `Directory.system` in `read_pinned_directory`
- **Location**: `crates/little-clip-core/src/file_inventory.rs:205-298` (`read_pinned_directory`, `collect_directory`, line `288`)
- **Root cause / impact**: `collect_directory` uses `held.unwrap_or(&path)` for metadata and mount identity, except line 288 classifies `&path` directly. If `&path` was swapped/moved after pinning, `Directory.system` reflects the unpinned pathname rather than the pinned directory handle.
- **Fix direction**: Classify `held.unwrap_or(&path)` on line 288.

### S1-6 (`P2` / `bug`) — `FileSource::write` fails with `ENOENT` on single-component relative destination paths
- **Location**: `crates/little-clip-core/src/file_source.rs:286-294` (`FileSource::write`)
- **Root cause / impact**: `destination.parent().unwrap_or(Path::new("."))` yields `Some(Path::new(""))` for relative filenames like `"output.txt"`, causing `pin_content_directory("")` to fail with `ENOENT`.
- **Fix direction**: Filter `!p.as_os_str().is_empty()` before `.unwrap_or(Path::new("."))` (matching `CommandRequest::arg_content_output` in `process.rs:208-211`).

### S1-7 (`P2` / `bug`) — Unchecked `limit as u64 + 1` overflow in bounded file and ZIP readers
- **Location**: `crates/little-clip-core/src/file_source.rs:382` (`read_file_bytes`), `crates/little-clip-core/src/kernel_interface.rs:323` (`read_content_bounded`), `crates/little-clip-core/src/zip_content.rs:103` (`entry`)
- **Root cause / impact**: `limit as u64 + 1` / `+ u64::from(complete)` panics in debug and wraps to `0` in release when `limit == usize::MAX` on 64-bit targets.
- **Fix direction**: Use `(limit as u64).saturating_add(...)` (matching `file_source.rs:427`).

### S1-8 (`P2` / `bug`) — `ClipItem::from_multi_image` panics when given an empty `Vec<PathBuf>`
- **Location**: `crates/little-clip-core/src/item.rs:1289-1303` (`ClipItem::from_multi_image`)
- **Root cause / impact**: Directly indexes `paths[0]` on line 1299, unlike `ClipItem::from_files` (line 1245) which uses `paths.first()`.
- **Fix direction**: Use `paths.first()` with a safe fallback or change signature/guard empty slices.

### S1-9 (`P2` / `bug`) — Non-atomic config writes and relative-path fallback when `XDG_*`/`HOME` env vars are empty
- **Location**: `crates/little-clip-core/src/config.rs:1177-1217,1266-1274` (`find_config_file_path`, `save_settings_to_file`, `get_user_config_path`), `crates/little-clip-core/src/ipc.rs:11-16`, `crates/little-clip-core/src/staging.rs:290-291`, `crates/little-clip-core/src/gallery_image/metadata.rs:238-240`, `crates/little-clip-core/src/item.rs:1503`
- **Root cause / impact**: `save_settings_to_file` overwrites `config.toml` directly via `std::fs::write` without creating parent dirs or staging + atomic rename, and falls back to CWD `"config.toml"` rather than `get_user_config_path()`. Furthermore, empty `XDG_CONFIG_HOME`, `XDG_RUNTIME_DIR`, `XDG_CACHE_HOME`, or `HOME` env vars produce relative CWD paths instead of falling back.
- **Fix direction**: Filter `!v.is_empty()` when reading env vars; update `save_settings_to_file` to default to `get_user_config_path()`, create parent directories, and write via atomic temp-file + persist.

### S1-10 (`P2` / `bug`) — JPEG and RAW metadata paths do not validate EXIF `Orientation` to `1..=8`
- **Location**: `crates/little-clip-core/src/gallery_image/metadata.rs:147-152,229` (`read_exif`, `raw_metadata`)
- **Root cause / impact**: Unlike the TIFF branch (line 161), JPEG and RAW cast `.unwrap_or(1) as u8` without clamping/filtering to `1..=8`, persisting invalid or truncated orientation tags (`0`, `>8`) to cache.
- **Fix direction**: Apply `u8::try_from(v).ok().filter(|v| (1..=8).contains(v)).unwrap_or(1)`.

### S1-11 (`P3` / `concurrency`) — `BackgroundJobs` worker threads do not recover from job panics
- **Location**: `crates/little-clip-core/src/jobs.rs:73-84` (`BackgroundJobs::new`)
- **Root cause / impact**: A panicking job kills its worker thread permanently, shrinking the pool (a 1-worker pool stalls forever and fails subsequent submissions with `QueueFull`).
- **Fix direction**: Wrap `job()` in `std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))` and log panics.

### S1-12 (`P3` / `bug`) — Empty `AiModelsConfig` URL overrides unfiltered; negative `max_value_bytes` ignored in `sqlite_snapshot::open`
- **Location**: `crates/little-clip-core/src/config.rs:1102-1173`, `crates/little-clip-core/src/sqlite_snapshot.rs:29` (`sqlite_snapshot::open`)
- **Root cause / impact**: Most `AppConfig::*_model*_url` getters omit `.filter(|u| !u.trim().is_empty())` so `""` overrides the default URL; `sqlite_snapshot::open` passes negative `max_value_bytes` directly to `SQLITE_LIMIT_LENGTH` where SQLite treats negative values as no-op (leaving the 1 GB limit active).
- **Fix direction**: Filter empty model URLs consistently; reject `max_value_bytes < 0` with `Err(rusqlite::Error::InvalidQuery)`.

### S1-13 (`P3` / `duplication`) — Duplicated editor resolution and byte-size formatting helpers
- **Location**: `crates/little-clip-core/src/config.rs:598-618,644-662` (`WorkbenchConfig::resolve_editor`, `TextConfig::resolve_editor`), `crates/little-clip-core/src/item.rs:1604-1614` (`format_bytes`), `crates/little-clip-core/src/file_inventory.rs:386-399` (`format_size`)
- **Root cause / impact**: Identical `$VISUAL`/`$EDITOR` fallback logic duplicated in `config.rs`; overlapping byte-formatting helpers across `item.rs` and `file_inventory.rs`.
- **Fix direction**: Extract shared `resolve_editor_command` helper in `config.rs` and consolidate formatting where label conventions agree.

## Section 2: `little-clip-core` — Domain Parsers & Document/Media Decoders

*(Note: `audio/dadaspec/profile.rs` is gated behind `#[cfg(test)]` in `audio/dadaspec.rs:24-25` and its benchmark test is `#[ignore]`, so its `.unwrap()`/`panic!`/`dlopen` calls do not compile into production binaries.)*

### S2-1 (`P0` / `safety`) — Unbounded WAV buffer allocation & `u32` RIFF overflow in MIDI synthesis
- **Location**: `crates/little-clip-core/src/presentation/midi.rs:163-182, 269-290, 671-675, 860-863, 977-981` (`MidiData::parse_bytes`, `MidiData::synthesize_tracks_to_wav`)
- **Root cause / impact**: `MidiData::parse_bytes` derives `duration_sec` from untrusted MIDI delta ticks (`u28::MAX`) and tempo events (`u24::MAX`) with no cap (~4.5×10⁹ s possible in a tiny `.mid`). `synthesize_tracks_to_wav` allocates `vec![0.0f32; ((self.duration_sec + 0.6) * sample_rate as f32).ceil() as usize]` causing immediate OOM abort/panic. Also `start_sample + dur_samples + release_samples` can overflow `usize`, and `data_size = (buffer.len() * 2) as u32` / `36 + data_size` silently truncates/overflows above 4 GiB.
- **Fix direction**: Enforce a hard duration/sample budget via `checked_mul` bounded well below `(u32::MAX - 44) / 2` in `synthesize_tracks_to_wav`, return `Result` cleanly on overflow/budget overrun, use `saturating_add` for sample ranges, and clamp/reject non-finite/extreme timestamps in `parse_bytes`.

### S2-2 (`P0` / `safety`) — Unbounded frame allocation in `decode_animated_bytes`
- **Location**: `crates/little-clip-core/src/animation.rs:164-201` (`decode_animated_bytes`)
- **Root cause / impact**: `GifDecoder::new` and `WebPDecoder::new` run without `image::Limits` (`set_limits`), collecting up to `max_frames.saturating_mul(2)` full-resolution `Frame` buffers into a `Vec` before `process_image_frames` inspects dimensions. A crafted 65535×65535 GIF/WebP allocates ~17 GiB per frame and OOMs the worker/app.
- **Fix direction**: Apply `crate::item::raster_preview_limits()` via `ImageDecoder::set_limits` (or inspect header dimensions first) and resize/encode frames incrementally while streaming the `into_frames()` iterator instead of buffering all full-res frames.

### S2-3 (`P0` / `bug`) — Signed-to-unsigned cast overflow & OOB slice panic in `parse_gshhg_b`
- **Location**: `crates/little-clip-core/src/geography/basemap.rs:2459-2499` (`parse_gshhg_b`, lines `2464-2480`)
- **Root cause / impact**: `i32::from_be_bytes(...) as usize` sign-extends negative counts (e.g., `-1` → `usize::MAX`), `n.saturating_mul(8)` yields `usize::MAX`, and `pos + needed > bytes.len()` panics on overflow in debug builds or wraps to `pos - 1` in release builds, bypassing the bounds check and panicking at `bytes[p..p + 4]`.
- **Fix direction**: Parse `n` via `usize::try_from(i32::from_be_bytes(...))` and verify `n.checked_mul(8)` + `pos.checked_add(needed) <= Some(bytes.len())`.

### S2-4 (`P1` / `safety`) — Arbitrary ordinary-file reads via unvalidated resource paths in Xournal++ and 3D model parsers
- **Location**: `crates/little-clip-core/src/notebook/xournal/render/background.rs:82-123, 143-166` (`load_reference`, `companion`), `crates/little-clip-core/src/presentation/model3d/inputs.rs:70-89, 135-175` (`Prepared::obj`, `Prepared::rewrite_json`, `resource_path`), `crates/little-clip-core/src/presentation/model3d/materials.rs:78-82, 95-111` (`convert`, `obj_libraries`)
- **Root cause / impact**: Both Xournal++ `<background filename="..."/>` (`attached == false`) and 3D `.gltf`/`.obj`/`.mtl` resource loaders accept arbitrary absolute paths, `file://` URIs, and `..` parent traversals, letting untrusted input files open arbitrary ordinary user-readable files for preview rendering/fingerprinting. `materials::obj_libraries` also calls `BufReader::new(file).lines()` without a byte or line cap.
- **Fix direction**: Confine companion/linked resources under the document's parent directory (rejecting `is_absolute()`, `file://`, backslashes, and `ParentDir` components unless explicitly rewritten to a validated `/proc/self/fd`), and cap `materials::obj_libraries` with `.take(MAX_SOURCE)` and `MAX_RESOURCES`.

### S2-5 (`P1` / `bug`) — `SampleBuffer` capacity panic in `compute_spectral_colors` & channel/sample-rate panics in audio decoders
- **Location**: `crates/little-clip-core/src/audio/decode.rs:1210-1232` (`compute_spectral_colors`), `395, 424-447, 472` (`compute_audio_analysis_inner`), `crates/little-clip-core/src/audio/sampled_wave.rs:183-208` (`append_plane`)
- **Root cause / impact**: `compute_spectral_colors` allocates `sample_buf` once on the first packet instead of calling `conversion_buffer`, panicking in `copy_interleaved_ref` on variable-frame codecs (Vorbis/Opus/FLAC/AAC) when a later packet is larger. Both analysis paths index using `track.codec_params.channels` rather than `decoded.spec().channels.count()`, `compute_audio_analysis_inner` divides by `sample_rate == 0`, and `SampledWave::append_plane` slices planar samples without bounds checking channel/frame counts.
- **Fix direction**: Use `conversion_buffer` in `compute_spectral_colors`, query `decoded.spec().channels.count()` per packet, reject `sample_rate == 0`, and bounds-check channel/frame ranges in `append_plane` returning `Result`.

### S2-6 (`P2` / `safety`) — Unbounded PDF outline recursion & uncapped `lopdf` file loading
- **Location**: `crates/little-clip-core/src/pdf.rs:304-351, 442-476, 494-521` (`read_pdf_outline`, `flatten_pdf_outline`, `delete_pdf_pages`, `rotate_pdf_page`)
- **Root cause / impact**: `flatten_pdf_outline` recurses without depth/count limits; `lopdf::Document::load_from` reads uncapped `File` handles (allowing multi-GiB/sparse PDF OOM); `delete_pdf_pages` checks `pages_to_delete.len() >= pages.len()` before deduplicating `unique_pages`, rejecting valid requests with duplicate indices, and truncates `page as u32`.
- **Fix direction**: Convert `flatten_pdf_outline` to an explicit bounded stack, enforce a PDF byte budget before `load_from`, use `u32::try_from(page)`, and check delete count after deduplication.

### S2-7 (`P2` / `perf`) — Multi-gigabyte peak RAM per file in `compute_audio_analysis_inner`
- **Location**: `crates/little-clip-core/src/audio/decode.rs:401-410, 488, 628-637, 686, 1034, 1079` (`compute_audio_analysis_inner`)
- **Root cause / impact**: Retains up to 86.4M stereo `f32` frames (~691 MB), plus `claimed: Vec<bool>` (86 MB) and a duplicated `mixed_samples: Vec<f32>` (345 MB) plus pyramids/spectrograms (>1.1 GB RAM per track), and clones full `FullAudioAnalysis` inside `on_progress` callbacks.
- **Fix direction**: Compute mono mix on the fly per FFT/transient window rather than materializing a third 345 MB buffer, and avoid cloning full `FullAudioAnalysis` in progress callbacks (`Arc<[T]>`).

### S2-8 (`P2` / `duplication`) — `geography/basemap.rs` (3,975 LOC) duplicated SHP/DBF indexers, GeoJSON parsers, and bilinear samplers
- **Location**: `crates/little-clip-core/src/geography/basemap.rs:214-249, 499-756, 1175-1447, 1524-1714, 2409-2825`
- **Root cause / impact**: Packs 15+ subsystems into 3,975 lines, duplicating ~500 LOC between `GrwlSummaryIndex` and `HydroRiversIndex`, 4 GeoJSON parsers, and 4 equirectangular bilinear samplers (where `Ne2FullSampler::sample_rgb` omits the `is_finite()` guard present in the other 3).
- **Fix direction**: Split into focused submodules (`rivers.rs`, `rasters.rs`, `vectors.rs`, `camera.rs`, `assets.rs`) with shared SHP/DBF spatial index, GeoJSON ring downsampler, and bilinear coordinate helpers.

### S2-9 (`P2` / `anti-pattern`) — `syntax.rs` (CCN=144) parallel language match tables & full-file JSON DOM parse
- **Location**: `crates/little-clip-core/src/syntax.rs:112-118, 302-450, 453-593, 696-737`
- **Root cause / impact**: Maintains 3 separate ~40–144-arm match tables over the same language IDs, allocates `ext.to_lowercase()` per lookup, and parses an entire untrusted string into `serde_json::Value` DOM inside `check_structural_format` solely for language sniffing.
- **Fix direction**: Consolidate into one static `&[LanguageSpec]` descriptor table with case-insensitive ASCII matching, and replace DOM parsing with `serde::de::IgnoredAny` on a size-capped input.

## Section 3: `little-clip-core` — Engineering, EDA & VCV Subsystems

*(Summary: Binary container decoders across `packets`, `can/blf`, `jls`, `logic`, `scope`, `tags`, `vcv/archive`, and `eda/gerber` enforce explicit read/recursion limits, and `partial_cmp` calls avoid `.unwrap()`. Verified findings below cover numerical stability edge cases and duplicated utilities.)*

### S3-1 (`P1` / `bug`) — `parabolic_peak` produces `NaN` on flat 3-bin plateaus despite `.clamp()` *(Fixed inline in `S3-FIX-1`)*
- **Location**: `crates/little-clip-core/src/engineering/analysis/spectrum.rs:214-225,277-285` (`dominant_oscillation`, `parabolic_peak`)
- **Root cause / impact**: `(-slope / curvature).clamp(-0.5, 0.5)` returns `NaN` when `curvature == 0.0` (`left == center == right`, producing `0.0 / 0.0` which passes through `.clamp`), causing `dominant_oscillation` to silently return `None`.
- **Fix direction**: Fixed inline by guarding `!curvature.is_finite() || curvature >= 0.0` and `!delta.is_finite()` before dividing.

### S3-2 (`P1` / `bug`) — HPGL arc radius overflow and non-finite poisoning of `draw_length_mm`
- **Location**: `crates/little-clip-core/src/eda/hpgl.rs:89-99,475-511` (`HpglDocument::parse`, `Parser::apply_arc`)
- **Root cause / impact**: Unlike `apply_circle` and `apply_wedge`, `apply_arc` uses `(dx * dx + dy * dy).sqrt()` instead of `dx.hypot(dy)` and omits `!radius.is_finite()`. Large finite coordinates (`>1.34e154`) overflow to `f64::INFINITY` and poison `draw_length_mm` in `HpglDocument::parse`.
- **Fix direction**: Switch to `dx.hypot(dy)`, guard `!radius.is_finite()` in `apply_arc`, and use finite-guarded `.hypot()` in `HpglDocument::parse`.

### S3-3 (`P2` / `bug`) — Touchstone `crossing` can divide by zero and emit `NaN` frequencies
- **Location**: `crates/little-clip-core/src/engineering/touchstone/bandwidth.rs:191-202` (`crossing`)
- **Root cause / impact**: Divides by `(b.level - a.level)` / `(right - left)` prior to `.clamp(0.0, 1.0)`. Zero denominator yields `NaN` (from `0.0/0.0` or threshold underflow) which survives `.clamp()`.
- **Fix direction**: Return `a.point.frequency_hz` whenever the denominator is zero or non-finite.

### S3-4 (`P2` / `bug`) — `Measurement::add` subnormal span underflow yields `NaN` band indices
- **Location**: `crates/little-clip-core/src/engineering/analysis/measurements.rs:85-100,146-154` (`MeasurementGrid::measure`, `Measurement::add`)
- **Root cause / impact**: `spacing = (span.end - span.start) / 64.0` underflows to `0.0` for positive subnormal spans `< 64 * f64::MIN_POSITIVE`, turning `(time - start) / spacing` into `NaN` past `.clamp()` and silently skipping accumulation.
- **Fix direction**: Return early if `!spacing.is_finite() || spacing <= 0.0`.

### S3-5 (`P2` / `bug`) — Unchecked division by `length` in SPICE `primitive_symbol`
- **Location**: `crates/little-clip-core/src/eda/spice/schematic.rs:753-762` (`primitive_symbol`)
- **Root cause / impact**: Computes `[dx / length, dy / length]` without guarding `length == 0.0 || !length.is_finite()`; coincident pin coordinates emit `NaN` scene geometry.
- **Fix direction**: Guard `!length.is_finite() || length < 1e-12` before normalization.

### S3-6 (`P2` / `bug`) — Zero-dimension panel image produces `Inf`/`NaN` aspect and scale in VCV panels
- **Location**: `crates/little-clip-core/src/vcv/panels.rs:206-210,1056-1074,1086-1098` (`collect_panels`, `decode_panel`, `resize_panel`)
- **Root cause / impact**: `decode_panel` and `collect_panels` enforce max bounds but do not reject `width == 0 || height == 0`, propagating `Inf`/`NaN` into `PanelAsset::aspect` and rendered SVG attributes (`render.rs:622`).
- **Fix direction**: Skip or reject `width == 0 || height == 0` in `decode_panel` and `collect_panels`.

### S3-7 (`P2` / `bug`) — Span overflow to `f64::INFINITY` in SPICE waveform curve projection
- **Location**: `crates/little-clip-core/src/eda/spice.rs:1632-1664` (`draw_waveform_curves`)
- **Root cause / impact**: `(ymax - ymin)` overflows to `f64::INFINITY` across wide finite extrema (`> f64::MAX`), collapsing finite curves to `0.0` or `NaN`.
- **Fix direction**: Compute half-scaled spans (`ymax * 0.5 - ymin * 0.5`) or guard `!xspan.is_finite() || !yspan.is_finite()`.

### S3-8 (`P3` / `duplication`) — Duplicated byte readers, Hann window, MIDI note table, and activity-bucketing utilities
- **Location**:
  - LE slice readers across `jls.rs:314-324`, `can/blf.rs:475-481`, `scope/siglent.rs:143-145`, `logic/{archive,rle,saleae}.rs`
  - Hann window formula in `engineering/iq/spectra.rs:321-323` duplicating `SpectrumWindow::Hann.weight` (`analysis/spectrum.rs:20-30`)
  - MIDI note names in `vcv/catalog.rs:746-753` duplicating `presentation/midi.rs:33-48`
  - `i128` bit-shift adaptive `Activity` accumulator in `packets/index.rs:234-286` vs `can/index.rs:473-518`
  - Identical `check_cancel` wrappers across 9 `engineering/*` modules
- **Fix direction**: Share `SpectrumWindow::Hann.weight`, `midi_note_name`, and common LE/`check_cancel`/activity-bucket helpers across `engineering`/`vcv`.

## Section 4: Daemon, Driver, CLI, Media Worker/Protocol & NKI

*(Verified clean areas: `display_worker.rs` USB display-owner thread properly decouples via `watch::Sender`, maintains keepalive/retry pacing, re-reads newest frame after slow open/send, drops driver before reopen, and never joins on the async executor; `pipeline.rs` and `lock_monitor.rs` use `BackgroundJobs` / `CommandRequest` cleanly; `clip-media-protocol`, `playback.rs`, `probe.rs`, and `little-clip-nki` bounds checks are solid except `reader.rs` `S4-10`.)*

### S4-1 (`P1` / `arch`) — `rolling_capture.rs` spawns `pw-record` / `parec` via raw `Command::new` and blocks in `read` without settings reload polling
- **Location**: `crates/little-clipd/src/rolling_capture.rs:27-99,127-192` (`spawn_capture_child`, `run_capture_loop`)
- **Root cause / impact**: Directly invokes `Command::new("pw-record")` (`:30`) and `Command::new("parec")` (`:73`) bypassing `CommandRequest` (missing `.own_process_group().die_with_parent()`), and runs an infinite loop on a detached thread (`start_rolling_capture_thread`) with no `Drop` cleanup guard. On `little-clipd` crash/panic/SIGKILL, the child keeps recording audio as an orphan. Also `stdout.read` (`:109`) blocks with no poll timeout, preventing `capture_settings_changed` (`:171`) from applying during silent periods.
- **Fix direction**: Use `CommandRequest::new(...).own_process_group().die_with_parent()`, add a `Drop` guard killing/reaping the child, and `poll()` `stdout` (250–500 ms) to check `capture_settings_changed` / shutdown.

### S4-2 (`P1` / `safety`) — IPC socket binds without `0o600` permissions; `/tmp` fallbacks expose shared multi-user TOCTOU
- **Location**: `crates/little-clipd/src/main.rs:466-474,311-324,1771-1779` (`run_daemon`, `get_last_action_path`, `get_rolling_snapshot_dir`)
- **Root cause / impact**: `run_daemon` runs `remove_file(&sock_path)` + `UnixListener::bind(&sock_path)` without `0o700` parent / `0o600` socket permissions. If `XDG_RUNTIME_DIR` is unset, it falls back directly to `/tmp/little-screen-clip.sock` (`last_action.json` and `rolling_snapshots` also fall back to `/tmp`), exposing clipboard reads and `ExecuteGraphYaml` to other local users or `/tmp` races.
- **Fix direction**: Restrict `/tmp` fallbacks to a `0o700` UID-verified private runtime subdir and enforce `0o600` socket permissions cleanly before accepting connections.

### S4-3 (`P1` / `concurrency`) — Clipboard watcher delays claiming `ClipboardRoute` until after 5 s transfer + blocking decode, racing `clipctl`'s 350 ms fallback
- **Location**: `crates/little-clipd/src/main.rs:1373-1460` (`watch_clipboard_events`, `capture_clipboard_selection`), `crates/clipctl/src/copy.rs:99-147` (`finish_route`)
- **Root cause / impact**: `watch_clipboard_events` awaits `incoming.read().await` (up to 5 s) and `spawn_blocking` decode (`:1408-1424`) before calling `route_next_clipboard.write().await.take_observed(...)` at `:1440-1444`, whereas `clipctl` polls `GetClipboardRoute` for only `350 ms` before sending `CancelClipboardRoute`. Slow transfers/decodes trigger premature cancel + stale Primary fallback on `RightHand` while routing the actual item to `LeftHand`.
- **Fix direction**: Claim `route_next_clipboard` immediately upon receiving a non-initial selection in `watch_clipboard_events` before awaiting transfer/decode, passing the claimed `(hand, restore)` into `capture_clipboard_selection`.

### S4-4 (`P2` / `concurrency`) — `maybe_restore_os_clipboard_after_route` overwrites newer copies after 80 ms; poller stamps `observed` too late
- **Location**: `crates/little-clipd/src/main.rs:292-308,1532,1590` (`maybe_restore_os_clipboard_after_route`, `run_clipboard_poller`)
- **Root cause / impact**: Sleeping 80 ms then unconditionally restoring `left_item` clobbers a rapid user copy performed in that window; `run_clipboard_poller` calls `Instant::now()` after `poll_clipboard_*.await` instead of before, misattributing older selections.
- **Fix direction**: Snapshot `left_item.id` (and serial) and verify unchanged after the 80 ms sleep; capture `observed = Instant::now()` before `poll_clipboard_*`.

### S4-5 (`P2` / `bug`) — Missing IPC timeouts/bounds in `little-clipd`/`clipctl`, plus Primary fallback buffer exceeds `MAX_IPC_REQUEST_BYTES`
- **Location**: `crates/little-clipd/src/main.rs:663-686,1087-1093` (`handle_client`), `crates/clipctl/src/main.rs:123-139` (`send_ipc_req`), `crates/clipctl/src/copy.rs:72-88` (`copy_to_hand`)
- **Root cause / impact**: `handle_client` lacks read/write idle timeouts; `clipctl::send_ipc_req` has unbounded `lines().next_line()` and no timeout; `copy_to_hand` reads up to 1 MiB Primary text and serializes JSON `PushText`, exceeding `MAX_IPC_REQUEST_BYTES` (1 MiB) with JSON overhead.
- **Fix direction**: Add read/write timeouts in `handle_client` and response bounds/timeouts in `clipctl::send_ipc_req`; cap fallback text JSON size cleanly below 1 MiB.

### S4-6 (`P2` / `bug`) — Unchecked `u8` addition on USB handshake bytes in `TrofeoDriver::do_handshake`
- **Location**: `crates/little-clip-driver/src/device.rs:188-198` (`TrofeoDriver::do_handshake`)
- **Root cause / impact**: `49 + response[20]`, `64 + raw_pm`, and `raw_sub + 1` panic in debug or wrap in release on malformed `EP_IN` packets.
- **Fix direction**: Use `.checked_add(...)` returning `DriverError::HandshakeFailed`.

### S4-7 (`P2` / `perf`) — Wayland `data_control` watcher leaks `ZwlrDataControlOfferV1` proxies for unpromoted offers
- **Location**: `crates/little-clipd/src/clipboard_events/wayland.rs:156-207` (`Dispatch<ZwlrDataControlDeviceV1>`, `Dispatch<ZwlrDataControlOfferV1>`)
- **Root cause / impact**: Offers are added without per-offer MIME cap and only removed on `Selection`/`PrimarySelection`; superseded/abandoned offers remain in `state.offers` keeping Wayland proxies alive indefinitely.
- **Fix direction**: Track and destroy superseded unattached offer proxies and cap MIME entries per offer.

### S4-8 (`P2` / `arch`) — `little-clipd` reads files via raw `std::fs::read` and falls back to blocking I/O on async workers
- **Location**: `crates/little-clipd/src/main.rs:742-785,1337-1350,1709-1717` (`handle_client`, `schedule_multi_image_thumbnail_generation`, `copy_image_file`)
- **Root cause / impact**: `std::fs::read` at `:1340` and `:1712` bypasses `kernel_interface::read_content` pseudo-fs/FIFO protection; `.unwrap_or_else(|_| ClipItem::from_single_file(...))` at `:747`/`:772` runs blocking file I/O on Tokio async threads if `spawn_blocking` returns `JoinError`.
- **Fix direction**: Switch both image reads to `kernel_interface::read_content`, and return `IpcResponse::Error` on `JoinError`.

### S4-9 (`P2` / `safety`) — `clip-media-worker` passes unvalidated `time_base` to FFmpeg `rescale` and omits null check on `filter.filter_name`
- **Location**: `crates/clip-media-worker/src/audio_render.rs:175,200,208,254,281`, `crates/clip-media-worker/src/video.rs:135,140-142,238,255,274`, `crates/clip-media-worker/src/audio_filter.rs:41`, `crates/clip-media-worker/src/video/timeline.rs:21,51`
- **Root cause / impact**: Missing `time_base.numerator() > 0 && time_base.denominator() > 0` check before `.rescale(...)` (`av_rescale_q` SIGFPE/assert risk on malformed containers); `CStr::from_ptr(filter.filter_name)` lacks `.is_null()` check; `timeline.rs:51` allows `duration_ms` up to `9e12`, exceeding `i32::MAX` when formatted into FFmpeg `fps=` rational.
- **Fix direction**: Validate `time_base` num/den > 0 on stream open, guard `filter.filter_name.is_null()`, and reduce/bound `fps` rational terms to `i32`.

### S4-10 (`P3` / `bug`) — `little-clip-nki` FastLZ `match_length` uses unchecked `usize` addition
- **Location**: `crates/little-clip-nki/src/reader.rs:88,106-118` (`fastlz`, `match_length`)
- **Root cause / impact**: Unchecked `len += code` and `out.len() + len + 3` can wrap on 32-bit targets.
- **Fix direction**: Use `checked_add` returning an error on overflow.

## Section 5: `little-clip-ops`, `little-clip-render` & `little-clip-scene`

*(Note: `little-clip-scene` uses `wgpu` + `wgpu-3dgs-viewer` with RAII GPU resources; zero `unsafe` blocks or manual GL Drop leaks exist there.)*

### S5-1 (`P0` / `safety`) — `TextCase` node interpolates `target_case` directly into `python3 -c` source (code injection)
- **Location**: `crates/little-clip-ops/src/pipeline/executor.rs:300-348` (`PipelineExecutor::execute_node`, `NodeKind::TextCase`, `NodeKind::TextSlugify`)
- **Root cause / impact**: `node.props["target_case"]` is interpolated via `format!("... case = \"{}\" ...", target_case)` into `python3 -c`, letting untrusted YAML recipes inject arbitrary Python code (`TextSlugify` also unnecessarily spawns `python3 -c`).
- **Fix direction**: Run `TextCase` and `TextSlugify` in pure Rust using `op_case_transform` / `op_slugify` (`little-clip-ops/src/lib.rs:887-970`) or pass arguments via `sys.argv` instead of format strings.

### S5-2 (`P1` / `safety`) — Path traversal in `sync_recipe_script_headers_in_dir` and `resolve_recipe_script_path`
- **Location**: `crates/little-clip-ops/src/pipeline/recipes.rs:517-590`, `crates/little-clip-ops/src/pipeline/executor.rs:162-169,823-859`
- **Root cause / impact**: `sync_recipe_script_headers_in_dir` joins `node.props["script_file"]` directly onto `dir` without checking for `is_absolute()` or `..`, letting imported recipes overwrite/prepend `# Recipe:` headers on files outside `recipes/`. `resolve_recipe_script_path` also permits arbitrary absolute script paths.
- **Fix direction**: Require `script_file` to be a single `Component::Normal` filename (matching `archive_name` at `executor.rs:791-795`).

### S5-3 (`P1` / `bug`) — `digital_decode` divides by zero and aborts on `Vec::with_capacity(usize::MAX)` when `sample_rate == 0`
- **Location**: `crates/little-clip-ops/src/digital_decode.rs:123-130,180-209,408-429,514-529,761-811` (`resample_linear`, `goertzel_power`, `decode_dtmf`, `detect_cw_peak_frequency`, `decode_ft8`, `decode_wspr`)
- **Root cause / impact**: `src_rate == 0` yields `ratio = 0.0` → `+inf` → `dst_len = usize::MAX` capacity overflow panic in `resample_linear`; `decode_ft8`/`decode_wspr` let `+inf >= min_duration_sec` pass; `goertzel_power` divides by `0` emitting `NaN`.
- **Fix direction**: Guard `src_rate == 0 || dst_rate == 0` in `resample_linear` and `sample_rate <= 0` in all decoders.

### S5-4 (`P1` / `bug`) — `hf_audio` panics on low `sample_rate`, `NaN` cutoff, `fft_size == 1`, and huge stretch ratios
- **Location**: `crates/little-clip-ops/src/hf_audio.rs:65-88,149-160,207-212,241-243`
- **Root cause / impact**: `BiquadHighPass::new` panics in `cutoff_hz.clamp(10.0, nyquist * 0.99)` if `sample_rate < 20.21` or `NaN`; `resample_stretch` skips `NaN`/`INFINITY` bounds on allocation; `render_hf_viewport_spectrogram` allows `fft_size == 1` (`NaN` Hann) or `1 << 30` OOM.
- **Fix direction**: Guard finiteness and clamp ordering in `BiquadHighPass::new`, bound `factor` and `out_len` in `resample_stretch`, and restrict `fft_size` to `16..=16384`.

### S5-5 (`P1` / `bug`) — `sample_bilinear_channel` panics on 0-dimension images *(Fixed inline in `S5-FIX-1`)*
- **Location**: `crates/little-clip-ops/src/creative_fx/color.rs:5-14`
- **Root cause / impact**: `w - 1.0 == -1.0` panicked inside `x.clamp(0.0, w - 1.0)` and underflowed `width - 1`.
- **Fix direction**: Fixed inline with an early return for zero-width/height images (also fixed `auto_actions.rs:36` `"hsctatracking"` casing and `recipes.rs:148` empty search query).

### S5-6 (`P1` / `bug`) — `image_diff` panics on short RGBA slices, overflows `u32` offsets, and accepts `NaN` threshold / `max_dim == 0`
- **Location**: `crates/little-clip-ops/src/image_diff.rs:174-175,283-286,585-615`, `crates/little-clip-ops/src/pipeline/executor.rs:622-626`
- **Root cause / impact**: `downsample_rgba` slices `&rgba[s_idx..s_idx + 4]` without validating buffer length, runs when `max_dim == 0`, multiplies offsets by `4` in `u32` (overflowing >= 1 GiB RGBA), and `NodeKind::ImageDiff` passes `NaN` thresholds.
- **Fix direction**: Validate buffer lengths, `max_dim > 0`, checked `usize` arithmetic, and `threshold.is_finite()`.

### S5-7 (`P2` / `bug`) — `compute_diff` treats any two `DiffTarget::Image` targets as identical
- **Location**: `crates/little-clip-ops/src/diff.rs:108-114,455-470` (`DiffTarget::content`, `compute_diff`)
- **Root cause / impact**: `DiffTarget::content()` returns `""` for images, so `lhs.content() == rhs.content()` always short-circuits to `is_identical: true`.
- **Fix direction**: Skip the text equality shortcut when either target is `DiffTarget::Image`.

### S5-8 (`P2` / `bug`) — `apply_spatial_mask_cancellable` multiplies strides in `u32` and resamples empty masks
- **Location**: `crates/little-clip-ops/src/creative_fx/masking.rs:81-100`
- **Root cause / impact**: Resamples empty masks into full-res buffers and computes `out_w * out_h * 4` in `u32` before casting to `usize`.
- **Fix direction**: Early-return on `mask_image.is_empty()` and cast to `usize` before `* 4`.

### S5-9 (`P2` / `bug`) — `creative_fx` `NaN`/infinite parameter bypasses and transient allocation pressure
- **Location**: `crates/little-clip-ops/src/creative_fx/structure.rs:34-54,137-140,243-253`, `ntsc.rs:270-314`, `lens_aberration.rs:48`
- **Root cause / impact**: `sigma = INFINITY` or `>= 1e10` overflows `wu = wl + 2` in `compute_box_radii_3`; `apply_structure_cancellable` keeps ~10 image buffers alive simultaneously; `ntsc.rs` and `lens_aberration.rs` allow `NaN`/unclamped parameters.
- **Fix direction**: Bound/validate `sigma.is_finite()`, reuse ping-pong buffers in box blur, and clamp float params in `ntsc`/`lens_aberration`.

### S5-10 (`P2` / `duplication`) — Duplicated `SYNTAX_SET` / `find_syntax` and divergent syntax definitions across `ops` and `render`
- **Location**: `crates/little-clip-ops/src/diff.rs:16-42,274-281`, `crates/little-clip-render/src/syntax.rs:8-32`, `crates/little-clip-render/src/cards/mod.rs:30-44`
- **Root cause / impact**: `ops/src/diff.rs` builds a smaller `SYNTAX_SET` missing `JSON5` and diagram syntaxes, and duplicates `is_image_path` wrappers around `little-clip-core`.
- **Fix direction**: Share one `syntax_set`/`find_syntax` helper and prune duplicate image-type wrappers.

### S5-11 (`P2` / `safety`) — `AudioNormalize` and `AudioTrimSilence` interpolate raw strings into FFmpeg filter chains
- **Location**: `crates/little-clip-ops/src/pipeline/executor.rs:668-713`
- **Root cause / impact**: Formats raw string props (`target_lufs`, `tp`, `threshold_db`) into `AudioFilter::Chain(...)` without finite `f32` validation (unlike `AudioAdjustGain`).
- **Fix direction**: Parse as bounded finite `f32` before building filter expressions.

### S5-12 (`P1` / `bug`) — `little-clip-render` card renderers panic on empty slices, zero signals, or lane mismatches *(Fixed inline in `S5-FIX-2`)*
- **Location**: `crates/little-clip-render/src/cards/{rf_sweep.rs:17-18, logic_capture.rs:43-58, pulse_signals.rs:37-38}` (also `cards/audio.rs:270` unchecked `+`)
- **Root cause / impact**: Indexed `sweep.points[0]`, divided by `signals.len() == 0`, and indexed `lanes[index]` using `lanes_previewed.len()`.
- **Fix direction**: Fixed inline in `rf_sweep.rs`, `pulse_signals.rs`, and `logic_capture.rs`; convert `cards/audio.rs:270` to `saturating_add`.

### S5-13 (`P1` / `bug`) — `draw_checkerboard_pattern` hangs on `usize::MAX` rows when `cell_size <= 0.0` *(Fixed inline in `S5-FIX-2`)*
- **Location**: `crates/little-clip-render/src/primitives.rs:55-75`
- **Root cause / impact**: `(h / 0.0).ceil() as usize == usize::MAX` spun indefinitely on zero/negative/NaN `cell_size`.
- **Fix direction**: Fixed inline with `!cell_size.is_finite() || cell_size <= 0.0` guard.

### S5-14 (`P2` / `bug`) — Non-premultiplied glyph blending halo & negative inline math layout scale
- **Location**: `crates/little-clip-render/src/primitives.rs:260-273`, `crates/little-clip-render/src/cards/text.rs:118-130`
- **Root cause / impact**: `draw_text_styled_clipped` forces `alpha = 255` on premultiplied `tiny_skia::Pixmap` producing fringes on non-opaque backgrounds; `cards/text.rs:118` yields negative scale when `occupied > clip_right - x`.
- **Fix direction**: Use Porter-Duff source-over premultiplied blending and clamp `.max(0.0)` in `cards/text.rs`.

### S5-15 (`P2` / `arch`) — `dash_intervals` `NaN` budget bypass, `build.rs` hard panics, and duplicate `third_party/` licenses
- **Location**: `crates/little-clip-render/src/diagram/retained/compare/geometry.rs:48,61`, `build.rs:36-110`, `third_party/` & `diagram.rs:234-315`
- **Root cause / impact**: `dash_intervals` returns `NaN` when `cycle == 0.0` & `polygon_length == 0.0`, bypassing `sum > 262_144.0`; `build.rs` hard-panics if `go`/`python3`/`javac` are missing; `third_party/` has 3 exact-duplicate license file pairs.
- **Fix direction**: Guard `!cycle.is_finite() || cycle <= 0.0` and `!sum.is_finite()`, and deduplicate license files.

### S5-16 (`P1` / `bug`) — `little-clip-scene` unnormalized GLB quaternion panic, `INFINITY` far plane, and partial `OrbitLoop` check
- **Location**: `crates/little-clip-scene/src/glb.rs:125-135` (`S5-FIX-3`), `renderer.rs:81-82`, `orbit.rs:58-65`
- **Root cause / impact**: Raw `.glb` `node.rotation` triggered `glam` normalization asserts (`glb.rs:131` fixed inline); extreme `scene.radius` overflows `distance + scene.radius * 100.0` to `INFINITY`; `OrbitLoop::from_shared_directory` only validates frame 0 dimensions.
- **Fix direction**: `glb.rs:131` normalized inline; also bound/validate `scene.radius` in `OrbitCamera::camera` and verify dimensions for all frames in `from_shared_directory`.

## Section 6: `clip-search`

*(Verified clean areas: zero GUI/egui dependencies; `answer/extraction/sandbox.rs:201` `Command::new` is test-only while production extraction uses `CommandRequest` + seccomp/rlimit/close_range; `service/readers.rs:120` retains admission slots until child exit and `Service::allow_close` waits for queued dispatch/maintenance; `total_cmp` and finiteness checks guard retrieval scores.)*

### S6-1 (`P1` / `bug`) — `Store::apply_restore` invalidates `self.vectors` but leaves `self.lexical` stale
- **Location**: `crates/clip-search/src/store/restore.rs:81-127` (`Store::apply_restore`), `crates/clip-search/src/store/lexical.rs:32-52` (`Store::prepare_lexical_names`), `crates/clip-search/src/store.rs:360-366` (`Store::cache_epoch`)
- **Root cause / impact**: SQLite online backup in `apply_restore` swaps database pages without incrementing `sqlite3_total_changes()` or `PRAGMA data_version` (`restore.rs:117`). `apply_restore` calls `invalidate_vectors()?`, but never clears `self.lexical`. Subsequent `prepare_lexical_names` sees an unchanged `CacheEpoch` and reuses pre-restore `segment_id -> filename` entries in `clip_segment_might_rank` (`retrieval.rs:619`), falsely pruning valid FTS5 matches.
- **Fix direction**: Call `self.lexical.borrow_mut().release();` in `Store::apply_restore` alongside `self.invalidate_vectors()?`, and add a restore test asserting pre-restore lexical hints are discarded.

### S6-2 (`P1` / `bug`) — Per-file `verify_index_file` errors abort the entire root scan and unload the GGUF model
- **Location**: `crates/clip-search/src/service/indexing.rs:483-485,801-804,932-934` (`Worker::index_file`, `publish_file`, `checkpoint_file`), `crates/clip-search/src/service.rs:789-805` (`Worker::advance`)
- **Root cause / impact**: While `check_file_content`/`read_prepared`/segment extractors route failures to `self.file_failure(file, error)`, `verify_index_file` errors propagate via `?` out of `Worker::step` to `Worker::advance`. Any single file changing/disappearing between `List`/`Extract` and `Verify` marks the entire root `'error'`, cancels all reads, drops queued work, triggers backoff, and drops `self.model = None`.
- **Fix direction**: Catch `verify_index_file` errors in `index_file`/`checkpoint_file`/`publish_file` (guarding against recursion when `file.failed` is already set) and route them through `self.file_failure`.

### S6-3 (`P2` / `perf`) — Exceeding `WATCH_LIMIT` (8,192 dirs) or any `watch_directory` failure triggers perpetual full-root rescan storms
- **Location**: `crates/clip-search/src/service/indexing.rs:315-325` (`Worker::read_inventory`), `crates/clip-search/src/monitor.rs:94-115,151-156` (`Monitor::failed`, `Monitor::succeeded`, `Monitor::prepare_watch`)
- **Root cause / impact**: When `watch_directory` fails (watch budget reached or permission denied), `read_inventory` still lists the directory cleanly but calls `self.monitor.failed(id)`, setting `root.full = true` and `due = now + 30s..300s`. `Monitor::succeeded` only resets failures `if !root.full`, leaving `full = true` and re-arming a full-root rescan every 30s indefinitely instead of relying on the 300s `PERIODIC` check.
- **Fix direction**: Do not trigger `monitor.failed(id)` / perpetual `root.full = true` when only watch registration fails while directory listing succeeds; rely on the existing 300s `PERIODIC` reconciliation.

### S6-4 (`P2` / `perf`) — Delta scans treat unchanged subdirectories as `unseen_children` and spawn `Request::Absent` helpers for every one
- **Location**: `crates/clip-search/src/service/indexing.rs:251-260,282-296` (`Worker::observe_inventory`, `apply_inventory`), `crates/clip-search/src/store.rs:635-669` (`Store::unseen_children`)
- **Root cause / impact**: On non-recursive delta scans (`Work::Directory { recursive: false }`), `observe_inventory` skips already-known subdirectories (`continue`) without bumping their `directories.generation` or recording them as seen. `Store::unseen_children` (`generation <> ?2`) returns every unchanged subdirectory under that folder, causing `finish_directory_inventory` to spawn sequential `--internal-file-search-reader` (`Request::Absent`) child processes for all unchanged subdirectories on every edit.
- **Fix direction**: Update `directories.generation` for admitted known subdirectories or track observed immediate subdirs in `InventoryWork` to exclude them from `unseen_children`.

### S6-5 (`P2` / `bug`) — Corrupt `file_checkpoints` rows abort the entire root scan instead of discarding the checkpoint
- **Location**: `crates/clip-search/src/store/publication.rs:143-175` (`Store::resume_file`), `crates/clip-search/src/service/indexing.rs:488-498` (`Worker::index_file`)
- **Root cause / impact**: If saved checkpoint JSON fails to parse, `segments.len() != count`, or `read_segments` errs, `resume_file` returns `Err` without calling `discard_checkpoint`, and `index_file` propagates `?` to abort the whole root scan on every retry. Also `reader::video.rs:107` fails to reject `NaN` timestamps, and `store.rs:773-782` queries `user_version` before `busy_timeout(2s)` is configured.
- **Fix direction**: Call `self.discard_checkpoint` and return `Ok(None)` on malformed checkpoint rows; reject `!timestamp.is_finite()` in `reader/video.rs:107`; set `busy_timeout` before `user_version`.

### S6-6 (`P3` / `safety`) — `reader::run()` installs `RLIMIT_AS`/`RLIMIT_CPU` after stdin JSON parse and omits `RLIMIT_CORE=0` / `NotDumpable`
- **Location**: `crates/clip-search/src/reader.rs:287-325` (`reader::run`, `reader_limits`)
- **Root cause / impact**: Unlike `answer/extraction/sandbox.rs`, `reader::run()` reads/parses up to 16 MiB stdin before applying limits and never sets `RLIMIT_CORE=0` or `DumpableBehavior::NotDumpable`. Also `photo()` (`:802-806`) can pass truncated >256 MiB buffers to image decoding before `verify()`, and `service.rs:1108-1111` drops `self.model = None` on non-embedding search failures.
- **Fix direction**: Install `RLIMIT_CORE=0`, `NotDumpable`, and baseline `RLIMIT_AS` before stdin read; reject `bytes.len() > 256 MiB` before decoding in `photo()`; only drop `self.model` on embedding/unusable-model errors.

## Section 7: `clip-ui` & `clip-workbench`

*(Verified clean areas: `clip-ui` has zero dependencies on `rodio`/`cpal`, native file dialogs, `Command::new`, or host apps; `configure_workbench_style`, `apply_visuals`, and `TabBar` are clean.)*

### S7-1 (`P1` / `perf`) — Unconditional 120 ms idle repaint timer in `WorkbenchApp::ui` and 0 ms spin loop in `RollingAudioStripState::tick`
- **Location**: `crates/clip-workbench/src/workbench/update.rs:91-96` (`WorkbenchApp::ui`), `crates/clip-workbench/src/rolling_audio_strip.rs:471-474` (`RollingAudioStripState::tick`)
- **Root cause / impact**: `WorkbenchApp::ui` unconditionally calls `ctx.request_repaint_after(120ms)` whenever `!mirror_animated`, waking the UI thread ~8.3 Hz while idle across `Palette`/`NodeMachine`/`AutoActions` despite background producers already pushing repaints. During rolling audio playback, `tick()` calls zero-delay `ctx.request_repaint()`, burning CPU/GPU re-tessellating the entire workbench and 1,000-bar waveform mesh at uncapped FPS.
- **Fix direction**: Drop the unconditional 120 ms `else` repaint branch in `update.rs:94-96`, and switch `rolling_audio_strip.rs:473` to `request_repaint_after(Duration::from_millis(33))`.

### S7-2 (`P1` / `perf`) — Synchronous `Path::is_file()` `stat()` calls on UI thread in Palette rendering & preview routing
- **Location**: `crates/clip-workbench/src/workbench/update.rs:230-249` (`WorkbenchApp::ui`), `crates/clip-workbench/src/workbench/viewers.rs:516-522,621-628` (`open_slot_text_preview`, `check_inspector_text_preview`)
- **Root cause / impact**: `update.rs:239-245` runs `p.is_file()` **before** checking `.mid`/`.midi` on every frame for any selected text slot; `viewers.rs:626` runs `path.is_file()` before `is_text_file(path)`. A path pointing at a stalled FUSE/NFS mount freezes the UI thread.
- **Fix direction**: Check cheap extension predicates before calling `is_file()`, and cache file-existence/type classification inside `PaletteDiscovery` on `BackgroundJobs`.

### S7-3 (`P1` / `arch`) — `open_map` bypasses `CommandRequest`, inherits stdio/fds, falls back to `$PATH`, and leaks wait threads
- **Location**: `crates/clip-workbench/src/workbench/viewers.rs:15-23,483-507` (`file_manager_command`, `WorkbenchApp::open_map`)
- **Root cause / impact**: Uses raw `Command::new(binary)` bypassing `CommandRequest` (passes raw `--map-file` path instead of pinned descriptor, inherits fds/stdio, falls back to bare `"clip-file-manager"` on `$PATH`, and spawns a detached wait thread per launch).
- **Fix direction**: Construct via `CommandRequest::new` using `.arg_content_file(&path)` and `.discard_output()`, and drop bare `$PATH` fallback.

### S7-4 (`P1` / `bug`) — Wayland/Niri popup placement resolves IPC twice without caching, risking missed `CenterWindow`
- **Location**: `crates/clip-workbench/src/popup/mod.rs:248-261,284-295,318-331` (`center_when_mapped`, `discover_placement`, `window_builder`)
- **Root cause / impact**: Unlike X11 (`RESOLVED_X11_PLACEMENT: OnceLock`), Wayland calls `discover_size()` twice (up to 250 ms IPC each time). If focus changes or one IPC call times out, `expected_size` mismatches `window_size` and skips `niri_action("CenterWindow", id)`.
- **Fix direction**: Cache Wayland `Placement` in a shared `OnceLock<Placement>` so `center_when_mapped` and `window_builder` share identical dimensions.

### S7-5 (`P2` / `anti-pattern`) — Node canvas modals steal focus every frame, and `estimate_node_height` clips properties/buttons
- **Location**: `crates/clip-workbench/src/canvas/panels.rs:296,464` (`render_catalog_window`, `render_save_window_in_dir`), `crates/clip-workbench/src/canvas/drawing.rs:536-575,649-667`
- **Root cause / impact**: Both modals call `resp.request_focus()` unconditionally every frame (trapping keyboard Tab navigation). Multi-property nodes and script `"Edit Script"` buttons exceed `estimate_node_height` and get clipped by `child_ui.set_clip_rect`.
- **Fix direction**: Gate modal `request_focus()` on a one-shot `focus_pending` flag, and align `estimate_node_height` with actual `CONTROL_HEIGHT` + spacing.

### S7-6 (`P2` / `bug`) — Silent recipe save failure, hidden modal error, and unpruned `script_editors` map
- **Location**: `crates/clip-workbench/src/canvas/panels.rs:105-125,472-475`, `crates/clip-workbench/src/canvas/workspace.rs:23-30,319-328`
- **Root cause / impact**: `save_recipe` / `sync_recipe_script_headers` errors in `render_toolbar` are silently discarded; `save_script_drafts()` failure writes `status_message` behind the active modal; deleted/cleared nodes leave stale `ScriptEditor` entries in `self.script_editors`.
- **Fix direction**: Report save/sync errors in toolbar status / inside save modal, and remove deleted/cleared node IDs from `script_editors`.

### S7-7 (`P2` / `bug`) — `script_editor.rs` bare relative `parent()` fails `ENOENT`, leaks scaffold files on error, and calls `AppConfig::load()` on UI thread
- **Location**: `crates/clip-workbench/src/script_editor.rs:36-38,190-208,356` (`write_script_file`, `ScriptEditor::open_external_with`, `apply_command`)
- **Root cause / impact**: `path.parent().unwrap_or(Path::new("."))` returns `Some("")` for bare filenames like `"foo.py"`, failing `pin_content_directory("")`; failed scaffold write leaves orphan files on disk; external editor launch synchronously reloads `config.toml` on the UI thread and drops `Child` without reaping.
- **Fix direction**: Filter `!p.as_os_str().is_empty()` in `write_script_file`, remove scaffold file on error, and pass cached `config` into `apply_command`.

### S7-8 (`P2` / `perf`) — UI-thread `AppConfig::load()` in `RollingAudioStripState::unloaded()` and `fs::metadata` in `ImageSessionKey::file`
- **Location**: `crates/clip-workbench/src/rolling_audio_strip.rs:106-125`, `crates/clip-workbench/src/lib.rs:336-350,577-582`
- **Root cause / impact**: `RollingAudioStripState::unloaded()` re-reads `config.toml` on UI/test threads instead of using `WorkbenchApp::new`'s config; `ImageSessionKey::file` stats on the UI thread before dispatching `ImageLoadJob`.
- **Fix direction**: Pass `config.audio.dadaspec` into `RollingAudioStripState::new`; resolve `ImageSessionKey` from the opened file handle on the background worker.

### S7-9 (`P3` / `dead-code`) — Unused widget helpers in `clip-ui::ui_ext` (including non-compact `compact_toolbar_button_icon`)
- **Location**: `crates/clip-ui/src/ui_ext.rs:713-726,825-843,895-1063,1242-1265` (`themed_button_rich`, `compact_toolbar_button`, `compact_toolbar_button_icon`, `UiThemedExt`, `StatusToast::render_pill`)
- **Root cause / impact**: Zero production callers across the workspace; `compact_toolbar_button_icon` delegates to `secondary_button_icon` (`36.0`) without `.compact()`. (Also `clip-workbench` `screen_mirror.rs:118` and `rolling_audio_strip.rs:684` lack `.max(1.0)` on `rect.width()` division.)
- **Fix direction**: Delete unused widget helpers (or add `.compact()` if kept) and guard `rect.width().max(1.0)`.

## Section 8: `clip-studios` — Image & Audio

### S8-1 (`P1` / `bug`) — Out-of-bounds panic & zero `sample_rate`/NaN division in `render_waveform_canvas` and `render_waveform_image`
- **Location**: `crates/clip-studios/src/audio_preview/tools/inspect/waveform.rs:881-887,926-971,1068-1070`, `crates/clip-studios/src/audio_preview/tools/export_image.rs:444-510`
- **Root cause / impact**: When `total_frames == 0` or `sample_rate == 0`, `px_per_frame >= 3.0` enters stem mode with an inclusive loop `for f in start_frame..=end_frame.min(total_frames.saturating_sub(1))`. On empty audio (`0..=0`), `samples[f]` panics OOB; when `sample_rate == 0`, `f as f32 / sample_rate` yields `NaN`/`INFINITY`; sample amplitudes also lack finiteness clamping before `Mesh` construction.
- **Fix direction**: Early-return on `total_frames == 0 || sample_rate == 0 || samples.is_empty()`, use exclusive ranges `..end_frame.min(samples.len())`, and sanitize non-finite amplitudes.

### S8-2 (`P1` / `bug`) — Image Studio fails to cancel window close while writes are pending & closes over failed writes
- **Location**: `crates/clip-studios/src/image_preview/studio.rs:210-224,246-248,297-302`, `crates/clip-studios/src/image_preview/save.rs:620-631,833-844`
- **Root cause / impact**: Unlike `AudioPreviewState` and `PdfEditorState`, `ImagePreviewState::render_ui` only emits `ViewportCommand::CancelClose` for `text_copy_job`, ignoring `save_job` and `copy_job`. Furthermore, pressing `Escape` during a write sets `pending_image_close = true` in `clip-workbench`, immediately closing the viewer upon completion even when the save failed and before the error toast is seen.
- **Fix direction**: Emit `CancelClose` + `request_repaint_after(50ms)` whenever `self.file_write_pending()` is true, and disable `Close (Esc)` setting `*close = true` during pending writes.

### S8-3 (`P1` / `bug`) — Embedded stem editor writes bypass outer `AudioPreviewState::file_write_pending` and polling
- **Location**: `crates/clip-studios/src/audio_preview/mod.rs:1155-1157`, `crates/clip-studios/src/audio_preview/tools/stem_separation.rs:416-422,644-650`
- **Root cause / impact**: Separated stem strips embed full `AudioPreviewState`s with Save/Copy, but outer `file_write_pending()` ignores `self.stem_separation.stems`, allowing close/back-to-folder to drop in-flight stem writes; `tick_stem_separation` also omits `poll_save_job`/`poll_slice_copy_job`/etc. and stops ticking on tab switch.
- **Fix direction**: Include `stem_separation.stems` in `file_write_pending()` and poll all write/edit/handoff jobs whenever stems are active regardless of active tab.

### S8-4 (`P1` / `arch`) — `image_preview/save.rs` uses `std::fs::create_dir_all` / unpinned `source.write`, and `render_save_dialog` runs `p.exists()` on UI thread with broken Save As overwrite UX
- **Location**: `crates/clip-studios/src/image_preview/save.rs:435-481`, `crates/clip-studios/src/image_preview/studio.rs:928-969`
- **Root cause / impact**: `write_save` runs `std::fs::create_dir_all(parent)` bypassing `kernel_interface::create_content_directory` and calls unpinned `source.write` instead of `source.write_in`; `render_save_dialog` calls `p.exists()` on the UI thread and prompts *"Replace?"* for different-path file-backed Save As destinations that `FileSource::write_in` always rejects with *"Choose an unused filename"*.
- **Fix direction**: Create/pin parent via `create_content_directory`, pass `&directory` to `source.write_in`, and treat different-path file-backed Save As as unused-destination-only without blocking UI `stat()`.

### S8-5 (`P1` / `safety`) — Image & stem AI subprocesses bypass `CommandRequest`, risk pipe deadlock, unbounded output OOM, and PID-reuse kill race
- **Location**: `crates/clip-studios/src/image_preview/tools/{background_removal.rs:23-232,696-707,951-971, creative_fx/masks.rs:206-226,306-326, ocr.rs:793-940}`, `crates/clip-studios/src/audio_preview/tools/stem_separation/worker.rs:42-57,96-112`
- **Root cause / impact**: Bypass `CommandRequest` (`die_with_parent`, `own_process_group`, output caps) leaving orphan Python ML processes on SIGKILL and risking unbounded stdout/stderr OOM; `run_image_tool_subprocess` writes PNG to `stdin` before draining stdout/stderr (64 KiB pipe deadlock risk); `wait()` reaps PIDs *before* clearing `child_pid` (PID-reuse kill race); `creative_fx/masks.rs` falls through to spawning Python even after cancel.
- **Fix direction**: Route through `CommandRequest` (`own_process_group().die_with_parent()`, bounded output, concurrent stdin/stdout/stderr handling), clear/guard `child_pid` before reap under mutex, and check `cancel` before spawning in `creative_fx/masks.rs`.

### S8-6 (`P2` / `arch`) — Direct `Command::new` leaks zombie `xdg-open`/`zenity` children & deletes `stem-editor-*` directory prematurely
- **Location**: `crates/clip-studios/src/audio_preview/export.rs:482-515,1216-1222`, `crates/clip-studios/src/audio_preview/tools/stem_separation/editor.rs:40-87`
- **Root cause / impact**: `run_audio_save` drops `Command::new("xdg-open").spawn()` leaving `<defunct>` zombies on every save; `start_browse_directory` spawns detached `zenity` uncancelled on `Drop`; `spawn_stem_editor` creates `stem-editor-*` inside `StemFiles._temporary`, so dropping `StemFiles` deletes files exported for external editing.
- **Fix direction**: Reap `xdg-open` / run `zenity` via cancellable `CommandRequest` killed on `Drop`, and stage `stem-editor-*` as a sibling of `stem-job-*` instead of inside `_temporary`.

### S8-7 (`P2` / `perf`) — Zero-delay `request_repaint()` spin loops and synchronous UI-thread STFT / HF resampling
- **Location**: `image_preview/tools/{background_removal.rs:1024, depth_map.rs:427, ocr.rs:376,785, palette.rs:245, barcode.rs:238, resize/studio.rs:19}`, `audio_preview/tools/{stem_separation.rs:231, digital_decode.rs:230, spectrogram_view.rs:180-193, hf_analysis.rs:188-211}`
- **Root cause / impact**: 8 active-worker polling sites spin `ctx.request_repaint()` unconditionally at max FPS; `ViewportSpectrogramCache` computes STFT on UI thread during pan/zoom; `play_hf_audio_at` resamples/high-passes full buffers on UI thread; `ocr_command` runs `Path::exists()` on UI thread.
- **Fix direction**: Switch poll repaints to `request_repaint_after(Duration::from_millis(33..50))` and move STFT / HF resampling / `ocr_command` probing onto `BackgroundJobs`.

### S8-8 (`P2` / `bug`) — `audio_preview` zero-`sample_rate` / NaN hazards (`t_to_x`, `play_hf_audio_at`, `paint_channel_row`) and expired HF toast *(Partially fixed inline in `S8-FIX-1`)*
- **Location**: `waveform.rs:131-133`, `hf_analysis.rs:174-233`, `channel_tools/canvas.rs:137-154`
- **Root cause / impact**: `t_to_x` divides by `view_duration_sec == 0.0`; `play_hf_audio_at` passed `sr` into `BiquadHighPass` before `.max(1)` and hardcoded `0.0` toast timestamp (`t_to_x`, `sr.max(1)`, and `feedback_time()` fixed inline in `S8-FIX-1`); `paint_channel_row` passes unguarded sample values into `Pos2`.
- **Fix direction**: Filter non-finite values in `paint_channel_row` before constructing `Pos2`.

### S8-9 (`P3` / `bug`) — `poll_save_job` updates `self.path` while leaving `self.title` and `self.mime` stale after mid-save edits
- **Location**: `crates/clip-studios/src/image_preview/save.rs:758-786` (`ImagePreviewState::poll_save_job`)
- **Root cause / impact**: When edits occurred during save, lines 761-763 update `self.path` to the saved path while lines 771-779 skip updating `self.title` and `self.mime`.
- **Fix direction**: Update `self.title` and `self.mime` whenever `self.path` is updated.

### S8-10 (`P3` / `anti-pattern`) — Monolithic `render_ui` (CCN=145) and `render_waveform_canvas` (CCN=205)
- **Location**: `crates/clip-studios/src/image_preview/studio.rs:201-589`, `crates/clip-studios/src/audio_preview/tools/inspect/waveform.rs:78-1514`
- **Root cause / impact**: Mix texture uploads, keyboard shortcuts, drag state machines, audio loops, and painting across 400–1,400 line functions.
- **Fix direction**: Decompose into input handlers, texture sync, and layered track painters sharing coordinate transforms.

## Section 9: `clip-studios` — Text, PDF, MIDI, Diff, Spreadsheet, 3D, Diagrams, Shell & Workers

*(Verified clean areas: `midi_view` `Arc<[u8]>` sharing, seek decoding, export survival & `/proc/self/fd` cleanup; `pdf_view` `hard_link` non-overwrite & cache bounds; `onnx_runtime` zero `unsafe` & CPU fallback; `worker_cli` early dispatch.)*

### S9-1 (`P1` / `bug`) — `BinaryDiffViewState::handle_global_shortcuts` clears search without consuming `Escape` *(Fixed inline in `S9-FIX-1`)*
- **Location**: `crates/clip-studios/src/binary_diff_view/mod.rs:338-347`
- **Root cause / impact**: Used `key_pressed(Key::Escape)` instead of `consume_key`, letting hosts immediately close the viewer on the same frame.
- **Fix direction**: Fixed inline with `consume_key`.

### S9-2 (`P1` / `arch`) — `decode_in_child` and `scan_in_child` bypass `CommandRequest` and `decode_in_child` has no timeout
- **Location**: `crates/clip-studios/src/conversion_decode_worker.rs:113-142` (`decode_in_child`), `crates/clip-studios/src/barcode_worker.rs:144-152` (`scan_in_child`)
- **Root cause / impact**: Spawn raw `Command::new` omitting `PR_SET_PDEATHSIG` (`die_with_parent`) and `rlimit` bounds; `decode_in_child` also polls `try_wait()` forever without a timeout on hung decoders.
- **Fix direction**: Use `CommandRequest` (`.own_process_group().die_with_parent()` + resource limits) and add a `DECODE_TIMEOUT` in `decode_in_child`.

### S9-3 (`P2` / `bug`) — `run_png_optimizer` and `Editor::save` fail `ENOENT` on bare relative filenames *(Fixed inline in `S9-FIX-1`)*
- **Location**: `crates/clip-studios/src/conversion_decode_worker.rs:72-75`, `crates/clip-studios/src/text_editor.rs:695-698`
- **Root cause / impact**: `path.parent().unwrap_or(Path::new("."))` passed `Some("")` to `pin_content_directory` when saving a bare relative filename.
- **Fix direction**: Fixed inline by filtering `!p.as_os_str().is_empty()`.

### S9-4 (`P2` / `bug`) — Zero-dimension guards in `PdfEditorState::render_page_thumbnails` (`S9-FIX-1`) and `diagram_preview::Preview`
- **Location**: `crates/clip-studios/src/pdf_view/studio.rs:237-240`, `crates/clip-studios/src/diagram_preview.rs:230-234,401-403,417`
- **Root cause / impact**: `width == 0` in `render_page_thumbnails` yielded `aspect = 0.0` and `NaN` (`pdf_view/studio.rs` fixed inline); `diagram_preview` divides by `size.x`/`size.y` without checking `> 0.0`.
- **Fix direction**: Guard `size.x > 0.0 && size.y > 0.0` in `diagram_preview.rs`.

### S9-5 (`P2` / `bug`) — `SplatViewerState::relocate_file` is overwritten when an in-flight `.glb` mesh load completes
- **Location**: `crates/clip-studios/src/splat_view.rs:80-90,108-113,164-169`
- **Root cause / impact**: `poll` initializes `Model3dViewerState` with the pre-rename `path` captured by the async job instead of `SplatViewerState`'s updated path, overwriting title and Blender escape-hatch path.
- **Fix direction**: Store `path: PathBuf` on `SplatViewerState`, update it on `relocate_file`, and use `self.path.clone()` in `poll`.

### S9-6 (`P2` / `arch`) — External launchers drop `Child` without reaping (zombies) and inherit parent stdio
- **Location**: `crates/clip-studios/src/shell/escape_hatch.rs:80-113`, `diff_view/handoff.rs:10-16`, `binary_diff_view/handoff.rs:157-164`
- **Root cause / impact**: `Command::new(...).spawn()` drops `Child` immediately without `Stdio::null()` or reaping, accumulating `<defunct>` zombies and sharing terminal stdio.
- **Fix direction**: Centralize detached external launch with `Stdio::null()` and a background reaper wait.

### S9-7 (`P2` / `bug`) — Early `return` on `Escape` in `SpreadsheetViewerState` and `MidiViewerState` flashed a blank frame *(Fixed inline in `S9-FIX-1`)*
- **Location**: `crates/clip-studios/src/spreadsheet_view/studio.rs:13-21`, `crates/clip-studios/src/midi_view/studio.rs:35-49`
- **Root cause / impact**: Returning early when `Escape` cleared search or hit `export_pending()` (`*close = false`) skipped painting UI for one frame.
- **Fix direction**: Fixed inline so `return` only executes when `*close` is true.

### S9-8 (`P3` / `bug`) — Unchecked `min_key + 1` (`S9-FIX-1`) and `page_num - 1` arithmetic
- **Location**: `crates/clip-studios/src/midi_view/studio.rs:396`, `crates/clip-studios/src/pdf_view/page_cache.rs:90,106,131,142`
- **Root cause / impact**: `min_key + 1` (`u8`) overflowed on `255` (fixed inline); `pdf_view/page_cache.rs` still uses `page_num - 1` in 4 places (risking underflow on `0`, unlike `checked_sub(1)` elsewhere in `page_cache.rs`).
- **Fix direction**: Convert remaining `page_num - 1` in `pdf_view/page_cache.rs` to `checked_sub(1)` / `.get(...)`.

### S9-9 (`P3` / `bug`) — `TextPreviewState` allows `Ctrl+F` in `RenderedMarkdown` mode where match highlights/scroll are ignored
- **Location**: `crates/clip-studios/src/text_preview/studio.rs:172-177,190-192`
- **Root cause / impact**: Opening Find in `RenderedMarkdown` stays in rendered view where `scroll_to_line` and `SearchMatchSpool` have no effect.
- **Fix direction**: Switch `view_mode` to `TextViewMode::Raw` when activating Find in `RenderedMarkdown` mode (like `SubtitleTimeline`).

### S9-10 (`P3` / `arch`) — `pdf_view/document_tools.rs` derives `pdf_document.py` via `ocr_command()` instead of resolving directly
- **Location**: `crates/clip-studios/src/pdf_view/document_tools.rs:78-79` (`run_pdf_tool`)
- **Root cause / impact**: Calls `ocr_command()` and swaps filename to `pdf_document.py` instead of calling `resolve_bundled_script("pdf_document.py")`.
- **Fix direction**: Call `little_clip_core::process::resolve_bundled_script("pdf_document.py")` directly.

## Section 10: `clip-file-manager` — Core App, UI Chrome, Viewers, Transfers, Native Drag, Mounts, Shelf & Search UI

*(Verified clean areas: `app.rs` `unsafe` GL runtime teardown checks GL pointer identity and destroys idempotently; `viewers/video.rs` `Drop` exits fullscreen; `previews::music` resizes without refresh loop; `worker_cli` runs before ordinary CLI parsing.)*

### S10-1 (`P1` / `bug`) — Incoming Wayland drop never clears `State::incoming`, permanently locking `WaylandDrag::busy()` and blocking window close
- **Location**: `crates/clip-file-manager/src/file_manager/native_drag/wayland/protocol.rs:111-133,154-202`, `wayland/mod.rs:268-273`, `app.rs:735-741`
- **Root cause / impact**: `Event::Drop` calls `state.read_drop()`, which returns early on unsupported offers (`:165-170`) or sets `incoming.dropped = true` (`:177`) without `.take()`ing `self.incoming`. `Event::Leave` skips cleanup when `incoming.dropped` is true and compositors omit `Leave` after `Drop`. Because `WaylandDrag::busy()` returns `self.state.incoming.is_some()`, any single Wayland drop leaves `busy() == true` forever—spinning 50 ms polling and causing `request_app_close` to refuse closing indefinitely (`"Wait for the file operation to finish before closing."`). `Event::Enter` also overwrites prior `state.incoming` without destroying its offer.
- **Fix direction**: Consume `self.incoming.take()` at the top of `State::read_drop()`, destroy rejected offers before early return, and destroy any stale `state.incoming` offer in `Event::Enter` before replacing it.

### S10-2 (`P1` / `arch`) — `edits::rename_file` validates post-rename identity by re-resolving full pathname instead of retained directory handle
- **Location**: `crates/clip-file-manager/src/file_manager/edits.rs:484-493` (`rename_file`)
- **Root cause / impact**: Validates the renamed target via `FileSource::capture(&destination)` (`:487`) instead of opening/checking through `&directory`, violating the `AGENTS.md` pinned-directory invariant against ancestor rename races.
- **Fix direction**: Capture/verify the renamed entry through `&directory` (`/proc/self/fd/{}/<file_name>` / directory-relative lookup).

### S10-3 (`P1` / `arch`) — `external.rs` spawns external opener via raw `Command::new`, bypassing `CommandRequest` and `--` separator
- **Location**: `crates/clip-file-manager/src/file_manager/external.rs:34-46` (`Request::run`)
- **Root cause / impact**: Calls `Command::new(program).arg(&self.path)` inheriting parent stdout/stderr, omitting `--` before `&self.path`, and leaving a pathname TOCTOU window between `validate` and `xdg-open`.
- **Fix direction**: Migrate to `CommandRequest` with null stdio, `--` before the path (preserving intentional detach for GUI apps).

### S10-4 (`P1` / `bug`) — Conflict dialog `Transfers::apply_all` never resets between transfer batches (silent overwrite hazard)
- **Location**: `crates/clip-file-manager/src/file_manager/transfers/ui.rs:205,234`, `transfers.rs:171,219-232,383-384`
- **Root cause / impact**: `"Apply Replace or Skip to remaining conflicts in this batch"` (`self.apply_all`) is never cleared in `finish_transfer`, `cancel_waiting`, or batch startup. A later unrelated transfer batch inherits `apply_all == true`, causing a single `Replace` click to silently overwrite all subsequent conflicts in the new batch.
- **Fix direction**: Reset `self.transfers.apply_all = false;` on batch start, `finish_transfer`, and `cancel_waiting`.

### S10-5 (`P2` / `arch`) — X11 native drop handler drains `raw_input.dropped_files` while a studio/viewer is visible
- **Location**: `crates/clip-file-manager/src/file_manager/app.rs:847-850,922-932`, `native_drag/x11.rs:155-177`
- **Root cause / impact**: `app.rs` clears `browser.drop_targets` during `ui()`, *after* `raw_input_hook` has already allowed `X11Drag::raw_input` to drain `input.dropped_files` into browser transfers—violating *"disable browser drop targets while a studio is visible"*.
- **Fix direction**: Pass `!self.viewers.active()` into `native.raw_input(...)` so browser drop capture is suppressed while a viewer is visible.

### S10-6 (`P2` / `bug`) — `CLIPBOARD_TEXT_FOCUS_SHORTCUTS` stays stale in `ctx.data` when entering a viewer/studio
- **Location**: `crates/clip-file-manager/src/file_manager/app.rs:922-929`, `ui.rs:112-133`
- **Root cause / impact**: `app.rs` clears `CLIPBOARD_SHORTCUTS_AS_KEYS` to `false` when `self.viewers.active()` is true, but leaves `CLIPBOARD_TEXT_FOCUS_SHORTCUTS` (`[Ctrl+F]`) populated in `ctx.data`, leaking browser shortcuts if any active studio enables `CLIPBOARD_SHORTCUTS_AS_KEYS`.
- **Fix direction**: Clear/reset `CLIPBOARD_TEXT_FOCUS_SHORTCUTS` alongside `CLIPBOARD_SHORTCUTS_AS_KEYS = false` in `app.rs:924-929`.

### S10-7 (`P2` / `perf`) — Search `index_ui` continuously repaints at 10 Hz when any root is settled `"offline"` or `"partial"`
- **Location**: `crates/clip-file-manager/src/file_manager/search/ui.rs:366-369` (`FileManager::index_ui`)
- **Root cause / impact**: Schedules `request_repaint_after(100ms)` whenever `root.state != "ready"`, firing continuously for idle `"offline"` or `"partial"` roots rather than only active `"checking"` / `"building"` states.
- **Fix direction**: Restrict the check to `matches!(root.state.as_str(), "checking" | "building")` (plus `self.search.pending`).

### S10-8 (`P2` / `bug`) — `apply_list_actions` unconditionally overwrites `self.external_file`, dropping clicks on multi-pass frames
- **Location**: `crates/clip-file-manager/src/file_manager/ui.rs:888` (`FileManager::apply_list_actions`)
- **Root cause / impact**: Assigns `self.external_file = actions.external;` unconditionally, so a second egui layout pass within the same frame wipes `Some(path)` back to `None`.
- **Fix direction**: Guard with `if let Some(path) = actions.external { self.external_file = Some(path); }`.

### S10-9 (`P2` / `safety`) — `fuse_binwalk::mount_fuse_binwalk` bypasses `kernel_interface` content validation and passes raw CLI path without `--`
- **Location**: `crates/clip-file-manager/src/file_manager/fuse_binwalk.rs:222-256`, `crates/clip-file-manager/src/worker_cli.rs:13-35`
- **Root cause / impact**: Uses `!binary_path.is_file()` (following symlinks, missing pseudo-fs/device-node rejection) and raw `create_dir_all`, then passes unguarded CLI paths without `--` to `--internal-fuse-binwalk-daemon`.
- **Fix direction**: Validate via `kernel_interface::require_content` / inherited descriptor via `CommandRequest` and add `--` delimiter handling in `worker_cli.rs`.

## Section 11: `clip-file-manager` — System Interface Inspection

*(Verified clean areas: `system_route.rs`, `collector.rs`, `kernel_state.rs`, `iio.rs`, `precision_clock.rs`, `pins.rs`, `clock_watchdog.rs`, `directories.rs`, `boot_firmware.rs`, `peripheral_bus/`, `btrfs.rs`, `power_controls.rs`, `device_controls.rs`, `vfio.rs`, `pseudo.rs`, `events.rs`, `cgroups/`, `numa/`, `identity.rs`: passive-only exclusions, dangerous getter exclusions, `nsfs` wrapper timestamp truncation, `cgroup` ns identity, udev epoch/`WouldBlock`/`EINTR`/backoff semantics, and NUMA online-node column validation all comply with `AGENTS.md`.)*

### S11-1 (`P1` / `arch`) — Familiar-name and `/cache/` substring rules in `attributes.rs` (`CPU_ROOT`, `CACHE`) plus `Context::from_parts(..., Some("cpu"))` bypass root-identity checks
- **Location**: `crates/clip-file-manager/src/file_manager/system/attributes.rs:207-270,443-467` (`Context::from_parts`, `specialized_specs`), `system/cpu/mod.rs:108,364`
- **Root cause / impact**: `specialized_specs` matches `CPU_ROOT` if `context.leaf == "cpu"` without verifying `/sys/devices/system/cpu` identity via `same_object`, and matches `CACHE` via `context.path.contains("/cache/")` substring matching. `cpu/mod.rs` also constructs `Context::from_parts(..., Some("cpu"))` setting `direct: true` unconditionally without validating subsystem/relative position.
- **Fix direction**: Require `boot_firmware::same_object(..., "/sys/devices/system/cpu")` for `CPU_ROOT` (drop `context.leaf == "cpu" ||`), replace substring matching on `"/cache/"` with structural `relative` checks, and use validated `Context::discover(...)` in `cpu/mod.rs`.

### S11-2 (`P1` / `concurrency`) — `Association::verify` drops caller cancellation tokens and triggers 2x–3x redundant subprocesses under a 2 s `RESPONSE_DEADLINE`
- **Location**: `crates/clip-file-manager/src/file_manager/system/storage/loops.rs:25-34`, `system/mod.rs:120-142`, `system/inspector.rs:50-65,98-137`
- **Root cause / impact**: `Association::verify` constructs a fresh dummy `AtomicBool::new(false)`, holding a `BackgroundJobs` worker and `Budget::Passive` (`limit = 2`) slot until the 1.75 s helper timeout even after caller cancellation. `Inspector::request_relation` also calls `relation.verify()` twice around `collect_for` (and `BrowserTarget::read_directory` calls `verify()` twice around `filesystem::read_directory`).
- **Fix direction**: Thread `token: &AtomicBool` through `Relation::verify`, `Association::verify`, and `BrowserTarget` (`browse`/`read_directory`), and avoid redundant helper spawns when `&self.object` was already verified in the same hop.

### S11-3 (`P1` / `safety`) — `/proc/self/exe` semantic helpers lack resource limits/env clear, and `worker::wait_in` can strand a child slot on `try_wait()` error
- **Location**: `crates/clip-file-manager/src/file_manager/system/worker.rs:160-196,216-261`, `console.rs:316-323`, `processes/mod.rs:185-193`
- **Root cause / impact**: Internal semantic helpers (`--internal-system-*`) use raw `Command::new("/proc/self/exe")` with `guard_parent` only (no `env_clear()`, no `RLIMIT_AS`/`CPU`/`FSIZE` despite parsing untrusted sysfs/procfs/EDID/HID/DMI bytes). In `worker.rs:241`, `try_wait()?` propagates `Err` before marking `entry.retired = true` or killing/reaping `entry.child`, permanently consuming a `Budget::Passive` (2) / `Budget::Optional` (1) admission slot.
- **Fix direction**: Enforce `env_clear` + `setrlimit` on `--internal-system-*` children, and mark `retired = true` + kill/reap on `try_wait()` `Err` in `wait_in`.

### S11-4 (`P2` / `bug`) — `cache::compose` omits `kernel_identity` and `kernel_context` from cache-hit `Document`s
- **Location**: `crates/clip-file-manager/src/file_manager/system/cache.rs:63-120` (`compose`), `system/mod.rs:176-182` (`Document::observation_context`)
- **Root cause / impact**: `cache::compose` copies `facts`/`relations`/snapshots from `observation` onto `worker::interface(path)` but omits `kernel_identity` and `kernel_context`, causing `composed.observation_context()` to return `None` whenever `"Kernel object"` is present on a cache hit.
- **Fix direction**: Copy `kernel_identity` and `kernel_context` inside `cache::compose`.

### S11-5 (`P3` / `bug`) — `Inspector::browse` wipes console screen before handoff succeeds; Back button keeps stale backoff
- **Location**: `crates/clip-file-manager/src/file_manager/system/inspector.rs:124-127,236-249`
- **Root cause / impact**: `browse` clears `self.console` before `BrowserTarget::new` succeeds; popping `Back in inspector` leaves `self.next_delay` at up to 30 s error backoff from the popped page.
- **Fix direction**: Clear `self.console` only upon switching documents/success, and reset `self.next_delay` when popping history.

## Section 12: `clip-file-manager` — Constellation, Geography & Downloader

### S12-1 (`P1` / `bug`) — Unchecked tile lookup in perspective terrain rendering can panic after cache eviction
- **Location**: `crates/clip-file-manager/src/file_manager/geography/gpu.rs:568-575` (`Renderer::paint_surface`)
- **Root cause / impact**: `prepare_surface` (`:153-180`) snapshots `frame.terrain` before `PaintCallback`s execute, while `upload_tiles` (`:525-548`) runs `self.evict(...)` (`:626-642`) whenever `GPU_BUDGET` is saturated. Line 574 directly indexes `&self.tiles[&(frame.surface_source().0, patch.source)]` (unlike non-perspective `:598` which uses `.get(...)`), panicking if an active tile was evicted.
- **Fix direction**: Use `self.tiles.get(...)` with `continue` at line 574 and exclude current-frame sources from eviction.

### S12-2 (`P1` / `safety`) — Missing GL state cleanup on error returns and after `paint_figures` in `paint_space`
- **Location**: `crates/clip-file-manager/src/file_manager/geography/gpu.rs:239-259,355-383` (`paint_space`, `Renderer::paint`)
- **Root cause / impact**: In `Renderer::paint`, early `Err` returns skip `disable(DEPTH_TEST)`, `bind_vertex_array(None)`, `active_texture(TEXTURE0)`, and `depth_mask(true)` before returning to `egui_glow`. In `paint_space`, `paint_figures` (`figures.rs:45,54`) binds its program and VAO and never unbinds them before exiting.
- **Fix direction**: Wrap `Renderer::paint` rendering in a cleanup guard/inner fn ensuring GL state reset even on `Err`, and unbind VAO/program after `paint_figures`.

### S12-3 (`P1` / `bug`) — `HeightAtlas::bind` can infinite-loop at `>= 512` patches or spin hiding vectors at `> 96` visible DEMs
- **Location**: `crates/clip-file-manager/src/file_manager/geography/gpu/terrain.rs:388-395,426`, `gpu.rs:1185-1187` (`HeightAtlas::bind`, `Renderer::paint_vectors`)
- **Root cause / impact**: `HeightAtlas::bind` probes a fixed `TABLE_SIZE = 512` hash table via unbounded `while entries[slot][0] != 0` (hangs main thread if `patches.len() >= 512`). Also `HeightAtlas::bind` returns `self.pages.len() < visible.len()` where `pages.len() <= PAGE_COUNT (96)`: if `visible.len() > 96`, `paint_vectors` aborts vector rendering and requests immediate repaint every frame indefinitely.
- **Fix direction**: Bound probing to `TABLE_SIZE` steps (returning `Err`), and track actual current-frame uploads instead of `pages.len() < visible.len()` to gate repaints.

### S12-4 (`P2` / `safety`) — `sky::upload` and `VectorBatch::upload` omit `gl.get_error()` checks and leak/dirty state on failure
- **Location**: `crates/clip-file-manager/src/file_manager/geography/gpu/sky.rs:820-861`, `gpu.rs:965-990`
- **Root cause / impact**: Unlike `TextureTile::upload` and `HeightAtlas::initialize`, both omit `gl.get_error()` checks after uploads, leaking GL objects on OOM/size errors and leaving `TEXTURE3`/VAO bound.
- **Fix direction**: Check `gl.get_error()`, delete allocated GL handles on error, and restore `TEXTURE0` / unbind VAO.

### S12-5 (`P1` / `safety`) — `download_with_request` permits non-HTTPS URLs/redirects; `read_url` omits `--proto-redir =https`
- **Location**: `crates/clip-file-manager/src/file_manager/geography_downloader.rs:844-860,951-964` (`read_url`, `download_with_request`)
- **Root cause / impact**: `download_with_request` passes `--location` without `--proto =https` or `--proto-redir =https`, allowing `config.toml` overrides or HTTP 30x redirects to downgrade to `http://` or `file://`. `read_url` passes `--proto =https` without `--proto-redir =https`.
- **Fix direction**: Add `--proto-redir =https` to `read_url`, and enforce HTTPS-only URLs and protocols in `download_with_request` outside unit-test `file://` fixtures.

### S12-6 (`P2` / `bug`) — Non-zipped GEBCO mirror commits unvalidated file before fallback; `viewfinder`/`checked` bypass `max_assets_bytes`
- **Location**: `geography_downloader.rs:462-472,573-591,905-911`, `geography_downloader/viewfinder.rs:343-351`
- **Root cause / impact**: Uncompressed `gebco_terrain.tif` is installed into `assets/gebco/` before `CogDemPyramid::open` validates it, leaving corrupt payloads installed if fallback mirror succeeds. `download_checked_files` and `viewfinder::download` ignore `max_assets_bytes`, and `all_ceiling` computes `installed + limit`.
- **Fix direction**: Validate staged GEBCO payload before `AssetDirectory::install` (or unlink on validation failure) and apply `max_assets_bytes` consistently.

### S12-7 (`P1` / `bug`) — `Viewer::details` panics OOB when `document.features` is empty
- **Location**: `crates/clip-file-manager/src/file_manager/geography.rs:2195` (`Viewer::details`), reachable from `:362-373,1638-1645`
- **Root cause / impact**: Unconditionally indexes `&self.document.features[self.selected]`, panicking when opening empty GeoJSON/GPX files or switching trajectory view to `"Earth"` in `solar_toolbar`. (Also `geography.rs:2515-2517` `live_scene_time` can underflow on leap second `>= 1_000_000_000` ns.)
- **Fix direction**: Use `.get(self.selected)` with an empty fallback and `.saturating_sub(...)` in `live_scene_time`.

### S12-8 (`P2` / `anti-pattern`) — `geography.rs` is a 2,919-LOC monolith mixing UI, SkyState, downloader, elevation plots & tests
- **Location**: `crates/clip-file-manager/src/file_manager/geography.rs:1-2919`
- **Root cause / impact**: Bundles strip preview, viewer, download panel, elevation plots, city label layout, and tests into one file.
- **Fix direction**: Split into submodules (`assets_panel.rs`, `profile.rs`, `labels.rs`, `sky_state.rs`, `strip_preview.rs`) keeping `geography.rs` as a thin facade.

### S12-9 (`P1` / `bug`) — Constellation pad/undo/`N` shortcuts fire behind modals/popups and drain logical key presses early
- **Location**: `crates/clip-file-manager/src/file_manager/constellation/ui.rs:176-189`, `pack_shelf_ui.rs:16-34`
- **Root cause / impact**: `handle_shelf_keyboard_shortcuts` and `Key::N` audition omit `ui.is_enabled() && !Popup::is_any_open(ctx)`, triggering behind dialogs/popups; `pack_shelf_ui.rs:17` drains `take_logical_key_presses(ctx)` before checking `editing_text || browser_open || focus_search`.
- **Fix direction**: Gate both shortcuts behind `ui.is_enabled() && !Popup::is_any_open(ctx)` and move `take_logical_key_presses` after early returns.

### S12-10 (`P1` / `perf`) — `render_sample_hud` spins at 100% CPU when hover worker queue is full or unavailable
- **Location**: `crates/clip-file-manager/src/file_manager/constellation/ui/controls.rs:381-402`
- **Root cause / impact**: When `try_send` fails or `ensure_hover_worker()` returns `None`, `pending_hover_path` is reset to `None` and `request_repaint()` is called unconditionally every frame while hovering, creating an unthrottled spin loop.
- **Fix direction**: Track hover worker spawn failure without retrying every frame, and throttle full-queue retry repaints with `request_repaint_after(Duration::from_millis(32))`.

## Section 13: `clip-file-manager` — Engineering & Signal Views

*(Pending...)*

## Section 14: `clip-file-manager` — Media/Row Strips, Gallery, Music, Multisample, Notebook & Video Playback

*(Pending...)*

## Section 15: `scripts/` Tooling, Build/Sweep & Acceptance Harnesses

*(Pending...)*

## Cross-Cutting Architectural Synthesis & Handoff Priority

*(Pending...)*
