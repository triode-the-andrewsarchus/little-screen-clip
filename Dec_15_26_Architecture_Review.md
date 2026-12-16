# Architectural Review & Agent Handoff — December 15, 2026

- **Repository**: `/home/vcarlson/little-screen-clip`
- **Branch / Base Commit**: `ui-overhaul` @ `87341d69` (branched after `37bbcd1b` `Merge Antigravity-Review into main`)
- **Date**: `2026-12-15`
- **Scope**: Cross-cutting, non-UI architecture across all 15 workspace crates (`~561,453` total first-party Rust LOC; `557,192` `src/` LOC across `1,269` `src/*.rs` files; `1,386` `Cargo.lock` entries across `1,192` unique crates; `~410,686` vendored Rust LOC across `33` `vendor/` directories).

This document captures broad structural, concurrency, memory, IPC, invariant-enforcement, and build-graph issues identified below the UI layer, along with boundaries that are already sound and should be preserved. Per hand-off intent, findings are framed with exact locations, measured evidence, root causes, and architectural direction rather than task checklists.

---

## 1. Executive Summary & What Is Already Working Well

Most `P0`/`P1` functional, bounds, and safety bugs documented in `Nov_30_26_Review.md` were resolved in the `Antigravity-Review` wave (`37bbcd1b`). Underneath the UI layer, however, six structural issues drive recurring crashes, deadlocks, silent feature drift, lifecycle leaks, and heavy rebuild times:

1. **Uncoordinated memory/VRAM budgets across 25+ independent caches** (direct cause of the photo similarity OOM/hard-reboot crash).
2. **Daemon, GPU, and IPC reliability hazards** (AB-BA `RwLock` deadlock and blocking disk I/O in `little-clipd/src/main.rs`, unrecoverable GPU singleton and unvalidated `/tmp` hard-links in `little-clip-scene`, fragmented IPC transport with 4× JSON image byte bloat).
3. **Concurrency sprawl and missing async/lifecycle primitives** (53 `BackgroundJobs` pools totaling ~100+ threads, nested `BackgroundJobs × Rayon` oversubscription, 4 competing UI async patterns causing live `debounced_busy` leaks and dropped cancellation).
4. **God structs and combinatorial viewer enum fan-out** (`ImagePreviewState`, `FileManager`, `ViewerSession` 36-variant switchboard causing live 14-viewer rename drift, flat 52-field `PreviewData`).
5. **Safety invariants enforced in 49 KB of `AGENTS.md` prose instead of Rust types/lints**, paired with `2,153` `Result<_, String>` sites, `91` production `.lock().unwrap()` panic points, and zero workspace lint/CI guardrails.
6. **Crate monoliths and build-graph bloat** (`little-clip-core` compiling 127.8k LOC at `-O3` with `incremental = false` for 10 downstream crates; `clip-file-manager` holding 54.3k+ LOC of headless engines; `little-clip-render` coupling `little-clipd` to Go/JDK/`wgpu`/330k LOC of vendored diagram forks).

### Sound Boundaries & Intentional Complexity (Do Not Churn)

To avoid refactoring theater, preserve these well-isolated designs:

- **License- & sandbox-isolated external helper binaries**:
  - `crates/clip-media-worker` (`3,711` LOC, GPL-2.0-or-later, FFmpeg + GStreamer) paired with `crates/clip-media-protocol` (`537` LOC, versioned zero-runtime-dep contract).
  - `crates/little-clip-nki` (`1,202` LOC, LGPL-3.0, zero workspace deps, strict memory/XML budgets, Bubblewrap sandboxing on host).
- **Hardware & kernel-level worker boundaries**:
  - `crates/little-clip-driver` (`421` LOC, zero workspace deps, clean `DriverError`, `Drop`-based USB interface release).
  - `crates/little-clipd/src/{display_worker.rs, clipboard_route.rs, pipeline.rs, rolling_capture.rs}` and `clipboard_events/` (dedicated USB display thread over `tokio::sync::watch`, identity-scoped clipboard route state machine, `PR_SET_PDEATHSIG` + process-group cleanup).
  - `clip-file-manager/src/file_manager/system/worker.rs` custom `ManagedChild` / `Budget` pool (justified by Linux sysfs/kernel D-state I/O where timed-out children must retain their admission slot until reaped).
- **`crates/clip-search` internal architecture**: Zero `egui`/UI coupling, single-writer `Worker` actor with `IndexOwner` flock + crash-resumable `.search-recovery-pending` journal (`store/recovery.rs`), explicit `512 MiB` vector / `16 MiB` lexical budgets, SQLite `progress_handler` cancellation, and exemplary `answer/extraction/sandbox.rs` (seccomp-BPF + `close_range` + `no_new_privs` + `NotDumpable` + `rlimit`).
- **Consolidated subprocess spawning**: `S0-1` from `Nov_30_26_Review.md` was fixed in `Antigravity-Review`; all production subprocess launches now route through `little_clip_core::process::CommandRequest` (or `launch_handoff` for detached GUI launches).
- **Genuinely distinct domain engines**: Per-format parsers (`little-clip-core/src/{eda, engineering, vcv, geography}`), specialized GPU renderers (`geography/gpu/`, `embroidery/gpu.rs`), domain-specific sysfs attribute registries (`system/`), and intentional library splits (`oneyaml` CST vs `serde-saphyr`, `toml` vs `toml_edit`, `rawzip` vs `zip` for non-UTF-8 Unix names, `remarkable-rm` v6 vs `remarkable_lines` v3/v5, `zbus 5` transitive via `accesskit_unix` vs `zbus 6` in `little-clipd`).

### Status Relative to `Nov_30_26_Review.md`

- **Closed**: `S0-1` (`Command::new` bypasses), `S0-2` top cyclomatic complexity hotspots (`waveform.rs`, Image Studio `render_ui`, `validate_cli`, `syntax.rs`, `basemap.rs`/`geography.rs` splits), unused `mime_guess`, duplicate `third_party/` licenses, and nearly all P0/P1 functional/safety items.
- **Still open or regressed in size**: Direct `../../vendor/*` path dependencies in 4 crate manifests (`little-clip-render`, `little-clip-ops`, `little-clip-core`, `clip-studios`), 37 `.rs` files > `1,500` LOC (with `ui.rs` growing `2,489 -> 2,940`, `little-clipd/src/main.rs` growing `2,559 -> 2,863`, `viewers.rs` growing `2,440 -> 2,699`), incomplete `S13-9` (`read_job.rs` polling consolidation only reached ~6 engineering viewers), plus newly confirmed live wiring bugs noted below.

---

## 2. Memory, VRAM & Caching Architecture (Root Cause of Photo Similarity OOM)

### Inventory: 25+ Uncoordinated Caches

Each subsystem manages its own local budget (or none at all) with zero cross-subsystem coordination or memory-pressure eviction:

| Subsystem / Cache | Location | Storage | Local Budget / Policy |
|---|---|---|---|
| SigLIP 2 Giant Vision ONNX | `crates/clip-file-manager/src/file_manager/gallery/similarity/siglip.rs:35`, `crates/clip-studios/src/onnx_runtime.rs:90,220` | VRAM / RAM | `2.33 GiB` weights + `3.5 GiB` CUDA arena; **unbounded on CPU fallback** |
| SigLIP 2 Giant Text ONNX | `crates/clip-file-manager/src/file_manager/gallery/similarity/siglip.rs:342` (`static TEXT_ENCODER_CACHE`) | VRAM / RAM | Separate multi-GB ONNX session + `3.5 GiB` CUDA arena; **unbounded on CPU fallback** |
| Studio ONNX sessions (FeyNoBG 564 MB, LaMa 209 MB, Depth 99 MB, SAM 44 MB, OCR) | `crates/clip-studios/src/onnx_runtime.rs:85,211` | VRAM / RAM | `3.5 GiB` CUDA arena *per session*; **unbounded on CPU fallback** |
| `clip-search` GGUF runtime | `crates/clip-search/src/runtime.rs` | Child process VRAM / RAM | Separate child process (`keep_model_loaded`), uncoordinated with GUI ML |
| `clip-search` vector & lexical caches | `crates/clip-search/src/store.rs:49-50`, `store/vectors.rs:15` | RAM | `512 MiB` (`WORKING_CACHE_BUDGET`) + `16 MiB` (`LEXICAL_CACHE_BUDGET`) |
| Decoded audio PCM cache | `crates/little-clip-core/src/audio/source.rs:140,158` (`static CACHE`) | RAM | `256 MiB` (`MAX_PCM`, 2 entries); permanent static, never evicted on pressure |
| 3D model cache | `crates/little-clip-core/src/presentation/model3d.rs:38,119` (`static MODEL_CACHE`) | RAM | `128 MiB` / 16 entries; permanent static, never evicted on pressure |
| Scene preview cache | `crates/little-clip-render/src/scene_preview.rs:13,51` | RAM | `128 MiB` / 8 entries |
| `FileManager.gallery_previews` | `crates/clip-file-manager/src/file_manager/previews.rs:1083-1098` | GPU + CPU `Data` | `128 MiB` GPU textures / 512 entries (`ensure_default_budget`); **CPU-side `Data` uncounted** |
| `FileManager.previews`, `music_previews`, `EntryPreviews.rasters`, `Shelf.previews` | `crates/clip-file-manager/src/file_manager/shelf/preview.rs:608-616` | GPU + CPU `Data` | **`max_ready_entries: None, max_ready_bytes: None`** (relies solely on `retain(visible)`) |
| Similarity `hashes` + `feature_models` | `crates/clip-file-manager/src/file_manager/gallery/similarity/canvas.rs:298-299` | RAM | Up to `10,000 × 1536 × 4 B` (`~61 MiB` vectors + paths); **not cleared in `retire()`** |
| Gallery thumbnail disk cache | `crates/little-clip-core/src/gallery_image/thumbnail_cache.rs:10` | Disk | `512 MiB` (`CacheBudget`) |
| Photo feature SQLite cache | `crates/clip-file-manager/src/file_manager/gallery/similarity/cache.rs:24,40` | Disk | `24,000` rows (`~150 MiB`) |
| Duplicated `usvg::fontdb::Database` (×5) | `vcv/render.rs:1258`, `notebook/vector.rs:311`, `diagram.rs:445`, `diagram/fonts.rs:5`, `clip-search/src/reader/svg.rs:9` | RAM | 5 independent permanent `LazyLock` copies |
| Duplicated `syntect::highlighting::ThemeSet` (×3) | `text_preview/mod.rs:51`, `cards/mod.rs:31`, `little-clip-ops/src/diff.rs:17` | RAM | 3 independent permanent `LazyLock` copies |
| Tile / plot / map / raster / minimap / syntax / process / ping caches | `eda/detail.rs`, `geography/tiles.rs`, `geography/solar/assets.rs`, `minecraft.rs`, `video_timeline/mod.rs`, `scene_strip/mod.rs`, `text_preview/mod.rs`, `network_preview.rs`, `system/processes/mod.rs`, `file_preview.rs`, `map_preview.rs` | RAM / GPU | 11+ independent local caps |

### Why Photo Similarity Grid Triggers System OOM / Hard Reboot

The similarity pipeline combines four uncoordinated memory amplifiers at the same time:

1. **Dual concurrent multi-GB ONNX sessions**: `SimilarityCanvas::trigger_search` (`crates/clip-file-manager/src/file_manager/gallery/similarity/canvas.rs:491-500`) kicks off `schedule_hashing()` on `vision_workers()` (`canvas.rs:371`) and `embed_query()` on `text_workers()` (`canvas.rs:377`) concurrently. That loads `SiglipEmbedder` (`2.33 GiB` weights + up to `3.5 GiB` CUDA arena) alongside `SiglipTextEmbedder` (`static TEXT_ENCODER_CACHE` at `siglip.rs:342`, another multi-GB ONNX session + `3.5 GiB` CUDA arena).
2. **Unbounded CPU RAM fallback on CUDA exhaustion**: In `crates/clip-studios/src/onnx_runtime.rs:162-182`, when CUDA initialization or arena allocation fails under VRAM pressure (e.g., compositor + egui textures + `clip-search` GGUF + SigLIP vision), `load_session_with_loader` silently falls back to the **CPU Execution Provider with zero memory cap**, loading multi-GB weights and activation buffers directly into host RAM and tripping the Linux OOM killer.
3. **Concurrent uncoordinated RAM spikes**: `gallery_preview_jobs()` (`shelf/preview.rs:942`) runs 4 concurrent decoders each allowed up to `128 MiB` (`raster_preview_limits()` in `little-clip-core/src/item.rs:163`, up to `512 MiB` transient decode RAM), while `SimilarityCanvas::retire()` (`canvas.rs:413-422`) drops `hash_job` cooperatively (leaving the worker holding its `SiglipEmbedder` until non-cancellable `load_session` or the current micro-batch finishes) and does **not** clear `self.hashes` or `self.entries`. `SimilarityCanvas::start_layout()` (`canvas.rs:1084`) clones the `PathBuf` map on the UI thread, and `snap_to_grid_cancellable` (`gallery/similarity/grid.rs:123-165`) recursively allocates partition vectors.
4. **Unbudgeted `Previews` containers**: `Previews::default()` (`shelf/preview.rs:614-615`) leaves `max_ready_entries` and `max_ready_bytes` as `None`. Only `EntryPreviews::request_gallery` (`previews.rs:1098`) installs a byte cap (`ensure_default_budget(512, 128 MiB)`); `FileManager.previews`, `FileManager.music_previews`, `EntryPreviews.rasters`, and `Shelf.previews` have no byte ceiling beyond `retain(visible)`.

### Architectural Direction

- Introduce a process-wide `MemoryGovernor` / `ModelLease` (coordinated across `clip-file-manager` similarity, `clip-studios` ONNX tools, and `clip-search` model loading) that evicts or serializes heavy ML sessions instead of stacking them, and refuses CPU fallback unless free host RAM exceeds an explicit safety margin.
- Install explicit byte limits on **all** `Previews` instances (counting CPU-side `Data` bytes alongside GPU textures) and wire pressure-eviction hooks into permanent static caches (`audio/source.rs`, `model3d.rs`, `scene_preview.rs`).
- Deduplicate the 5 `usvg::fontdb::Database` and 3 `ThemeSet` singletons into single shared instances.

---

## 3. Daemon, GPU, IPC & Subprocess/Worker Architecture

### A. `crates/little-clipd/src/main.rs` (2,863 LOC Monolith)

While `display_worker.rs`, `clipboard_route.rs`, `pipeline.rs`, and `rolling_capture.rs` are cleanly extracted, `src/main.rs` (`~1,960` prod / `~901` test LOC) mixes 8 responsibilities (CLI worker dispatch, daemon accept loop, Unix socket/peercred framing, 14-field `DaemonContext` + `DisplayLock`, 413-LOC `handle_client` `match`, disk persistence, op/recipe dispatch, async preview schedulers, and clipboard ingest/publish). Specific runtime risks:

- **AB-BA `tokio::sync::RwLock` deadlock**:
  - `DaemonContext::refresh_display` (`main.rs:258-259`) acquires `self.manager.read().await` **then** `self.renderer.read().await`.
  - The animation ticker task (`main.rs:521-522`) acquires `anim_ctx.renderer.read().await` **then** `anim_ctx.manager.read().await`.
  - Because Tokio's `RwLock` is FIFO/write-preferring, any interleaved writer on `renderer` (`ReloadConfig` at `1032`, `set_auto_action` at `223`) and `manager` (`PushText` at `812`, capture at `1547`, `ReloadConfig` at `1016`) deadlocks both tasks. `ReloadConfig` (`1012-1035`) also holds `config.write().await` while sequentially taking four other write locks.
- **Blocking disk I/O on the Tokio async executor (and while holding async write locks)**:
  - `save_last_action` (`main.rs:333-360`) calls synchronous `std::fs::create_dir_all` / `std::fs::write` while holding `ctx.last_action.write().await`.
  - `IpcRequest::ReloadConfig` (`1012-1013`) calls synchronous `AppConfig::load()` while holding `ctx.config.write().await`.
  - `IpcRequest::ListRecipes` (`1000`) calls synchronous `load_all_recipes()` on the async runtime; `schedule_audio_waveform_generation` (`1279-1282`) falls back to synchronous `AppConfig::load()` if `try_read()` fails.
- **No graceful `SIGTERM`/`SIGINT` shutdown**: `run_daemon` (`main.rs:540-560`) loops indefinitely on `listener.accept().await`, skipping clean drops of `display_worker` (`TrofeoDriver::drop` USB release), `capture_worker`, `_ipc_lock`, and Unix socket unlinking.
- **Unbounded tasks, lock panics & shell polling**: Preview schedulers (`1242, 1284, 1302, 1360, 1412`) spawn unbounded `tokio::task::spawn_blocking` tasks without deduplication or cancellation; the accept loop (`552`) has no connection limit; `display_lock.lock().unwrap()` (`149, 183, 239, 252`) panics on poison; `lock_monitor.rs:177-235` runs `qs -c noctalia-shell ipc call state all` forever (backing off to 30 s) even when Noctalia isn't present; and OS clipboard functions lack a trait boundary, forcing `main.rs` tests (`1995-2038`) to self-re-exec with fake `PATH` scripts.

### B. `crates/little-clip-driver` (Minor Hardware Overhead)

`little-clip-driver` is well-isolated overall, with minor avoidable overhead:
- `send_frame` (`device.rs:243`) allocates a fresh `~450 KB` `Vec<u8>` on every frame and every 400 ms keepalive instead of reusing a driver scratch buffer.
- `little-clipd/src/main.rs:461` runs `driver.check_alive()?` before every send, executing two synchronous USB control transfers (`read_serial_number_string_ascii` + `GET_DESCRIPTOR` at `device.rs:197-224`) every 400 ms.
- `DeviceInfo` hardcodes `1920 × 462` (`device.rs:141-142`) and `open_device_with_vid_pid(0416:5408)` assumes one global device.

### C. `crates/little-clip-scene` (Unrecoverable GPU Singleton & `/tmp` Security Bypass)

1. **Permanent `OnceLock` GPU context (`crates/little-clip-scene/src/renderer.rs:16-23`)**: `static GPU: OnceLock<Result<Arc<Gpu>, String>>` permanently caches both initial adapter failure and a single `wgpu::Device`. On suspend/resume or GPU `DeviceLost`, splat rendering is permanently broken until process restart. Linking `wgpu 30` and splat rendering directly into `little-clipd` also exposes the clipboard daemon to GPU driver faults/OOM.
2. **Hardcoded `/tmp` and unvalidated `hard_link` in `OrbitLoop` (`crates/little-clip-scene/src/orbit.rs:47-89, 102-105`)**: `bake_frames` writes to `.tempdir_in("/tmp")` instead of `RuntimeDirectory`, and `from_shared_directory` (consumed via `IpcResponse::ScenePreviews`) validates only `source.parent() == Some("/tmp")` and prefix `"little-clip-orbit-"` before `std::fs::hard_link`-ing 240 PNGs — with **no UID ownership check, no `0700` check, and no `O_NOFOLLOW`**.

### D. Fragmented IPC Protocol & Byte Bloat

1. **Three separate Unix-socket clients/transports**: `little-clipd/src/main.rs:32-76`, `clipctl/src/main.rs:19-21, 129-171`, and `crates/clip-studios/src/desktop_ipc.rs:10-47`. Placing desktop IPC inside `clip-studios` couples `egui` (`ViewportCommand::CancelClose` in `PendingRequest::poll` at `desktop_ipc.rs:115-122`) to socket transport.
2. **Broken bounds & off-by-one framing**:
   - `clip-studios/src/lib.rs:54` and `desktop_ipc.rs:92` pass `max_bytes = u64::MAX, max_request_bytes = usize::MAX`, disabling bounds entirely.
   - `desktop_ipc::request_on_send` (`desktop_ipc.rs:32-39`) checks `body.len() <= max_request_bytes` and *then* writes `\n`, producing a `1,048,577`-byte frame that `little-clipd` (`main.rs:50`, limit `1 MiB` including `\n`) rejects. `BoundedRequest` (`desktop_ipc.rs:58`) hardcodes `"1 MiB limit"` in errors regardless of caller cap, and `read_line() == 0` surfaces an opaque serde EOF error.
3. **4× JSON byte inflation on images & no protocol handshake**: `IpcRequest::PushImage { bytes: Vec<u8> }` (`little-clip-core/src/ipc.rs:31-36`) and `ClipPayload::Image` serialize raw bytes as JSON number arrays (`[137,80,78,...]`), causing a `~280 KB` PNG to exceed `MAX_IPC_REQUEST_BYTES` (`1 MiB`). `IpcRequest`/`IpcResponse` lack an explicit protocol version/capability handshake, relying on ad-hoc `#[serde(default)]` and runtime error sniffing (`clipctl/src/copy.rs:18`).

### E. Subprocess & Worker Proliferation (13 Protocols, 11 Self-Re-Exec Modes)

Across the workspace there are **5 execution categories** (`clip-media-worker`, `little-clip-nki`, `--internal-*` stdin/stdout JSON workers, `--internal-*` argv+fd workers, `--internal-*` tempdir-checkpoint workers, plus external tools):

