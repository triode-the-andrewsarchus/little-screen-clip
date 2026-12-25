# Native audio and FFmpeg library migration

## Objective and completion gates

Use native Rust audio processing where it is practical, and migrate remaining
FFmpeg processing to `ffmpeg-next`. Do not introduce new GStreamer integration
during this work. Preserve supported formats, source identity checks, bounded
preview work, cancellation, and accepted export completion.

- [x] Inventory and migrate production FFmpeg/FFprobe call sites.
- [x] Reuse native decoding and DSP rather than adding parallel implementations.
- [x] Verify FFmpeg 9 compatibility with real decoding/filtering/encoding tests.
- [x] Preserve pinned input and seekable staging output handles.
- [x] Check cancellation, malformed inputs, stream selection and time ranges.
- [x] Run affected tests, final workspace checks and architecture comparison.
- [x] Review the evidence below and write a final GStreamer recommendation.

## Starting architecture

`little-clip-core/src/audio/decode.rs` already uses Symphonia for common-format
metadata, waveform and spectral decoding. `audio/analysis.rs`, `audio/types.rs`
and `audio/waveform.rs` provide native analysis and edit processing. Extend these
owners instead of introducing another general audio subsystem.

Remaining process boundaries include:

| Source (under `crates/`) | Current responsibility | Migration considerations |
| --- | --- | --- |
| `little-clip-core/src/audio/source.rs` | FFprobe and FFmpeg preparation for ASF/XWMA; native NCW handling | Keep bounded prepared PCM, revision-aware cache and guarded handles. |
| `clip-file-manager/src/file_manager/music/preview.rs` | FFprobe tags/technical metadata; cover through `media_frame` | Prefer native metadata/art extraction for ordinary music. Preserve technical details and uncommon-format support. |
| `clip-studios/src/audio_preview/export.rs` | Audio range exports and session filter graphs | Preserve edit order, sample format, seekable staging, atomic installation and accepted-write lifetime. |
| `little-clip-ops/src/pipeline/content.rs` | Media conversion operations | Inspect operation-specific codecs, options and output guarantees before replacement. |
| `clip-file-manager/src/file_manager/media.rs` | Thumbnail/frame extraction | Preserve non-cover video selection and bounded image decoding. |
| `clip-file-manager/src/file_manager/video_timeline/backend.rs` | Persistent scrubbing and timeline helper control | Existing lifecycle, sampling policies and cancellation remain requirements. |
| `clip-search/src/reader/video.rs` | Isolated bounded video extraction | Retain disposable-helper resource limits and sandbox boundary. |
| `clip-search/src/reader/media.rs` | Shared media probe and transcription audio windows | Keep format allowlists, selected-stream offsets and bounded mono extraction. |
| `clip-file-manager/src/file_manager/viewers/video.rs` | One owned FFplay session | Playback replacement needs audio/video synchronization and rendering, not just codec bindings. |
| `little-clip-core/src/animation.rs` | Animation conversion | Compare native format support and timing fidelity before selecting a backend. |

The C helper in `scripts/video_strip/main.c` already links directly to FFmpeg.
A Rust wrapper alone does not improve its GPU reduction or indexed sampling.
Timelens is already a separate GStreamer-based GPL helper, documented in
`scripts/README.timelens.md`; this migration must not accidentally link that
helper's implementation into the application.

## GStreamer evaluation tied to code

### Video playback and scrubbing

The video studio and `file_manager/video_timeline/backend.rs` need persistent
decoding, seeking, reliable shutdown and consistent stream-relative timing.
GStreamer's synchronized playback and seek machinery could reduce bespoke
player coordination here. Evaluate whether it actually simplifies embedded
audio/video presentation and frame delivery before adopting it. Decoder reuse
is also possible with FFmpeg; a framework change is not evidence of a speedup.

### Dense timeline rendering

`scripts/video_strip/main.c` has specialized indexed sampling, CUDA reduction
and bounded progressive output. Replacing it with a general pipeline risks
losing those optimizations. Require equivalent local/NAS timings, sampling
accuracy, cancellation and memory bounds before considering GStreamer here.

### Ordinary audio

`audio/decode.rs` and native region DSP already supply application-owned samples
to analysis and playback. A second decoding pipeline would need to justify its
buffer transfers, device ownership and format differences. There is currently
no evidence that GStreamer would simplify these paths.

