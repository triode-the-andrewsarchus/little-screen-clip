# Little Screen Clip <img src="docs/assets/screen-clip.svg" width="48" alt="Screen and clipboard">

An ambient, hardware-driven clipboard companion, dual-buffer workbench, and visual data pipeline engine designed for Linux Wayland desktops and dedicated secondary USB displays.

!> Note, currently the only tested/supported display is the Thermalright Trofeo Vision 9.16" 1920x480 display

---

## Overview & Architecture

Standard clipboard managers flatten everything into a single chronological list. **Little Screen Clip** introduces an asymmetric **Dual-Handed Workspace Model** paired with a physical 480×480 ambient screen:

```
┌─────────────────────────────────────────────────────────────────────────┐
│                          LITTLE SCREEN CLIP                             │
├───────────┬──────────────┬──────────────┬──────────────┬────────────────┤
│   UNDO    │  LEFT HAND   │  LEFT STACK  │ RIGHT STACK  │   RIGHT HAND   │
│  [ UNDO ] │  (Primary)   │ [LP1]  [LP2] │ [RP2]  [RP1] │  (Secondary)   │
│           │   Ctrl + C   │              │              │  Ctrl+Alt + C  │
└───────────┴──────────────┴──────────────┴──────────────┴────────────────┘
```