- **4-layer early-dispatch chaining & GUI-binary re-exec tax**: Every binary manually chains early CLI dispatchers (`clip-file-manager/src/main.rs:4` -> `clip_file_manager::worker_cli::run` -> `clip_studios::worker_cli::run` -> `notebook::run_worker_cli` + `diagram::run_worker_cli`, with `--internal-map-file-fd` bypassing `worker_cli.rs` at `main.rs:37`). `clipctl` links `little-clip-core` and manually invokes `notebook::run_worker_cli()` at `clipctl/src/main.rs:192`. Self-re-execing 200k-LOC GUI binaries (`egui`/`wgpu`/GL) for pure-data helper work forces a `2 GiB` `RLIMIT_AS` (`clip-studios/src/worker_cli.rs:15`) and heavy dynamic-loader startup.
- **Inconsistent binary lookup & descriptor passing**: `system/worker.rs:194` and `clip-search/src/answer/extraction/mod.rs:76` spawn `"/proc/self/exe"` (safe across executable replacement/unlink), whereas `notebook/worker.rs:93`, `diagram.rs:200`, `clip-search/src/reader.rs`, and `clip-studios` spawn `std::env::current_exe()` (fails with `ENOENT` after rebuild/unlink). `clip-media-worker` & `arg_content_file` pass `/proc/self/fd/N`, while `notebook`, `fuse_binwalk`, `--internal-map-file-fd`, and `clip-search/src/reader.rs` pass raw integer fd strings.
- **Duplicated framing & sandboxing**:
  - `.partial` atomic bounded JSON writes are implemented 3 times (`barcode_worker.rs:22-64`, `conversion_decode_worker.rs:18-35`, `system/worker.rs:36-74`).
  - Stdin-bounded `Result<T, String>` JSON framing is duplicated across `diagram.rs`, `clip-search/src/reader.rs`, and `clip-search/src/answer/extraction/mod.rs`.
  - Bubblewrap (`bwrap`) CLI invocation is hand-rolled 3 separate times (`multisample/nki.rs:30-71`, `little-clip-core/src/xcf_image.rs:295`, `little-clip-core/src/eda/spice/simulation.rs:123`).
- **Uneven hardening**: `clip-search`'s extraction helper installs seccomp-BPF + `close_range` + `no_new_privs` + `NotDumpable` + `rlimit`, whereas `clip-media-worker` (parsing untrusted media in C FFmpeg/GStreamer) receives **no `rlimit`s** from `little-clip-core::media_backend`, and studio/diagram/notebook helpers omit `Core=0`, `NotDumpable`, and `clear_environment()`. `little-clip-nki` uses an untyped `Vec<serde_json::Value>` wire format (`nki.rs:80`) and discards stderr on failure.

---

## 4. Concurrency, Lifecycle & State Management

### A. 53 Ad-Hoc Thread Pools & Nested Oversubscription

Static counts strictly excluding test modules:

- **53 production `BackgroundJobs::new(workers, queue)` pools** (**44 in `clip-file-manager`**, 5 in `clip-studios`, 1 each in `clip-search`, `little-clip-core`, `little-clip-render`, `little-clipd`), of which 51+ are permanent `LazyLock`/`OnceLock` statics totaling **83 fixed OS worker threads + 5 dynamic pools** (`~100+` threads in an active file-manager session).
- **Ephemeral thread leak**: `crates/clip-file-manager/src/file_manager/geography_downloader/nasadem.rs:360` allocates `BackgroundJobs::new(4, 8)` inside `download()` and drops it without joining, leaking/detaching 4 unnamed threads per invocation.
- **Nested `BackgroundJobs × Rayon` oversubscription**: `music_preview_jobs` (`shelf/preview.rs:957`, up to 8 workers) calls `little-clip-core/src/audio/decode.rs:585,775,1092`, which dispatches to global `rayon`. Ten files in `little-clip-ops/src/creative_fx/*` and `hf_audio.rs:95` use global `rayon`; `embroidery/raster.rs:430` spawns a custom `ThreadPoolBuilder`; `onnx_runtime.rs:92-94,110,143` sets `intra_threads` up to 4 per session.
- **23 direct `std::thread::spawn` / `Builder` sites**, including unbounded per-ping threads in `little-clip-core/src/presentation/network_preview.rs:126` and up to 3 pipe-reader threads per child in `little-clip-core/src/process.rs:480-487`.
- **`BackgroundJobs` structural limits (`little-clip-core/src/jobs.rs:60-143`)**: Threads are unnamed (hard to profile/debug), statics never shut down cleanly, receiver sharing uses a single `Mutex<mpsc::Receiver<Job>>` with `.expect("job queue mutex poisoned")`, and timeouts are post-hoc (`started.elapsed() > timeout` after `operation()` returns, so hung I/O permanently starves single-worker pools).

### B. Competing Async Patterns & Resulting Live Lifecycle Bugs

There is no unified `AsyncSlot<K, T>` / `ManagedResource` primitive. Instead, four mechanisms coexist: `jobs::task::Task<T>` (82 sites), raw `BackgroundJobs::submit` + manual `(ticket, rx, cancel, started_at)` tuples (85 sites), manual `generation: u64` counters (`can_view`, `binary_diff_view`, `similarity/canvas.rs:319`), and global `egui::Context` `debounced_busy` state (54 sites). Polling/retry boilerplate is hand-rolled across **35+ files in `clip-studios`** and 5 non-engineering viewers in `clip-file-manager` (`database/mod.rs:98-150`, `font_strip/viewer.rs:82-127`, `notebook/viewer.rs:88-129`, `ebook.rs:260-312`, `vcv_strip.rs`).

This directly produces live bugs observable today:

1. **5 live `debounced_busy` state leaks**: `clip-ui/src/ui_ext.rs:106-131` stores start timestamps in `egui::Context` temp data and clears them *only* when called with `active == false`. Five production callers invoke it inside `if busy` branches passing literal `true`, so timestamps are never cleared when work ends and subsequent runs flash spinners immediately with 0 ms delay:
   - `crates/clip-studios/src/image_preview/tools/ocr.rs:455-462`
   - `crates/clip-studios/src/image_preview/tools/palette.rs:342-348`
   - `crates/clip-studios/src/diff_view/studio.rs:412-417`
   - `crates/clip-studios/src/image_preview/save.rs:665-676` (`render_copy_progress`)
   - `crates/clip-studios/src/image_preview/save.rs:972` (`image_save_snapshot_busy`)
   - *Structural fix*: Busy debounce should be computed from `started_at: Instant` owned by the `Task`/`AsyncSlot` handle itself, making leaked `egui::Id` entries impossible by construction.
2. **Dropped cancellation in `viewers.rs`**: `load_scoped` (`crates/clip-file-manager/src/file_manager/viewers.rs:1234`) discards its `cancelled: &AtomicBool` parameter and passes a fresh `&AtomicBool::new(false)` into `super::system::collect(...)`; similarly, 8 other viewer loaders at `viewers.rs:1315-1334` (`font_strip`, `notebook`, `ebook`, `database`, `calendar`, `mail`, `gcode`, `geography`) omit `cancelled` propagation.
3. **Unbounded single-pack download cap**: In `crates/clip-file-manager/src/file_manager/geography_downloader.rs:756-765`, `all_ceiling` is computed only when `pack == DownloadPack::All`, leaving single-pack `viewfinder`/`checked` downloads unbounded by `max_assets_bytes`.
4. **Manual 12-subsystem close-guard checklist (`app.rs:765-813`)**: `FileManagerApp::request_app_close` hand-enumerates 12 write flags plus `allow_close()` calls; every new background write risks silent data loss unless wired into 4 places (`request_app_close`, `logic`, `retire`, `on_exit`). `on_exit` (`app.rs:880-898`) cleans GL contexts but leaves static thread pools and `TEXT_ENCODER_CACHE` alive until process exit.

### C. God Structs, Enum Fan-Out & Viewer Rename Drift