### Filtering and exports

`clip-studios/src/audio_preview/export.rs` uses FFmpeg filter graphs. GStreamer
would require validated equivalents for the actual effects and export codecs.
Keeping FFmpeg's filters through library APIs is a more direct migration;
native DSP should use the existing edit implementation where equivalent.

### Distribution and isolation

Both frameworks have native dependencies; Rust bindings alone do not bundle
them. GStreamer adds plugin selection and deployment. Preserve existing helper
licensing boundaries, and choose the FFmpeg build configuration deliberately.
Keeping persistent decoding in a helper can retain forced cancellation and
crash isolation, but starting a fresh helper per operation retains startup cost.

## Work log

- [x] Native music artwork extraction and its targeted core tests.
- [x] Separate FFmpeg 9 library worker, initial probing and lossy-depth tests.
- [x] Rewind inherited inputs before probing, with an EOF-position regression test.
- [x] Keep video dimensions separate from attached cover artwork; regression fixture passes.
- [x] Migrate and verify production metadata callers (music, video, format bridge,
  search and animation metadata).
- [x] Native streaming WAV ranges and simple gain, with owned staging and retry cleanup.
- [x] Studio exports/session graphs and pipeline audio filters through library jobs.
- [x] Search audio windows through bounded library PCM streaming.
- [x] Browser thumbnail/cover fallback and search still-frame library jobs.
- [x] Animated/video preview batches through one library decode session.
- [x] Long-AV1 sequential timeline fallback through FFmpeg library jobs.

- Established architecture baseline `native-audio-ffmpeg` at `89ccc61`.
- Confirmed common audio already uses native decoding and DSP; migration must
  remove remaining processes without duplicating those implementations.
- Added bounded native artwork extraction in `audio/cover.rs` and connected
  music cards to it. Unsupported readers retain the old fallback temporarily.
  All three targeted core artwork tests pass: embedded ID3 artwork, front-cover
  preference/image bounds, and missing-artwork/cancelled requests.
- Added a separate `clip-media-worker` executable using FFmpeg 9 custom
  stream I/O. It must remain an independently linked process, rather than a
  dependency of the desktop binaries. Its initial probe implementation is
  not yet fully connected to production callers; filter/render/export migration
  remains. Four worker tests pass against the installed FFmpeg 9.0.2 libraries,
  including ordinary-handle probing and compressed bit-depth regression coverage.
- Compared worker metadata with FFprobe on generated WAV, FLAC, MP3, AAC/M4A,
  Ogg/Vorbis and WMA: codec, rate, channels, sample format, layout, bit depths
  and profile match. Verified MP4 dimensions and rejection of secondary file
  opens through a concat input. CLI tools were used only to generate/reference
  the smoke fixtures; the worker itself calls FFmpeg libraries directly.
- Production metadata migration is being verified in the file-manager host.
  Search and ASF/XWMA metadata callers retain their existing demuxer allowlists,
  process deadlines and cancellation while moving to the worker protocol.
- Host music checks pass: three tests passed, one manual benchmark ignored.
  Five worker tests pass, including probing from an inherited handle at EOF and
  direct compressed-audio decoding into interleaved float PCM.
- Switched ASF/XWMA preparation to library decoding. Six core source/cache tests
  pass (one external-reference test remains explicitly ignored). All four bundled
  mono/stereo WMA/XWMA fixtures produce sample-for-sample identical float PCM to
  the former CLI path. The search audio-window contract test also passes.
- Added executable-level descriptor and secondary-open tests; all seven worker
  unit/integration checks pass. Workspace tests now build the actual helper
  binary as part of the integration-test artifact graph.
- Migrated animation metadata to the worker and shared non-cover stream selector.
  A generated MP4 containing a 160 × 90 video and 32 × 32 cover verifies the
  original last-stream overwrite bug is fixed. Its core regression test passes.
- Initial architecture comparison: duplicate groups remain 1515, maximum CCN
  remains 195 and cycle count remains 16. The reported regression attributes
  existing clones to the two-line module export addition and identifies the
  unchanged `video_workload_benchmark.py` cycle with its members reversed.
  Checked the actual diff; these reports do not identify newly added logic.
- Symphonia 0.5 exposes metadata allocation options, but its metadata reader
  implementation does not consistently enforce them. Do not treat those options
  as a hard parsing-memory guarantee. Artwork decoding enforces its own byte,
  image-dimension and allocation limits; review parser budgets during migration.