- **Left Hand (Primary Buffer)**: Continuously tracks your system OS clipboard via Wayland (`Ctrl+C` / `Ctrl+V`).
- **Right Hand (Secondary Buffer)**: An independent secondary clipboard slot captured via `Ctrl+Alt+C` and pasted via `Ctrl+Alt+V`. It does not clobber your primary OS clipboard.
- **History Stacks**: Independent 2-deep history stacks for both hands (`LeftPrior1/2` and `RightPrior1/2`).
- **Undo Slot**: Dedicated preservation slot holding previous data before transformations.
- **Crafting Workbench (`Mod+C`)**: An interactive GUI modal featuring:
  - **Quick Action Palette**: Fuzzy search for instantaneous transforms (case changes, JSON formatting, URL cleaning, hashing, extraction).
  - **Language** includes [Character lookup](crates/clip-workbench/assets/glyphs/README.md) with text search, sketch matching and a visual-to-language similarity slider. [Word lookup](crates/clip-workbench/assets/words/README.md) combines a dictionary, thesaurus, homophones and rhyme finder offline. [Language tools](crates/clip-workbench/src/tools/language_extra/README.md) also cover writing, word relationships, phonetics, scansion, Unicode and local translation.
  - **[Art](docs/art.md)** includes a screen ruler, a color picker with area statistics and a node-based palette editor for recoloring images. It also includes blending, gradient design, color vision simulation, comparisons, guides, pixel art, typography and [local photo relighting](docs/art.md#lighting).
  - **[Networking](docs/networking.md)** includes live latency, traffic and health graphs, socket inspection, DNS, LAN throughput, calculators and Wake-on-LAN.
  - **[Calculators → Standard](docs/calculator.md)** combines Casette input, a calculation tape, interactive plots and side-by-side engine results. **[Difference equations](docs/difference-equations.md)** lets you edit systems and inspect their behavior live. **[Bit math](docs/bit-math.md)** edits fixed-width words, evaluates bitwise expressions and swaps byte order. See also [electronics, uncertainty, programmer math, geometry and Herbie](crates/clip-workbench/src/tools/calc_extra/README.md).
  - **Ctrl+K** finds tools by name or task. Try “checksum”, “rhymes” or “piano tuning”. F1–F13 select Quick Palette, Auto Actions, Node Flows, Calculators, Language, Art, Networking, Developer, Audio, Time, Science, Data and Hardware in that order.
  - **Developer** includes a regex tester, structured data conversion, encoding, hashing, timestamps, UUIDs, systemd timers, a local SQLite scratchpad and test data generation.
  - **[Audio](crates/clip-workbench/assets/live_audio/README.md)** includes live routing, stereo recording, tuning, analysis, generation, [MIDI graphs](docs/workbench-ui-review.md#audio) and a [multisampler](docs/multisampler.md).
  - **Time** covers calendar math, meeting times, timers, task tracking and frame timecodes. **[Science](crates/clip-workbench/src/tools/science/SOURCES.md)** covers chemistry, constants, waves, speakers, optics and astronomy. Explore the [alternative periodic tables](docs/workbench-instruments.md#elements), [photo lens simulator](docs/workbench-instruments.md#optics) and [3D speaker box designer](docs/workbench-instruments.md#speaker-box). **Data** explores tables, plots, distributions, correlation and curve fitting.
  - **[Hardware](docs/workbench-instruments.md#hardware)** tests physical keys, previews V4L2 cameras, takes stills and receives radio through a HackRF. Select it after Data or use Ctrl+K.
  - The [tool tracker](docs/tool-expansion.md) lists verification coverage and [distribution notes](docs/workbench-distribution.md) cover licensing and packaging.
  - **Node Flows**: Visual node canvas to build and execute multi-step pipelines (Python, Bash, ImageMagick, FFmpeg).
  - **Diff Viewers**: Interactive text/code diffs and Biodiff-style aligned binary hex comparisons.
  - **Big Text & Code Previewer (`Right-Click Text/Code Slot`)**: Full-screen inspection modal with Syntect syntax highlighting, rich Markdown rendering, toggleable line-wrapping, line numbers gutter, regex/find toolbar, text selection/copying, and configured editor escape hatch (`code`).
  - **Rolling Audio Strip**: Ambient 30s background audio buffer snapshot, waveform visualizer, and slicer.
  - **Picture Studio (`Right-Click Image Slot` / `Palette`)**: Interactive visual editor with lossless cropping (1:1, 16:9, 9:16), rotations/flips, privacy black-bar redaction, magnifying color loupe eyedropper, target pixel & file size optimizer, palette extraction, one-click escape hatches (Krita, Inkscape, Nomacs), and AI background removal (`nobg`).

### Crate map and dependency direction

| Crate | Owns | May depend on |
| --- | --- | --- |
| `little-clip-core` | Clipboard/slot models, configuration, IPC messages, artifacts, and domain-neutral presentation data | Third-party libraries only |
| `little-clip-ops` | Transformations, diffs, operation dispatch, pipeline compilation and execution | `little-clip-core` |
| `little-clip-render` | Pixel layout, text/image drawing, and card rendering | `little-clip-core` |
| `little-clip-driver` | USB display protocol, capture and lock monitoring | Third-party libraries only |
| `little-clipd` | Process lifecycle, IPC dispatch, clipboard integration, and hardware orchestration | The library crates |
| `clipctl` | Command-line IPC client | `little-clip-core` and operation-facing libraries |
| `clip-workbench` | egui state, studio viewers, and workbench interaction | The library crates through their public APIs |
| `clip-file-manager` | Standalone resizable file manager binary | `clip-workbench` and the library crates |
| `little-clip-nki` | Isolated native NKI/EXS sample-map helper | Standalone executable; never linked into the desktop library |

The `clip-file-manager` package builds `clip-file-manager`, a separate, resizable
file manager application. Both executables use `clip-workbench`'s shared desktop UI library for
controls, SVG icons, fonts, and appearance. The file manager runs without the daemon
or a USB display. Open it with `./launch.sh files [DIRECTORY]` or
`cargo run -p clip-file-manager -- [DIRECTORY]`.
In List view, click Type, Name, Size, or Modified to sort; click the active header
again to reverse it. Names use case-insensitive natural ordering (`foo_2` before
`foo_10`). Type keeps content categories together, then groups by extension and
orders names naturally within each extension. Folders stay first. Size starts
smallest-first, Modified starts newest-first, and unavailable metadata stays last.
Sorting preserves selection and lasts for the current window, including refreshes
and folder changes. The Type header is a sorting control; preview rows continue
to identify their types through their existing names, icons and previews.

Files can plot dated heliocentric paths in its Solar System view. The
[Solar System import guide](docs/examples/solar-system/README.md) has supported
formats, working sample files, and coverage by workflow.

Machine embroidery files show a sequence of stitch previews in List and Columns.
Wide designs use a hover scrubber. Open the file for a full-size preview, then
drag the thread-color bar or scroll over the artwork to change stitch progress.
Copy an embroidery file to a hand slot to see the completed design on the little
screen. Formats include PES, PEC, DST, EXP, JEF, VP3, HUS, VIP, and XXX.
Embroidery decoding runs in Rust. Files without thread colors use a repeatable
palette.

Phase 1 provides folder browsing, Back/Forward/Up, an editable address bar, a lazy
folder tree, refresh, and hidden-file visibility. Phase 2 adds multi-selection, create/rename, queued copy/move, conflict decisions,
Trash/restore, permanent deletion, clipboard file references, external-change refresh, and native Wayland drag-and-drop. See [Phase 2 delivery](docs/File%20Manager/phase2.md).
Phase 3 adds a session Shelf, shared hand/inventory access, and named files from clipboard text/images. See [Phase 3 implementation](docs/File%20Manager/phase3.md) for behavior and follow-up work.
Phase 4 is in progress. Its current implementation opens files in the shared studios, adds visible-entry thumbnail/hover previews, and provides guarded text/image saves plus protected audio/PDF outputs. See [Phase 4](docs/File%20Manager/phase4.md) for current capabilities and verification, and [the phased plan](docs/File%20Manager/plan.md) for the remaining operations and previews.
Phase 5 is complete against its planned media scope: Photos with slideshow navigation, Music with single-track playback and selectable waveforms, and owned video playback. Video plays inside Files through the media worker’s GStreamer pipeline; FFplay is no longer required. See [Phase 5](docs/File%20Manager/phase5.md) for controls, playback lifetime, format support, limits and acceptance status.

Dependencies point toward the lower rows of responsibility: UI, daemon, driver, and renderer must
not pull operation-domain behavior back into their own crates. Presentation-ready models belong in
`little-clip-core`; transformations and external command policy belong in `little-clip-ops`.

### Local IPC contract

The daemon listens on a user-local Unix socket at
`$XDG_RUNTIME_DIR/little-screen-clip.sock` (or `/tmp/little-screen-clip.sock` only when the runtime
directory is unavailable). The JSON protocol is intentionally private to the shipped daemon,
workbench, and CLI; it has no network listener or authentication layer.

The protocol does not yet carry a version envelope. Until it does, request or response changes are
an atomic workspace change: update `little-clip-core` message types and every bundled client in the
same release. Before supporting independently versioned clients, introduce a protocol version and
negotiate it before sending state or media. Do not log raw request payloads: they may contain
clipboard text, paths, images, or recipe scripts.

### Local data, retention, and trust boundaries

| Data | Location | Retention and trust model |
| --- | --- | --- |
| Temporary artifacts | `$XDG_CACHE_HOME/little-screen-clip/artifacts` (or `~/.cache`, then `/tmp`) | Scoped leases are removed on drop. Retained artifacts persist until `ArtifactStore::cleanup_old_items` is invoked; remove the cache directory to recover disk space after a crash. |
| Rolling-audio snapshots | `$XDG_RUNTIME_DIR/little-screen-clip/rolling_snapshots` (or `/tmp/little-screen-clip/rolling_snapshots`) | Runtime files are disposable. A snapshot path is returned only to the requesting local client. |
| Last action | `$XDG_CONFIG_HOME/little-screen-clip/last_action.json` (or `~/.config`) | Stores the last operation or recipe name for re-run; it does not persist slot contents. Delete it to reset this history. |
| Recipes and generated scripts | `$XDG_CONFIG_HOME/little-screen-clip/recipes` (or `~/.config`) | User-owned YAML and Python/Bash scripts. Treat these files as trusted local code: a recipe can invoke external commands with the user’s permissions. |
| Clipboard/slot state | Process memory | Not restored across daemon restart. Clipboard contents and full state must be treated as sensitive even on the local socket. |

Runtime directories should be owned by the launching user and are expected to disappear at logout or
reboot. Configuration and cache locations inherit normal user-directory permissions; do not place
them on a shared account if clipboard contents or recipe scripts are sensitive.

---

## System Requirements

### Hardware
- **Display**: Trofeo Vision 2.1" 480×480 USB LCD display (Vendor ID: `0x0416`, Product ID: `0x5408` or `0x5020`).
  *(Note: If no USB display is detected, the daemon automatically runs in virtual mode without crashing).*
- **Permissions**: Ensure your user has permissions to access USB devices without root (add to `plugdev`/`uaccess` group, or see udev rules below).

### Software & Desktop Environment
- **Operating System**: Linux with X11 or a Wayland compositor (e.g. **Niri**, Sway, Hyprland, Wayfire).
- **Core CLI Utilities**:
  - `wtype` — Wayland virtual keyboard simulation (for synthetic copy/paste).
  - `wl-clipboard` (`wl-copy`, `wl-paste`) — Wayland clipboard tools.
  - `xclip` — X11 clipboard tools used by Files and `clipctl`, and by the daemon if native XFixes clipboard events are unavailable. Synthetic shortcuts use XTEST, with optional `xdotool` fallback.
  - Launch from the intended session so `DISPLAY` or `WAYLAND_DISPLAY` is available. Wayland takes precedence when both are set, as in a Wayland session with Xwayland.
  - `pipewire` / `pipewire-pulse` — for rolling system audio buffer capture (`pw-record`).
- **Image codecs**: `pkg-config` and `libheif` >= 1.17 development headers, with HEVC (e.g. libde265) and AV1 decoder plugins for HEIF/HEIC and AVIF. All standard `image` crate formats and Rayon acceleration are enabled. JPEG XL, JPEG 2000 and PCX images, and Photoshop/Krita saved composites, use shared decoder integrations; edits export to supported raster formats while preserving their original sources. PCX can also save lossless RGB, compositing transparency on white. The View panel explores source layers for PSD and KRA without recompositing them. XCF canvases use an isolated installed GIMP renderer with source layer inspection; edits export to raster copies. PSB, KRZ and native PSD/KRA/XCF output are not supported.
- **Media processing**: Common audio decoding, waveform/analysis, artwork, WAV selection and simple gain use native Rust. Remaining codec/filter jobs use the separate `clip-media-worker` through `ffmpeg-next` 9.x, tested against FFmpeg 9. Building the worker requires GStreamer 1.24+ with App/Video development packages, `pkg-config`, Clang and FFmpeg development libraries (`libavformat`, `libavcodec`, `libavutil`, `libavfilter`, `libswresample`, `libswscale`). Runtime deployments need matching shared libraries; the Rust bindings do not bundle them. The default `./launch.sh build` includes a `target/release/media-helper` companion with executable, vendored rebuildable source and GPL notice. Keep the companion beside deployed desktop binaries, or provide a sibling `clip-media-worker`; `LITTLE_CLIP_MEDIA_WORKER` overrides discovery. For direct targeted Cargo builds, include `-p clip-media-worker` alongside the application. See [worker delivery and protocol](crates/clip-media-worker/README.md).
- **Files strip selections**: Drag across a text minimap, video timeline, or PDF page strip. Use Ctrl+C or the Copy button. Selected lines copy as plain text. Video clips and PDF pages copy as files. Release a video selection to loop it between the start and end previews, then click the loop to toggle sound. Drag either handle on the lower timeline to refine the selection. That timeline adds 10% of the original selection on each side, bounded to 2–30 seconds where the source allows it. Use **Copy audio from clip** to copy the selected audio as a WAV file. Right-click the looping preview to edit the selected audio, or right-click the timeline to copy a PNG frame. Right-click a PDF thumbnail to copy one page, or click the ellipsis to enter exact page numbers. PDF page copying uses QPDF. MP4 clip export uses the FFmpeg CLI with H.264 and AAC encoders.
- **Find video dialogue**: Press Ctrl+F in the video player to open the search sidebar for the selected embedded text subtitle track. Indexed Matroska files with plain text subtitles can show matches while the track is still being read. Click a matching line or press Enter in the search field to jump to its start. Close the sidebar with its X button or Escape.
- **Files video previews**: Full video playback is embedded in Files with synchronized audio; thumbnail and timeline hovers play a small muted video from the start or hovered position. FFplay is not used. The primary indexed C/GPU timeline helper uses FFmpeg libraries directly. Embedded/hover playback and Timelens fallback support require GStreamer, GStreamer App/Video development packages and codec plugins (including GStreamer libav for common formats). `./launch.sh build` and `./launch.sh files` build the pinned [Timelens](https://github.com/timelens/timelens) CLI into `target/tools/timelens`; its first build needs GitHub access. Timelens and the indexed helper in `target/tools/video-strip` run independently and carry their source/license notices. GStreamer playback stays in the isolated media worker; desktop binaries do not link it. Timeline columns follow physical display width; `[file_manager] video_timeline_decimation` accepts `1` (default), `2`, `4`, `8`, or `16`.
- **Files multisamples**: SFZ, SF2, DecentSampler, Bitwig/PreSonus and Renoise key/velocity maps and raw-sample audition use native Rust readers; selected NCW audio uses a native codec. NKI/EXS metadata uses a separate native LGPL helper, packaged by the default `./launch.sh build` or separately with `python3 scripts/build_multisample_helper.py`. Running it requires `bwrap` and `prlimit`, with no JVM dependency. Its directory includes replaceable source and licenses; see [helper details](crates/little-clip-nki/README.md).
- **Rust Toolchain**: Rust edition 2024 (`cargo`, `rustc`).
- **Scene previews** require `clip-scene-worker` beside the daemon and Workbench. The workspace builds it automatically. For partial builds use `cargo build -p little-clip-scene --bin clip-scene-worker`. The daemon itself does not link the GPU renderer.
- **Diagram builds**: The workspace builds `clip-diagram-worker` alongside `little-clipd`. Install them together for diagram previews and license notices. A daemon-only build needs no diagram toolchain. Build the companion separately with `cargo build -p clip-diagrams --bin clip-diagram-worker` before running standalone daemon integration tests. Go 1.25+ is required to compile the pinned GoAT renderer (`LITTLE_CLIP_GO` can select the compiler). Cargo builds it offline from vendored sources, with CGO and toolchain downloads disabled. It publishes a static, versioned `clip-goat-*` companion beside the desktop binaries. Keep that companion when deploying the binaries; users do not need Go or an installed GoAT executable. Combined license notices are available through `--diagram-licenses`.
- **Offline geography land cover**: Importing Copernicus NetCDF land cover needs GDAL 3.7+ (`gdalwarp`) built with NetCDF support. Conversion runs once on a cancellable worker and retains a compact global categorical grid; subsequent rendering needs no GDAL process. Natural Earth, terrain and vector layers work independently. “Get all base maps” has an 18 GiB default budget for additional data per run. It loads successful layers and reports failures for retry. Individual packs have an independent 18 GiB default disk budget per run, configurable with `geography.max_pack_bytes`. Both limits also respect available disk space.
- **Optional Tools for Pipeline Recipes & Picture Studio**:
  - `difftastic` (`difft`) — Structural semantic code diffing.
  - `ffmpeg` / `ffprobe` and `sox` — Optional custom recipe tools; the FFmpeg CLI also generates independent test/reference fixtures. Built-in audio processing uses native Rust and the library worker, including bounded Windows Media Audio preparation; originals remain intact.
  - `imagemagick` (`magick` / `convert`) — Image framing, resizing, and composition.
  - `python3`, `bash`, `jq` — Custom node scripting.
  - `rsvg-convert` (`librsvg`) — Vector SVG thumbnailing and rasterization.
  - `gimp-console` 3.x with its Python batch interpreter, `bwrap` and `prlimit` — Native XCF canvas previews. The installed GIMP runs separately in an isolated filesystem/network namespace with bounded resources; the application does not link GIMP or include its source.
  - `krita`, `inkscape`, `nomacs` — External full-editor escape hatches.
  - `nobg` (`feyninc/FeyNobg`) — AI background removal (CUDA GPU-accelerated).

---

## Installation & Setup

### 1. Build Binaries

Compile the workspace in release mode:

```bash
cd /path/to/little-screen-clip
./launch.sh build
```

Development and test builds disable incremental caching and keep only line-level
debug information to limit disk use. Cargo defaults to one build job; use `-j N`
or `CARGO_BUILD_JOBS` to override concurrency. Full debugger information remains
available with `CARGO_PROFILE_DEV_DEBUG=2` (or `CARGO_PROFILE_TEST_DEBUG=2` for tests).

The default `./launch.sh build` automatically removes obsolete release dependency
artifacts after a successful workspace build. It keeps the complete current build
graph, including cached dependencies, simultaneous crate versions, feature variants,
and build-script outputs. Cleanup leaves debug artifacts and bundled helpers alone.
Failed builds and builds with custom arguments skip automatic cleanup.

Run `./launch.sh sweep` explicitly for more aggressive cleanup: it evicts the oldest
cached artifacts toward a 20 GB target-directory budget and sweeps artifacts from
retired toolchains. Override the budget with
`LITTLE_CLIP_TARGET_MAXSIZE=30GB ./launch.sh sweep`. This can evict dependencies the
next build needs. `./launch.sh sweep 0` also clears all incremental
sessions (the default retains two per crate/configuration). If `cargo-sweep` is
unavailable, cleanup uses `cargo clean --profile dev` to clear debug artifacts.
Serialize cleanup with other Cargo commands. Evicted artifacts rebuild on demand;
final binaries, helper sources/licenses, and other untracked files can keep the
directory above the budget.

This compiles:
- `little-clipd`: Background ambient hardware daemon & clipboard observer.
- `clipctl`: Command-line controller and IPC interface.
- `clip-workbench`: GUI modal for transforms, node pipelines, and diffs.

Symlinks to `~/.local/bin/` can be created automatically:
```bash
mkdir -p ~/.local/bin
ln -sf "$(pwd)/target/release/clipctl" ~/.local/bin/clipctl
ln -sf "$(pwd)/launch.sh" ~/.local/bin/little-screen-clip
```

---

### 2. Install Systemd User Service

Little Screen Clip includes a dedicated systemd user unit that starts the daemon automatically with your graphical session.

Install and enable the service with one command:
```bash
./launch.sh install-service
```

This configures the service to run from the checkout where you ran `./launch.sh install-service`, then enables it for `graphical-session.target`. Run the installer again from the new checkout if you move the project.

#### Service Commands:
```bash
./launch.sh service start    # Start service via systemd
./launch.sh service stop     # Stop systemd service
./launch.sh service status   # View systemd service status
./launch.sh service logs     # Follow systemd journal logs
```

> [!TIP]
> **Development-Aware Lifecycle:**  
> When you run development commands like `./launch.sh start`, `./launch.sh restart`, or `./launch.sh test` manually from a terminal, the script automatically detects the active systemd service and stops it first. This ensures no conflicting daemon instances run during active development.

---

### 3. Optional: Set Up AI Background Removal (`FeyNoBg`)

The Picture Studio integrates `feyninc/FeyNobg` (a 0.3B parameter BiRefNet vision model) for instantaneous cutout generation. On NVIDIA GPUs with CUDA, inference completes in ~280ms.

If running on a fresh system, configure the dedicated environment:

```bash
# Create isolated venv sharing system PyTorch & CUDA packages
uv venv --python /usr/bin/python3 --system-site-packages ~/.local/share/little-screen-clip/nobg-venv

# Install nobg and PDF interaction support
uv pip install --python ~/.local/share/little-screen-clip/nobg-venv/bin/python nobg 'PyMuPDF>=1.26,<1.27'
```

PDF text selection and embedded-image copying use PyMuPDF in this environment. The PDF viewer has Pages/ToC tabs on the left and Find/OCR tabs on the right. Drag page text and press Ctrl+C to copy it; right-click an image to outline it in red and copy the image itself. PDF OCR requires local Tesseract and installed language data (English uses `eng`); it saves and opens a searchable copy beside the original, with invisible text beneath the page content. Opening `foo.pdf` automatically checks and reuses `foo.ocr.edited.pdf` when the original’s SHA-256 matches the source hash embedded in the OCR copy’s metadata. Changed sources and copies without valid hash metadata use the original; older OCR copies need OCR run again to add the hash.

*(Note: If `nobg` is not installed, the workbench UI detects it gracefully and offers a 1-click <img src="docs/assets/copy.svg" width="16" alt="Copy"> `Copy Install Cmd` button).*

---

### 4. Configure Compositor Keybindings (Niri)

Add the following binds to your `~/.config/niri/cfg/keybinds.kdl` and substitute your checkout path.

```kdl
binds {
    // ─── Little Screen Clip ───
    // Launch Crafting Workbench Modal
    Mod+C hotkey-overlay-title="Little Screen Clip: Workbench" {
        spawn "/path/to/little-screen-clip/launch.sh" "ui";
    }

    // Capture active window selection directly to Right-Hand Buffer
    CTRL+ALT+C hotkey-overlay-title="Little Screen Clip: Copy to Right Hand" {
        spawn "/path/to/little-screen-clip/launch.sh" "copy-right";
    }

    // Paste content from Right-Hand Buffer into active window
    CTRL+ALT+V hotkey-overlay-title="Little Screen Clip: Paste from Right Hand" {
        spawn "/path/to/little-screen-clip/launch.sh" "paste-right";
    }
}
```

Reload Niri config without restarting your session:
```bash
niri msg action load-config-file
```

---

## Dual Clipboard Workflow

| Shortcut | Action | Target Buffer | Notes |
| :--- | :--- | :--- | :--- |
| <kbd>Ctrl</kbd> + <kbd>C</kbd> | Standard Copy | **Left Hand** | Normal OS clipboard. Synchronizes with physical display Left Hand. |
| <kbd>Ctrl</kbd> + <kbd>V</kbd> | Standard Paste | **Left Hand** | Pastes current Left Hand content into active window. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>C</kbd> | Right Copy | **Right Hand** | Captures selection to Right Hand buffer. Preserves Left Hand in OS clipboard. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>V</kbd> | Right Paste | **Right Hand** | Pastes Right Hand buffer into active window without losing Left Hand. |
| <kbd>Mod</kbd> + <kbd>C</kbd> | Open Workbench | **Both Hands** | Opens GUI modal with Left Hand & Right Hand ready for diffs/pipelines. |

---

## CLI Management (`clipctl` & `launch.sh`)

### Using `./launch.sh`:
```bash
./launch.sh start           # Start little-clipd in background
./launch.sh stop            # Stop little-clipd
./launch.sh restart         # Restart daemon
./launch.sh status          # View status and current 7-slot buffer state
./launch.sh ui              # Open Crafting Workbench modal
./launch.sh tools           # List standalone tool IDs
./launch.sh tool standard   # Open only the standard calculator
./launch.sh tool optical-bench --separate-previews  # Bench and live previews
./launch.sh diff            # Open text / image diff viewer
./launch.sh bdiff           # Open binary hex diff viewer
./launch.sh copy-right      # Capture selection to Right Hand buffer
./launch.sh paste-right     # Paste Right Hand buffer
./launch.sh reload          # Hot-reload config.toml
./launch.sh logs            # Tail daemon log file
./launch.sh test            # Run direct USB hardware test
```

### Using `clipctl`:
```bash
clipctl status                       # View slots table
clipctl push "text" --hand right     # Push text to Right Hand
clipctl swap left right              # Swap Left Hand and Right Hand
clipctl undo                         # Revert last Left Hand operation
clipctl copy --hand right            # Trigger synthetic capture to Right Hand
clipctl paste --hand right           # Paste from Right Hand
clipctl op diff                      # Run operation between LH and RH
clipctl recipe list                  # List available pipeline recipes
clipctl recipe run pad_and_caption   # Run visual pipeline recipe
clipctl reload                       # Hot-reload display configuration
clipctl lock                         # Blank physical screen (sleep/lock mode)
clipctl unlock                       # Restore physical screen
```

---

### Standalone tools

Choose **New window** while using a tool, or use **Ctrl+K** and press **Shift+Enter** on a search result. Each launch starts a fresh, resizable window. Escape stays available for cancelling edits and dismissing menus. Close the window through your desktop as usual. Closing the workbench leaves independent tools running.

For shortcuts, use `clip-workbench --tool ID` or `clip-workbench --list-tools`. The Data views share one window so they can use the same table. Open `data` or start on a particular tab such as `curve-fit`. Choose `optics` for the whole group, or launch `lens-distortion`, `focus-depth-of-field`, `optical-bench` or `diffraction` individually.

For interference, [calibrated polarization capture](docs/optical-wave-lab.md#measure-polarization-from-a-stack), [light-field refocusing](docs/optical-wave-lab.md#refocus-a-light-field), computational imaging and editable Fourier masks, start with the [optical wave lab](docs/optical-wave-lab.md). See the [model and validation notes](docs/optical-models.md) for sampling limits, file formats and numerical checks.

On the optical bench, **Preview window** moves the live source and plate views out of the bench. Closing that window docks them again. For two windows from startup, use `clip-workbench --tool optical-bench --separate-previews`.

## Configuration (`config.toml`)

Edit `config.toml` in the project root (or `~/.config/little-screen-clip/config.toml`):

- `[display]`: Screen rotation (180° for bottom-cable mounting), debug badge toggle, animation FPS limiter.
- `[audio]`: Rolling waveform analysis thresholds and snippet lengths.
- `[workbench]`: Preferred external text editor for script nodes and the saved shared `appearance` (`"dark"` or `"light"`). The appearance toggle in the workbench switches the workbench and little-screen display together.

The old `[colors]` section is retired. Its `theme`, `background`, `hero_card_bg`, `prior_card_bg`, `undo_card_bg`, slot/border keys (`undo_border`, `left_hand_border`, `left_prior1_border`, `left_prior2_border`, `left_prior3_border`, `right_prior2_border`, `right_prior1_border`, `right_hand_border`, `cursor_border`, `selected_border`), text keys (`title_color`, `subtitle_color`, `body_color`, `url_color`), and debug badge keys (`debug_badge_bg`, `debug_badge_text`) are ignored. The Hundred Rabbits theme browser and per-color override controls were removed from both workbench and display. The application leaves existing legacy entries in place when saving appearance; remove them manually if you want to clean an old config.

Reload configuration live without restarting:
```bash
./launch.sh reload
```

---

## Troubleshooting

1. **USB Display Permission Denied:**
   Create `/etc/udev/rules.d/99-trofeo-screen.rules`:
   ```udev
   # Winbond Electronics Corp. USBDISPLAY / Trofeo Vision Display
   SUBSYSTEM=="usb", ATTR{idVendor}=="0416", ATTR{idProduct}=="5408", MODE="0666", TAG+="uaccess"
   SUBSYSTEM=="usb", ATTR{idVendor}=="0416", ATTR{idProduct}=="5020", MODE="0666", TAG+="uaccess"
   ```
   Reload udev rules:
   ```bash
   sudo udevadm control --reload-rules && sudo udevadm trigger
   ```

2. **Daemon says "Socket already in use":**
   Run `./launch.sh stop && ./launch.sh start`. Stale sockets in `$XDG_RUNTIME_DIR/little-screen-clip.sock` are automatically cleaned up.

3. **Development vs Systemd Service:**
   If you ever want to switch permanently back to systemd:
   ```bash
   ./launch.sh service restart
   ```
# Dependency update policy

Git dependencies are pinned to an immutable revision in their crate manifest. Update a pin only
with its corresponding Cargo.lock change and a review of the upstream release or commit.