| Type | Size / Complexity | Location |
|---|---|---|
| `ImagePreviewState` | **113 direct fields** (**300+ transitive** incl. 12 inline tool structs + 6× duplicated async job fields) | `crates/clip-studios/src/image_preview/mod.rs:99` |
| `AudioPreviewState` | **87 fields** | `crates/clip-studios/src/audio_preview/mod.rs:654` |
| `FileManager` | **81 fields** (embeds 77-field `ConstellationState`, 34-field `Search`, 32-field `SimilarityCanvas`, 3× `EntryPreviews`) | `crates/clip-file-manager/src/file_manager/mod.rs:328` |
| `ConstellationState` | **77 fields** | `crates/clip-file-manager/src/file_manager/constellation/mod.rs:110` |
| `CreativeFxState` | **66 fields** (stored inline in `ImagePreviewState`) | `crates/clip-studios/src/image_preview/tools/creative_fx/mod.rs:120` |
| `PreviewData` | **52 fields** (46 `Option<...>` fields allocated per preview item instead of a tagged enum) | `crates/clip-file-manager/src/file_manager/media.rs:29-83` |
| `TextPreviewState` | **46 fields** | `crates/clip-studios/src/text_preview/mod.rs:723` |
| `WorkbenchApp` | **44 fields** (9 separate async receiver fields) | `crates/clip-workbench/src/lib.rs:704` |
| `FilmSimState` | **43 fields** (stored inline in `ImagePreviewState`) | `crates/clip-studios/src/image_preview/tools/film_look/mod.rs:470` |
| `ViewerSession` (FM) | **36 variants** (**16 unboxed**, incl. `Pdf`, `Midi`, `Sheet`, `Model`, `Video`) paired with 39-variant `Loaded` | `crates/clip-file-manager/src/file_manager/viewers.rs:31,75` |
| `ViewerSession` (WB) | **13 variants** (**6 unboxed**, parallel duplicate host shell) | `crates/clip-workbench/src/lib.rs:255` |
| `Source` (Shelf) | **46 variants** | `crates/clip-file-manager/src/file_manager/shelf/preview.rs:21-117` |

Concrete harms beyond file size:
- **Live 14-viewer rename drift**: Every new format fans out across 6 parallel enums and 12+ manual `match` sites with inconsistent method signatures (`tick` vs `poll` vs `poll_background` vs `tick_session`; 5 incompatible `render_ui`/`ui` signatures at `viewers.rs:1555-1592`). In `viewers/chrome.rs:152-163`, `can_rename` only blocks 8 comparison/capture variants, yet `relocate()` (`viewers/chrome.rs:284-307`) hits `_ => {}` for **24 variants** — so renaming an open file in 14 viewers (`Font`, `Notebook`, `Geography`, `Minecraft`, `Toolpath`, `PulseSignals`, `RadioProgramming`, `Flowgraph`, `Embroidery`, `Eda`, `VcvPatch`, `Database`, `Calendar`, `Mail`) succeeds on disk while leaving the open viewer's path/title stale.
- **Duplicate workbench host**: `clip-workbench/src/workbench/viewers.rs:72-247` duplicates `ViewerSession` lifecycle, modal rendering, and loading chrome instead of sharing a `StudioSession` / `Viewer` trait (`Box<dyn Viewer>`) with `clip-file-manager`.
- **UI/domain coupling**: `ClipItem` (`little-clip-core/src/item.rs`, 1,924 LOC) embeds blocking `std::fs`, Office/Notebook/PDF rendering, and `ArtifactStore` staging directly in model constructors (`:450, 726, 745, 883`); `onnx_runtime.rs:195` calls `AppConfig::load()` directly from disk.
- **`clip-search` boundary leaks**: `service.rs` (1,464 LOC) + `service/indexing.rs` (1,374 LOC) operate on one 21-field `Worker` struct (`service.rs:430-454`) with implicit cross-field invariants (`id > 0` => `store.is_some()`), a single shared `model` slot forcing reloads between `Embedding` and `Answer`, `Stdio::null()` discarding child stderr (`runtime.rs:211`), and `env!("CARGO_MANIFEST_DIR")` runtime fallback (`runtime.rs:36`). Meanwhile `clip-search/src/lib.rs` exports 17 `pub mod`s and `Store::connection` / `Service::snapshot` as `pub` fields, letting unrelated `clip-file-manager` modules (`type_navigation.rs`, `video/dialogue.rs`, `geography/finder.rs`, `sorting.rs`, `container_preview/`) import `name_match`, `SourceRoot`, `HereScope`, and `SortField` directly.

---

## 5. Invariant Enforcement, Error Handling, Lock Hygiene & Guardrails

### A. Prose Invariants (`AGENTS.md`) vs Type/Lint Enforcement

`AGENTS.md` is **49,241 bytes** across 63 paragraphs; four dense paragraphs account for **20,227 bytes (~41%)** of the file (system inspection ~75 invariants, media/GPU strips, telemetry provenance, file mutations). Because there is **zero `[workspace.lints]`**, **zero `clippy.toml`**, and **zero `.github/workflows`**, critical safety and lifecycle invariants rely on human/agent memory instead of the compiler:

| Prose Invariant (`AGENTS.md`) | Current Enforcement Gap | Structural Fix Direction |
|---|---|---|
| No raw `std::fs` / pseudo-fs / device-node bypasses | `Path`/`PathBuf` passed everywhere; **193** non-test `std::fs::*` calls across workspace (`clip-file-manager`: 75, `clip-studios`: 48, `core`: 44, `clip-search`: 13) | Add `clippy.toml` `disallowed-methods` / `disallowed-types` (outside `kernel_interface`/`staging`) + `ContentFile(File)` newtypes |
| Held validated dir handles across staging & install | `pin_content_directory` (`kernel_interface.rs:202`) & `create_content_directory` (`:238`) return bare `std::fs::File`; unpinned `FileSource::write` (`:286`) stays `pub` alongside `write_in` (`:298`) | Return `pub struct PinnedContentDir(File)` (like `DocumentResources(File)` at `kernel_interface.rs:325`) and require it on `write_in`/`create_file_in`/`rename_in` |
| Safe `CommandRequest` subprocess defaults | `std::process::Command` not lint-disallowed; `CommandRequest::new` (`process.rs:76-94`) defaults `clear_environment`, `own_process_group`, and `die_with_parent` to **`false`** | Disallow `std::process::Command` outside `process.rs`; split `CommandRequest::helper(...)` (safe defaults) vs `CommandRequest::detached(...)` |
| Accepted writes survive cancel & defer close | `Task<T>` (`jobs/task.rs:17-86`, Drop-cancels) is reused for unbounded writes (`start_unbounded`); close deferral relies on wildcard `writes_pending()` (`viewers/chrome.rs:38-52`) + 12 manual `app.rs` checks | Distinct non-cancelling `#[must_use]` `AcceptedWrite<T>` + unified pending-write registry |
| Deferred viewer reads enforce `ReadCheck` | `ReadCheck` (`file_source.rs:15`) defaults to silent no-op; `set_check(check)` manually wired on only 10 of 36 `ViewerSession` variants (`viewers.rs:1412-1546`) | Require `ReadCheck` in a unified `ViewerLoader` / `ViewerContext` constructor |
| `--internal-*` helpers never called from GUI | Helper entrypoints in `clip-search` / `clip-studios` are ordinary `pub fn`s | Require a `HelperProcessToken` constructible only at process entry in `worker_cli` |
| System inspection provenance, namespace & verified root | `ObservedFact` metadata, mount/namespace identity, and root checks verified by convention (`S11-1`, `S11-4` were direct consequences) | Wrap observations in `ObservedFact<T>` (mandatory `(timestamp, generation, provenance, namespace_id)`) & `VerifiedRoot` |

*(Also note `file_source.rs::read_file_snapshot` verifies `FileSource` identity before/after read, whereas `kernel_interface::read_content_bounded` does not — consolidating bounded-read entrypoints would close silent TOCTOU discrepancies.)*