- Added `audio/render.rs` using the existing guarded native reader and sample
  conversion buffer. Ordinary mono/stereo WAV export and pipeline gain stream
  packet-sized PCM into owned staging; large RIFF outputs and incompatible
  layouts/timing defer to the codec backend. Failed attempts clear partial WAV
  output before retry. Source and directory identities remain checked before
  publication; the same admitted inputs/staging are retained through fallback.
- Native selections use source packet clocks, decoder preroll and Opus pre-skip,
  rather than accumulating decoded frame counts. Explicit generated-fixture
  checks cover FLAC, MP3, raw AAC, Vorbis and Opus. MP4/M4A native export is
  intentionally deferred: Symphonia 0.5 parses but does not apply edit-list timing.
  Recognition uses content, including misleading filename extensions.

- Native rendering verification: six core renderer checks (including the explicit
  compressed reference test), 106 audio-studio checks, five pipeline content
  checks and seven file-source checks pass. All seven worker checks also pass
  after separating converter setup and tail draining from packet delivery.
- Architecture follow-up removed the new decoder/encoder control-flow hotspots
  and repeated captured-handle validation. Maximum CCN and dependency cycles are
  unchanged. The staging orchestration's CCN increases from 15 to 19 because
  native dispatch and its fallible handle/retry operations are additional paths;
  retaining those explicit errors is necessary. Remaining clone reports largely
  touch unchanged waveform/animation/test blocks, plus ordinary renderer test
  setup. No second decoding cache or application FFmpeg linkage was introduced.

- Added `clip-media-protocol` for shared, data-only render settings. Core owns
  process requests; `clip-media-worker/src/audio_render.rs` owns FFmpeg decoder,
  filter and encoder contexts. This keeps the separately licensed worker from
  depending on core, and prevents request-schema duplication or native library
  linkage into the applications.
- Migrated `clip-studios/src/audio_preview/export.rs` and pipeline content audio
  operations from CLI option lists to structured library requests. Studio jobs
  keep their accepted-write cancellation/reaping lifetime, seekable staging and
  pinned inputs. Pipeline jobs keep their bounded `CommandRequest` supervision,
  process-group handling and source checks before publication.
- Graphs retain gain, pan, clipping, low/high-pass, crossfade/mix, deletion/concat,
  loudness and silence-removal behavior. `audio_filter.rs` inspects parsed filter
  names before initialization, rejecting secondary file-opening/source filters;
  demuxer protocol restrictions alone do not cover graph sources.
- Executable checks cover exact stereo selection and mono pan/gain, concatenated
  inputs, graph/encoder draining, regular staging requirements, rejected graph
  sources, and re-opened FLAC/MP3/M4A/Vorbis/Opus/WMA/AIFF exports. A manual
  compressed-fixture check compares source-relative selections against full-decode
  CLI trims for FLAC, MP3, M4A, Vorbis and Opus. Near MP3 priming, CLI input seeks
  can emit warm-up silence; a full-decode trim is the timing reference instead.
- The broad host container/export check caught a missing MP2 output allowlist
  entry, which is restored. It now passes across all its existing format/codec
  combinations; five pipeline content checks also pass through the library worker.

- Library export verification after final negotiation changes: all 106 audio-studio
  tests and five pipeline content tests pass. All 13 worker unit/integration
  checks pass with the manual compressed-reference test explicitly included.
  Worker/protocol all-target Clippy passes with warnings denied; workspace
  doctests and formatting also pass. Disk free space remains about 158 GiB.
- Architecture follow-up separates command parsing and muxer setup from decode
  delivery. No new worker function exceeds the CCN threshold; maximum workspace
  CCN and cycle counts stay unchanged. The report still counts two additional
  clone groups, including fixture setup and typed export request construction;
  shared wire defaults now have one protocol constructor. Existing studio
  staging orchestration retains the previously documented necessary error paths.

- Removed the now-unused exported `decoder_input_args` and embedded CLI option
  arrays from `audio/source.rs`. Header recognition now supplies the actual
  `asf`/`xwma` worker demuxer name directly, while extension hints still select
  deferred preparation. Six source/cache checks pass; the external-reference
  fixture check remains explicitly ignored until its optional path is supplied.

- [x] Preserve gaps at a selected range's beginning and bound resampler tails.
  The library renderer subtracts the requested source start rather than the
  first decoded sample's timestamp. It trims the negotiated output duration
  after processing so resampler flush samples cannot overrun the selection.
  Strengthened the search packet-gap fixture to include a gap across the second
  window's start. All seven search video/source-clock tests and all 13 worker
  checks (including the explicit compressed reference) pass with this fix.

- Migrated `clip-search/src/reader/media.rs::audio_window` to the existing
  library render worker. It retains the selected global stream index, container
  origin, 30-second windows, five-second overlap, two-hour horizon, mono 16 kHz
  PCM/WAV contract, 2 MiB capture limit and 60-second supervised process deadline.
  It creates no staging path inside the disposable reader.
- Raw PCM pipe output is restricted to explicit short ranges and bounded
  rate/channel settings, with a separate 32 MiB writer cap. Ordinary container
  exports still require owned regular staging handles. The pipe test verifies
  exact frame count and channel/gain selection after resampling; a writer-budget
  test verifies rejection without partial overflow writes. Seven worker unit and
  seven ordinary integration checks pass; the compressed reference check also
  passed explicitly before adding the writer-budget test. Search's quiet/tail/
  horizon check and all seven video/source-clock checks pass. Worker all-target
  Clippy is clean. Architecture comparison reports no new complexity hotspot;
  its additional clone is test request setup rather than a parallel media path.

- Migrated browser `file_manager/media.rs::media_frame` and search
  `reader/video.rs::frame` to `clip-media-worker/src/video.rs`. The worker selects
  the same explicit stream, checks source dimensions before opening its codec
  and after decoding, applies display orientation and scales to the requested
  bounds. Parent preview/search capture limits and deadlines remain in place.
- Still-frame replies carry a bounded typed header with the actual decoded
  source-relative timestamp and PNG dimensions/length. The data-only protocol
  parser checks incomplete/trailing payloads, dimensions and missing timestamps.
  Search no longer scrapes `showinfo` logs; its sparse-frame retry still returns
  the preceding available frame with that frame's observed timestamp.
- Verification: all seven worker unit and ten executable checks pass, including
  both explicitly enabled manual-reference checks. Rotation snapshots at 0/90/
  180/270 degrees exactly match independently decoded CLI reference RGBA pixels.
  All six current search video checks pass (the old log-parser-only check is
  replaced by the typed-header check). Three browser media checks and search's
  quiet-window check pass, including actual red-video/blue-cover thumbnails.
  Worker/protocol all-target Clippy passes with warnings denied.
- Updated `file_manager_video_search_acceptance.py` to inject controlled failures
  into the library worker rather than the retired CLI path. Python compilation
  and an isolated invocation verify both late-frame rejection and successful
  descriptor-preserving handoff. This does not claim the real-model GUI
  acceptance scenario was run.
- Architecture comparison keeps maximum CCN/cycle counts unchanged. The new
  source setup, frame delivery and wire parser score 16 due to their explicit
  stream, bounds and failure checks; those checks remain together rather than
  being scattered solely to reduce a metric. New clone reports include fixture
  request setup; shared response/request owners avoid a parallel preview stack.

- Migrated both remaining core animation/video-preview CLI jobs to typed
  `VideoPreview` requests. Snapshot and batch jobs share a pull-based source
  decoder, stream admission, timestamp interpretation and orientation. Batches
  retain one decoder, sampler graph and JPEG encoder rather than restarting a
  decoder for every sampled frame. Native GIF/WebP fallback remains available.
- Sampling closes the graph with the observed final frame end; it does not
  stretch a short movie to the requested duration. Requests cap fps, frame count,
  interval and total encoded bytes, and core rejects truncated capture. Shared
  MJPEG-to-thumbnail construction replaces the duplicated animation/video tail.
- A generated variable-delay GIF fixture is owned by core's video fixtures and
  shared with worker tests. Eight core animation tests pass, including sampled
  color/hold timing, real movie EOF and frame limits. Seven worker unit and eleven
  executable checks pass with both manual reference checks enabled; six search
  video regressions also pass after the source decoder refactor. Worker/protocol
  all-target Clippy passes with warnings denied.
- Architecture review separates preview validation, sampling-graph construction
  and frame delivery. The source setup still has explicit stream/pixel/clock
  checks; source ownership is shared rather than duplicated for batch previews.