### B. Error Handling (`2,153` String Errors) & Lock Poison Cascades (`91` `.lock().unwrap()`)

Measured across production code strictly excluding test modules:

- **`Result<_, String>`**: **2,153** (`901` in `little-clip-core`, `633` in `clip-file-manager`, `279` in `clip-search`, `206` in `clip-studios`) vs only **26** `#[derive(thiserror::Error)]` types workspace-wide and `56` `Box<dyn Error>`.
  - **Symptom — string-matching control flow**: `looks_like_oom(error: &str)` (`siglip.rs:156-165`) checks substrings `"out of memory"`, `"bad_alloc"`; `clip-search/src/service/indexing.rs:819-827` (`shutdown_cancelled`) matches 4 exact English strings across crates to distinguish cancellation from failure.
- **Production `.unwrap()`**: **327** (`89` `clip-file-manager`, `88` `clip-search`, `60` `core`), plus **149** `.expect()`, **292** `let _ = ...`, and `~1,000` `.ok()`.
  - **91 of the 327 `.unwrap()` calls are `.lock().unwrap()` / `.read().unwrap()` / `.write().unwrap()`**, notably across UI/worker boundaries: `constellation/*` (14+ UI-thread calls), `clip-search/src/service.rs` & `file_manager/search/*` (15+ calls — any worker panic kills the GUI on next frame/close), `video_playback.rs` (7 calls), and `little-clipd/src/main.rs` (`display_lock`). Meanwhile 83 other sites use `.unwrap_or_else(|e| e.into_inner())` inconsistently. (Switching to `parking_lot::Mutex` or a poison-safe helper eliminates poison cascades.)

### C. Testing, Lints & Coverage Gaps

- **Suppressions**: `104` total `#[allow]`/`#[expect]`, of which **96** are `clippy::too_many_arguments` (`77` `#[expect]`, `19` `#[allow]`). No `clippy.toml`, `[workspace.lints]`, or CI enforcement exists (`AGENTS.md` notes `-- -D warnings`, yet pre-existing warnings remain in untouched files).
- **Overall tests**: `4,264` `#[test]` functions (`62` `#[ignore]`, ~7.65 tests/kLOC), with `test-support` properly restricted to `[dev-dependencies]` (though `clip-studios` exposes ~15 white-box `#[cfg(any(test, feature = "test-support"))]` hooks directly on studio structs because controller seams are absent).
- **Zero-test large production modules**: `little-clipd/src/main.rs` (40 tests total in crate across 6.6k LOC), `little-clip-core/src/vcv/{layout.rs (2,742), analyze.rs (2,188), render.rs (1,272), catalog.rs (760)}` (~7k LOC with 0 inline tests), `audio/decode.rs` (1,339 LOC, 0 inline tests), `clip-workbench/src/lib.rs` (1,356 LOC, 0 inline tests), `clip-studios/src/image_preview/{studio.rs, mod.rs, film_look/studio.rs, creative_fx/masks.rs, crop.rs}` & `audio_preview/{mod.rs, edits.rs, waveform/paint.rs}`, `clip-file-manager/src/file_manager/ui/gallery.rs` (1,026 LOC) & `touchstone_view/compare.rs` (822 LOC), and `clip-media-worker/src/playback.rs` (782 LOC GStreamer pipeline).
- **External-tool test fragility**: ~9 tests across `clip-search` and `clip-file-manager` require `ffmpeg`/`clip-media-worker` on `PATH` at test time, and `clip-search/src/store/restore.rs:1164` (`abandoned_staging_is_pruned_only_after_ownership_and_never_follows_links`) had a pre-existing failure recorded in `Nov_30_26_Review.md`.

---

## 6. Crate Boundaries, Build Graph, Vendoring & Dependency Bloat

### A. Workspace Inventory & Dependency DAG

| Crate | `src` Files | `src` LOC | % WS | Bins | Direct Deps (Int / Ext) | Internal Crate Dependencies |
|---|---:|---:|---:|---|---|---|
| `clip-file-manager` | 453 | 212,523 | 38.1% | `main.rs` | 7 / 55 | `core`, `render`, `scene`, `ops`, `clip-ui`, `clip-studios`, `clip-search` |
| `little-clip-core` | 338 | 127,796 | 22.9% | — | 2* / 88 | `clip-media-protocol` (+ vendor `minedmap-render`) |
| `clip-studios` | 216 | 105,588 | 19.0% | — | 6* / 24 | `core`, `render`, `scene`, `ops`, `clip-ui` (+ vendor `filmr`) |
| `clip-search` | 57 | 27,849 | 5.0% | — | 1 / 17 | `little-clip-core` |
| `little-clip-ops` | 41 | 21,466 | 3.9% | `generate_test_audio` | 2* / 21 | `little-clip-core` (+ vendor `ntsc-rs`) |
| `clip-workbench` | 44 | 19,764 | 3.5% | `main.rs` | 6 / 14 | `core`, `render`, `scene`, `ops`, `clip-ui`, `clip-studios` |
| `little-clip-render` | 62 | 18,257 | 3.3% | — | 7* / 39 | `little-clip-core`, `little-clip-scene` (+ 5 vendor crates) |
| `clip-ui` | 10 | 7,639 | 1.4% | — | 1 / 7 | `little-clip-core` |
| `little-clipd` | 12 | 6,633 | 1.2% | `main.rs`, `test_screen` | 4 / 15 | `core`, `driver`, `render`, `ops` |
| `clip-media-worker` | 12 | 3,711 | 0.7% | `main.rs` | 1 / 7 | `clip-media-protocol` |
| `little-clip-scene` | 11 | 2,909 | 0.5% | — | 1 / 15 | `little-clip-core` |
| `little-clip-nki` | 7 | 1,202 | 0.2% | `main.rs` | 0 / 3 | *(none)* |
| `clipctl` | 2 | 897 | 0.2% | `main.rs` | 1 / 7 | `little-clip-core` |
| `clip-media-protocol` | 2 | 537 | 0.1% | — | 0 / 2 | *(none)* |
| `little-clip-driver` | 2 | 421 | 0.1% | — | 0 / 3 | *(none)* |

*(Top 3 crates = **80.0%** / `445,907` LOC of the workspace.)*

### B. `little-clip-core`: Kitchen-Sink Crate + Dev-Mode `-O3` Build Amplifier