- Replaced the final production FFmpeg CLI processing call: long-AV1 timeline
  fallback now uses `VideoTimeline`. The primary indexed C/GPU path remains
  unchanged. The fallback keeps sequential non-keyframe discard, one reduction
  per decoded keyframe, source-time holds, exact physical column count, final
  padding and the existing 240-second supervision. It returns one bounded JPEG
  to the parent rather than resolving an output pathname inside the worker.
- Timeline output retains its private ordinary directory handle from creation
  across decoder attempts. Installation discards only the unpublished prior
  attempt and uses core's guarded no-overwrite staging creator. A parent-path
  replacement test verifies that library installation stays in the held directory.
- An actual AV1 fixture comparison caught missing frame-rate metadata on the
  filter input, which shortened final padding. Passing the source rate fixes it:
  decoded timeline RGBA now exactly matches the sequential CLI reference. All
  seven worker unit and thirteen executable checks pass with all three manual
  reference checks explicitly enabled. Nine host timeline tests and eight core
  animation tests pass; worker/protocol all-target Clippy is clean.
- Production-call inventory now finds FFmpeg/FFprobe CLI use only in test and
  fixture/reference code. FFplay remains the explicit external video player;
  indexed native C/GPU and existing Timelens helpers retain their separate
  lifecycles. Distribution and final workspace verification still remain before
  the completion audit and recommendation.

- [x] Retain the requested decoder parallelism. Deployment review found that
  `threading::Config` defaults to `Type::None`, so setting only its count through
  that wrapper also disabled frame/slice threading. The worker now changes only
  libav's thread count, retaining its default supported threading selection.
  A native MPEG4 test verifies two active decoder threads and both delayed frames
  draining at EOF; all eight worker unit and thirteen executable checks pass,
  including the three explicit independent reference comparisons.

- [x] Package the isolated worker with its minimal two-crate workspace, locked
  vendored Rust dependencies, shared test fixtures and GPL notice. Native FFmpeg
  shared libraries remain an explicit runtime requirement. Desktop discovery
  accepts the companion directory; launch and full-build scripts supply it.
  An offline rebuild of the packaged workspace passes its protocol, worker and
  executable tests. Packaging tests also verify custom target directories and
  preservation of the previous bundle when source preparation fails.

- [x] Restore channel edits through the library worker. The full suite caught a
  missing `aeval` entry in the processing-only filter allowlist. Allow that
  expression filter, while retaining rejection of file/command sources. The
  existing six-operation/range PCM test now exercises the real session worker
  rather than the CLI. This exposed a separate unspecified-layout rejection;
  verification continues below.

- [x] Accept negotiated unspecified channel counts for PCM encoding. `aeval`
  produces an unspecified two-channel layout; unlike custom maps it owns no
  allocation and is safe in the binding's value wrapper. Preserve that count
  without guessing speaker positions. All twelve channel-tool tests now pass,
  including the real-worker six-operation/range PCM check and all four failures
  observed during the full workspace run.

## Final verification

The subsequent embedded-playback work corrected rotation fixture creation for
FFmpeg 9: the older `rotate` tag command did not write a display matrix. Earlier
rotation-comparison claims below did not exercise genuine rotated inputs. The
current explicit geometry and bounded RGBA reference checks are recorded in
[embedded playback verification](embedded_video_playback-dev.md).

| Check | Result |
| --- | --- |
| `cargo test -j4 --workspace --no-fail-fast -- --test-threads=1` | 2,827 passed, zero failed, 35 ignored across 43 suites, including doctests. No compiler warnings. |
| Worker integration executable with `--include-ignored --test-threads=1` | All 13 passed, including compressed-audio timing, rotated-frame pixels and sequential AV1 timeline references. |
| `cargo build -j4 --workspace` | Passed with zero compiler warnings; all desktop binaries and helpers built. |
| `cargo fmt --all --check` | Passed. |
| Python companion-packaging tests / build-cache tests | Three / four passed; shell syntax checked. |
| Relocatable/offline companion | Rebuilt from the delivered vendored workspace offline: 22 tests passed, including manual references. A relocated core test executable discovered only its companion bundle and successfully probed the real video/cover fixture. |
| Dynamic linkage | File manager, workbench and daemon have no FFmpeg shared-library linkage; the worker links the expected FFmpeg 9 ABIs. |

The full suite uncovered two channel-edit integration defects, both fixed and
committed separately with regression coverage before the successful rerun.
Real-model GUI search acceptance and broad performance benchmarking were not run.

## Final architecture and verification limits

The final architecture comparison against `native-audio-ffmpeg` reports 3,667
additional source lines, 136 functions and 16 files. Maximum function complexity
remains 195; duplication percentage decreases by 0.04 points. It still classifies
the change as a regression because clone groups increase by five and five
functions score 16–19. The reviewed high scores are explicit request validation,
decoder admission, EOF/filter handling and accepted-save orchestration. Shared
source/filter owners and the existing process supervisor avoid parallel stacks;
further splitting those flat checks solely for a score would obscure their
contracts. Remaining clone reports include fixture setup and error propagation.
This is an accepted implementation cost, not a claim of improved complexity.

Strict workspace Clippy is not green on the starting revision: the same installed
Clippy reports 155 errors in core there, versus 153 in core after this migration.
The affected diagnostic lines are unchanged. A subsequent non-strict inventory
also reaches an existing deny-by-default approximate-constant lint in
`creative_fx/cmyk_halftone.rs`. These unrelated lint failures are distinct from
compiler warnings or media test failures; they have not been hidden with project
lint suppressions. The complete all-target inventory, run with command-local
`--cap-lints warn` so existing denies cannot stop later crates, reports 2,028
warnings. Comparing their repository primary spans to the starting revision
finds none on changed lines. Two macro-generated clone diagnostics point into
Rust's standard library; their expansion sites are in unchanged search/transfer
tests.
Worker/protocol all-target Clippy passes with `-D warnings`.

## Final recommendation

Subsequent approved work makes embedded synchronized playback a concrete
requirement. Its implementation and current verification are tracked in
[Embedded video playback](embedded_video_playback-dev.md); the recommendation below
records the decision at the end of this processing migration.

Do not add a new `gstreamer-rs` integration now. Keep the native Rust audio paths,
FFmpeg library worker, optimized indexed C/GPU timeline helper and existing
Timelens helper. Timelens already brings GStreamer into the deployment; this work
does not expand that integration or add another application-level media engine.

The practical division is now:

| Job | Owner | Why retain it |
| --- | --- | --- |
| Common audio decoding, analysis, artwork and eligible WAV ranges/gain | Core native audio modules | Reuses the samples/DSP already needed by waveforms and audition; avoids a codec helper for eligible operations. |
| Uncommon audio, codec exports, existing effect graphs, metadata and bounded video extraction | `clip-media-worker` through `ffmpeg-next` | Preserves codec/filter behavior with typed requests and owned descriptors, without linking GPL FFmpeg libraries into the desktop applications. |
| Dense indexed/GPU video timelines | `scripts/video_strip/main.c` | Retains specialized sampling and GPU reduction rather than replacing them with an unmeasured generic pipeline. |
| Existing hover/fallback integration | Timelens helper | Retains its current ownership and deployment boundary. |
| Explicit external video playback | Owned FFplay session | Embedded synchronized playback is a separate feature; codec bindings alone do not supply its rendering, clock, seeking and device coordination. |

The strongest future case for GStreamer is **embedded synchronized audio/video
playback**, if replacing FFplay and the coordination in the video studio and
`file_manager/viewers/video.rs` becomes a concrete product requirement. Compare a
small persistent pipeline against a persistent FFmpeg decoder at that point,
including frame delivery to egui, seeking, shutdown, device ownership and plugin
packaging. That case is not strong enough to start another backend now.

This migration is not evidence of a blanket performance gain. Native eligible
audio jobs avoid subprocess startup and PCM transport; library jobs deliberately
retain a helper process for isolation and cancellation. Batch previews reuse one
decoder/filter/encoder session, but no representative end-to-end benchmark here
establishes that every workload is faster. The independent reference checks
establish output/timing fidelity, not universal throughput improvements.

Distribution still needs native FFmpeg shared libraries and existing Timelens
plugins. The delivered worker source vendors Rust dependencies for an offline
rebuild; it does not bundle a native FFmpeg SDK. MP4/M4A native WAV rendering stays
on the FFmpeg path because the current Symphonia reader does not apply edit-list
timing. A new general playback engine is outside this migration. Stop here for review
before introducing another framework.