- **Scope bloat**: `127,796` LOC, `62+ pub mod`s (`lib.rs:5-100`), `90` direct dependencies, depended on by **10 of 14 other workspace crates**. Root `Cargo.toml:69,77-78` compiles `little-clip-core` at **`opt-level = 3`** in dev mode with **`incremental = false`**.
- **True shared core is only ~11% (`~14.5k` LOC)**: `item`, `config`, `process`, `staging`, `palette`, `kernel_interface`, `file_source`, `slot`, `ipc`, `clipboard`, `rolling_audio`, `file_inventory`, `file_format`, `jobs`, `media_backend`, `path_*`, `color`, `media_stream`, `natural_sort`.
- **~79% (`~100k+` LOC) is specialized domain code with 1–2 consumers**: `engineering/` (`32,411` LOC, 2 consumers), `eda/` (`15,459`, 2 consumers), `vcv/` (`9,758`, **1** consumer: `clip-file-manager`), `diagram/` (`8,675`, 4 consumers), `geography/` (`8,593`, 3 consumers), `audio/` (`7,633`, genuinely benefits from `-O3`), `presentation/` (`5,891`), `notebook/` (`5,663`), `brushes/` (`4,863`, 2 consumers), `embroidery/` (`2,174`, 2 consumers), plus ~5.2k LOC of 1-consumer parsers (`multisample`, `calendar`, `ebook`, `gcode`, `email`, `blend_image`, `xcf_image`, `psd_image`, `kra_image`, `pcx_image`, `minecraft`, etc.).
- **Blast radius**: Editing any niche parser recompiles `128k` LOC at `-O3` and cascades rebuilds to 10 crates. Even `clipctl` (which only uses `ipc`, `item`, `clipboard`, `slot`) compiles `rusqlite`, `libheif-rs`, `jxl-oxide`, `hayro-jpeg2000`, `flashraw`, `symphonia`, `eda-view`, `can-dbc`, `minedmap-render`, and `x11rb`.
- **Inverted asset reach-in**: `crates/little-clip-core/src/font_assets.rs:7-25` embeds **`21.3 MB` of TTF blobs** physically located inside downstream `little-clip-render` via `include_bytes!("../../little-clip-render/assets/fonts/...")`, which `little-clip-render/src/fonts.rs:7` then re-exports back out. Moving those blobs into a zero-churn `clip-font-assets` leaf crate eliminates both the inversion and `-O3` core `.rlib` churn.

### C. Domain Engines Trapped in UI / Binary / Render Crates

- **`clip-file-manager` (`212,523` LOC — 38.1% of workspace)**: Contains **`54,259` LOC (31.6% of `src/file_manager/`) in files that never import `egui`, `eframe`, or `clip_ui`**: `system/` (`33,309` LOC, 77.2% pure headless, owns `udev`/`raw-cpuid` + 3 worker modes), `geography/` (`22,292` LOC, owns `anise`, `erfa`, `geographiclib-rs`, `parquet`, `rusqlite` — forcing `clip-workbench` to spawn `clip-file-manager --internal-map-file-fd` at `workbench/viewers.rs:19-39`), `constellation/` (`18,920` LOC, owns `realfft`/`midir`/`rusqlite`), `gallery/similarity/siglip.rs` (owns `ort`/`ndarray`/`tokenizers`), `transfers/` (`3,197` LOC, 77.1% headless), `container_preview/` (`3,289`), `fuse_binwalk.rs`, `database/`, `binary_strip/`, `font_strip/`, plus `~57.4k` LOC of engineering/RF viewers (`signal_view`, `scope_view`, `touchstone_view`, `logic_view`, `eda`, `packets_view`, `can_view`, etc.).
- **`clip-studios` (`105,588` LOC)**: Houses `11,672` LOC of headless ML/GPU/worker code (`onnx_runtime.rs` — including `SIGLIP2_GIANT_*` constants used only by `clip-file-manager`, backwards conceptual coupling — plus `filmr` `compute-gpu`, `barcode_worker`, `conversion_decode_worker`, `desktop_ipc.rs`). Note: `clip-workbench`'s compatibility re-exports (`clip-workbench/src/lib.rs:44-49`) are zero-dependency-inversion leaf shims and low risk.
- **`little-clip-render` (`18,257` LOC)**: Couples lightweight USB card rendering (`5,311` LOC) with 15+ polyglot diagram engines (`8,850` LOC, `rquickjs`, 330k LOC vendored forks) AND `little-clip-scene` (`wgpu 30`), while `build.rs:20-161` hard-requires **Go 1.25+, Python 3, and JDK 11+** and copies artifacts into `out.ancestors().nth(3)`. Consequently, building/running `little-clipd` requires Go, JDK, `rquickjs`, `reqwest`/`rustls`, and `wgpu`.
- **Format classification scatter**: File format predicates live across 9+ places (`file_format.rs`, `item.rs`, `animation.rs`, `pdf.rs`, `subtitles/mod.rs`, `audio/decode.rs`, `little-clip-ops/src/lib.rs`, `viewers.rs`, `ui/list.rs`, `previews.rs`, `little-clipd/src/main.rs:1756`), alongside 40+ ad-hoc `MAX_BYTES` constants.

### D. `vendor/` Surface & Avoidable `Cargo.lock` Bloat

`vendor/` holds **33 directories** and **`~410,686` Rust LOC**: 13 `[patch.*]` crates (`root Cargo.toml:80-96`), 6 direct `../../vendor/*` path deps (4 crate manifests bypass `[patch.crates-io]`), and 14 Go/Java/Python/JS/Clojure/Haskell trees. While `symphonia-*` (4 crates) and `egui-winit` (`local_input.rs`) are narrow, well-justified patches (though `egui-winit` must be re-ported every `egui` upgrade and `symphonia =0.5.5` pins block updates), ~330k LOC of active diagram forks (`plantuml-core` 106.6k, `excalidraw-render` 97.3k, `tikra` 69.2k, `d2-rs-*` 34.8k, `structurizr-rs` 22.6k, `document-svg-drawio` 13.7k, `dbml-rs` 3.9k) plus `spark-lib` (vendored largely due to workspace `serde_json/arbitrary_precision` feature unification breaking `#[serde(untagged)]`) drive severe multi-version bloat across `Cargo.lock` (`1,386` entries, `131` multi-version crates):

- **HTTP + TLS stack in offline renderer**: `vendor/d2-rs-scenebuild/Cargo.toml:153-165` pulls `reqwest 0.12.28` + `hyper 1.12` + `rustls` + `tokio` into `little-clip-render` and `little-clipd`, alongside `ureq 3.5.1` (`ort`/`filmr`).
- **4× `usvg` (`0.45.1, 0.47.0, 0.49.0, 0.50.0`), 3× `resvg` (`0.45.1, 0.47.0, 0.50.0`), 2× `tiny-skia`**: From `vendor/remarkable-rm` (`0.47`), `vendor/excalidraw-render` (`0.49`), and `egui_extras` `features = ["svg"]` (`0.45.1` in root `Cargo.toml:31`, redundant with direct `usvg 0.50`/`resvg 0.50`).
- **Duplicate ZIP + PDF via 1-line dep**: `anydoc 0.2.4` in `little-clip-core` (single call `anydoc::to_markdown` at `document.rs:221`) drags in duplicate `zip 8.6.0` + `pdf-inspector` + duplicate `lopdf 0.45.0` (alongside `zip 9.8.0` and `lopdf 0.47.0`).
- **Two JSON5 parsers in one function**: `little-clip-core/src/diagram/wavejson.rs:63,94` uses `json_five` only to pre-tokenize/budget and `json5` to deserialize.
- **Other avoidable duplicates**: `clipctl` inherits `tokio/full` (`root Cargo.toml:41`); `filmr` is compiled twice (`vendor/filmr` + git dev-dep `filmr-pinned` in `clip-studios/Cargo.toml:48`); `binwalk` → `plotters` drags in `image 0.24.9`, `gif 0.12.0`, `ttf-parser 0.20.0`, and `bzip2 0.4.4`; plus 4× `fancy-regex`, 4× `quick-xml`, 3× `nalgebra`, 3× `glam`, 3× `fearless_simd`, 6 font stacks (10 versions), and slightly mismatched `rusqlite` feature sets between `core` and workspace causing feature-unification rebuilds.

---

## 7. Recommended Sequencing (High-Level Priorities)

1. **Immediate reliability, crash & security fixes** *(highest ROI, bounded scope)*:
   - Process-wide `MemoryGovernor` / `ModelLease` + bounded CPU ONNX fallback refusal + hard byte budgets on all `Previews` (addresses photo similarity OOM).
   - Fix `little-clipd` AB-BA `RwLock` order, blocking disk I/O on Tokio, and graceful `SIGTERM`/`SIGINT` shutdown; make `little-clip-scene` GPU recoverable and move `OrbitLoop` out of `/tmp`.
   - Close live wiring gaps: dropped `cancelled` in `viewers.rs:1234` + loader chain, single-pack `geography_downloader` ceiling, `PushImage` binary/base64 encoding + `desktop_ipc` bounds/off-by-one framing.
2. **Lifecycle & type-enforced invariants** *(eliminates entire classes of recurring regressions)*:
   - Unified `AsyncSlot<K, T>` (owning `started_at`, `Task`, generation, optional `AcceptedWrite<T>`) + consolidate the 53 `BackgroundJobs` pools into 4–5 named pools.
   - `StudioSession` / `Viewer` trait + `PreviewPayload` enum + on-demand `ImagePreviewState` active tool boxing (fixes the 14-viewer rename drift and duplicated workbench shell).
   - Add `[workspace.lints]` + `clippy.toml` (`disallowed-methods`/`disallowed-types`), `PinnedContentDir(File)`, typed error enums (`thiserror`) in `little-clip-core`/`clip-search`, and poison-safe locks.
3. **Crate & build-graph slimming** *(improves compile times & dependency hygiene)*:
   - Quick wins: drop `reqwest`/`tokio` from `vendor/d2-rs-scenebuild`, align `usvg`/`resvg` (`egui_extras`, `remarkable-rm`, `excalidraw-render`), extract `clip-font-assets`, replace/audit `anydoc`, `json-five`, `clipctl`'s `tokio/full`, and `filmr-pinned`.
   - Extract domain parsers out of `little-clip-core` (keeping `-O3` strictly on DSP/image kernels), split `clip-diagrams` + Go/JDK build + `little-clip-scene` out of `little-clipd`'s transitive graph, and extract headless backends (`system`, `transfers`, `geography`/`constellation`/`similarity`) out of `clip-file-manager`.

## 8. Implementation record for `ui-overhaul`

The findings above describe the original tree. The table tracks the review's priorities against the changes on this branch. The separate [UI checklist](UI_OVERHAUL_PASS3_TASKS.md) records the 18 presentation tasks.

| Area | Changes and verification points | Commits |
| --- | --- | --- |
| Photo similarity and memory | Model leases coordinate ONNX and search sessions. CPU fallback checks host and cgroup headroom. Failed inference stops the batch. Only source failures trigger per-image retries. Ready previews have count and byte ceilings and account for nested CPU buffers. Files retires similarity caches on exit. | `7feefe4a`, `71826918`, `520544d6`, `1b86457e`, `c0b5b2f7`, `a0d47f21` |
| Daemon and display | Display snapshots avoid inverted locks. Config and persistence work run off the async executor. Preview and IPC work have admission limits. Shutdown retires the listener, socket and worker owners. USB frames reuse storage and liveness probes run less frequently. The lock monitor skips missing shell commands and backs off after malformed replies. | `b469b763`, `6d2ec1ba`, `ee68d684`, `be28726d`, `7a9e1f53`, `39d8b68b` |
| GPU and IPC | Orbit frames use private runtime storage and validated links. Renderer initialization can retry and recover from device loss. Shared transport bounds complete frames and negotiates compact image support before handoff to the daemon. | `4b928a13`, `6234297a`, `21c81a5b`, `a28f37eb` |
| Read and write lifetimes | Viewer loads propagate cancellation. Download limits cover individual packs. Five shared worker pools enforce per-workload limits. Keyed read slots track generation and timing. Accepted writes keep their own completion receiver. Guarded directories stay pinned through installation. | `45357fd8`, `6b5084b2`, `f12fde9e`, `c2b4ecd5`, `24cdf5dc`, `fdbb8e09`, `95bcfe9d`, `bdda6127` |
| Viewer state | The shared studio session enum owns lifecycle operations for both hosts. Rename eligibility and rebinding share a decision. File previews hold a single payload. Large image tools initialize on demand. | `806900d6`, `ae12f134`, `99dbe597`, `d7b9e245` |
| Process and error handling | Workspace Clippy rules check process construction. Decoder helpers apply process restrictions. Barcode and conversion outputs use private no-clobber staging. Search cancellation, model admission and image retry decisions use typed errors. | `426e4823`, `e11d4fc5`, `4ee561be`, `5c7fd0fe`, `62592540`, `1b86457e` |
| Build graph | Font assets, Files parsers and optimized DSP and RGBA loops live in separate crates. Diagram and scene worker executables sit beside the daemon. Runtime packaging must include both helpers. | `e00026d6`, `d5969d62`, `5f5f96d0`, `978b90b6`, `6dcf954e` |
| Files backends | Separate libraries own inference, similarity, transfers, sample classification and storage, map imports and astronomy, and system collectors. Files retains desktop state, navigation, worker dispatch and operation completion. | `4ab55092`, `5d3e3c0f`, `6e2d2b1a`, `3b983b4f`, `feaa8050` |

### Dependency audit

- The normal and build graphs for `little-clipd` and `clipctl` exclude `anydoc`, `pdf-inspector`, `wgpu`, the native diagram engines and their Go/JDK build. The desktop `office-preview` feature preserves Markdown fallback for supported documents. It reads a guarded snapshot capped at 64 MiB.
- ZIP 8 is still required by Calamine. ZIP 9 is required by rdocx, oxml-opc and brushkit-preview. The pinned upstream Filmr dev dependency supplies the independent reference image comparison for the vendored implementation. It stays out of production builds.
- The workspace uses one SVG renderer family and one SQLite feature set. Standalone `clip-system` omits egui. The desktop host opts into the charts.
- The five shared pools coexist with dedicated executors where work needs independent admission, including playback, visible media, guarded helpers and mutations. The shared session enum covers the common studios. Specialized viewers still own their format-specific behavior. Typed errors cover the control-flow decisions above. Display strings remain at application boundaries and in many individual parsers.

### Validation and scope

- Reproduce the workspace suite from the root with the media worker and Timelens helper available on `PATH`. Run `cargo test --workspace --locked --no-fail-fast`. The full run at `a0d47f21` passed 4,348 tests with 63 ignored. Two GPU scene checks also passed explicitly, covering device recovery and repeated playback of an orbit generated by the scene worker. After the final batch simplification and map test update, 47 targeted similarity tests and all six opt-in OpenGL map tests passed.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` passed. Cargo warns about future incompatibility in `proc-macro-error2` 2.0.1. All changed Rust files passed rustfmt. Workspace formatting still finds existing differences under `vendor/structurizr-rs` and `vendor/tikra`.
- Physical USB display behavior was not exercised. The supported driver still targets the existing Trofeo device and display geometry.
- The architecture comparison against `84268dc7` reports a regression. It includes clone matches touching modified files and treats functions relocated to new crates as new code. The global maximum complexity stayed at 274. Average complexity and duplication both fell slightly. A direct Lizard comparison with the original definitions confirmed unchanged cyclomatic complexity for all 22 flagged functions. The four cycle reports refer to unchanged Python files, including one relocated with the diagram worker. The clone reports were not individually cleared.
- The review describes broader design options as well as defects. The branch keeps explicit close checks for operations with distinct completion policies, per-format host state, and a mix of dedicated and shared executors. The process restrictions are specific to each worker's needs. They do not provide a universal sandbox.
