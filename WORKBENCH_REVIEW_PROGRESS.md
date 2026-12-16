# Workbench review follow-up

Numbers refer to the [December 16 review](Dec_16_26_Workbench_Tools_Review.md). The six sections contain 127 findings. Items stay open until the fix and its checks are recorded below.

| Section | Open findings |
| --- | --- |
| 1. Host and shared widgets | None |
| 2. Science and optics | None |
| 3. Speakers and audio | None |
| 4. Art and calculators | None |
| 5. Network, developer and hardware | None |
| 6. Time, language and data | None |

## Checks

- 2.1–4, 2.22, 3.7, 4.11–12. Guarded the engineering prefix range, flipped image boundaries, Doppler velocity limits, grating dispersion, matched-index Fresnel transmission, null PipeWire callback position, CAD drag invalidation and fit margins. Release tools tests passed (550 passed, 9 ignored). Regression tests cover extreme units, plate edges, grating classification, grazing transmission and small-canvas fit. The null callback and drag invalidation guards were inspected in code.

- 1.1–6, 1.8–12, 1.14–16, 2.10–11, 2.28, 5.1–4, 5.6–7. Tool-first Escape handling, focus and modal guards, save ownership and serialization, history coalescing, character search and sketching, queue retries, viewport guards, Finder, shared grid, ghost isolation and keyboard layout repairs. Release workbench library tests passed (761 passed, 12 ignored), including full-frame Escape, analysis-page Delete, isolated dots, serialized settings writes, corrupt preferences and layout mapping. Live device and desktop interaction checks remain separate from this automated coverage.

- 1.7, 5.5, 5.8–11. Replaced idle Wayland UI polling with private queue dispatch, handled interrupted transfers and retired superseded offers. Serialized device starts behind worker teardown, decoupled radio listening from tuning, moved CRC reads and debounced writes to storage workers, and fixed XOR visibility and fixed-point Enter. Release workbench tests passed (761 passed, 12 ignored), including closing and editing during a CRC write. No live camera, radio or compositor test in this batch.

- 5.12–24. Cached JSON output and generated text, added bounded regex interpolation, covered SQLite imports with the query deadline and cancellation, adjusted timestamp pacing, and added clear actions. Isolated cancellable network requests, separated wake checks, stopped unnecessary polling, corrected light-mode labels, failed-upload handling, formatted copying and MAC editing. Release library tests passed (762 passed, 12 ignored), including large regex replacements, cancelled CSV import and local HTTP response handling.

- 6.1–16. Stacked compact time panels, stabilized scroll heights, retained active task filters, protected countdown dismissals and timecode rounding. Added open-syllable matching, virtualized long word lists, stopped focus stealing, and provided translation recovery and reversible length-checked normalization. Release workbench tests passed (762 passed, 12 ignored), including searches for day, sky, blue, see and go with no perfect-rhyme duplicates.

- 6.17–22. Cached filtered row indices, numeric columns, summaries, category counts and bar spacing. Histogram binning now searches sorted values. Repaired delimiter selection, heatmap labels and wrapping, plot floors, scaled fit and prediction controls. Release workbench tests passed (763 passed, 12 ignored), including blank-line TSV/semicolon and a linear fit at 10^165.

- 4.7–10, 4.13–19. Corrected zero integral checks, symbolic fallback, Unicode preview, Enter and plot reset/measurement caching. Made electronic panels and markings responsive, fixed unordered correlation selection, range clamping and export scrolling, and shared undo shortcuts with Difference. The finite-time exponent uses a machine-epsilon floor for unresolved slopes and omits wholly unresolved series. Release workbench tests passed (764 passed, 12 ignored), including zero integrals, singularities, Unicode math and third-engine symbolic reuse.

- 4.1–6. Corrected compact Art layouts, gradient cache invalidation and lighting controls, cancellation and failure reporting. Release workbench tests passed (764 passed, 12 ignored), including the swatch selection outline check.

- 1.13, 2.18, 2.20–21, 2.25–27, 2.29–30, 3.12. Unified slider resets, including linked trims and numeric field gestures. Fixed optimizer exclusions, plate tooltip, optical center on zoom, midnight rounding, spectral editor duplication, depth cache lifetime and cone fills. Release library suite passed (764 passed, 12 ignored) including synthesized slider and field double-clicks.

- 3.8–11, 3.13–16. Responsive tuner, complete per-layout preset undo, persistent MIDI mute and bounded pickup stems, valid short loops, input-driven MIDI updates, hot-plug state retention and parameter steps. Added regression checks for early MPE traffic, parameter precision and preset undo. Bounded a fork-sensitive final lock assertion after confirming sole ownership. Release library suite passed (766 passed, 12 ignored). No live MIDI hardware test.

- 3.1–6. Checked basket clearance against all four projected faces and the actual side-driver footprint. Restricted new dividers to primary drags of usable length, followed the Wedge 2 lining profile, bounded partial routes and removed impossible duct stock. Release library tests passed (770 passed, 12 ignored), including crossed baskets, opposed mouths, short paths and panel gestures.

- 2.5–9, 2.17, 2.19, 2.23. Enforced actual GRIN exits and mirror rim intersections, bounded custom glass hits in local space, separated disjoint outlines, tested both lens meridians and applied atmospheric corrections consistently. Quality follows the active photo, focus actions preserve groups, and interactive spectral sampling respects its budget. Release library suite passed (774 passed, 12 ignored), including distant rays, impossible glass, long GRIN slabs, oblate rims, lens collisions and spectral energy.

- 2.12–16, 2.24. Fixed contour double-click precedence, overlapping controls and readouts, muted component contrast, drawing order, and crowded or degenerate analysis plots. Reused the adjusted scene across rays. Release workbench library tests passed (775 passed, 12 ignored). Strict release Clippy passed for all workbench targets with --no-deps.

- Follow-up checks. The tracker matches all 127 review numbers exactly once. Unified full-field errors with component selection and corrected muted receiving plates, fixed-color overlays, exact custom-glass boundary hits, and singleton chart segments. All six bench modes produced finite meshes at 640×400, 960×540, 1920×1080, and 3840×2160. Workbench tests passed (776 passed, 12 ignored). Strict Clippy passed for workbench targets. Architecture comparison flags growth in total complexity across this patch. Average and maximum complexity were stable at displayed precision, with seven fewer duplicate groups and no new high-complexity functions.

## Final validation

- `cargo test --workspace --locked --release --no-fail-fast -- --test-threads=4` passed across 78 test targets with 4,938 passed, 0 failed and 72 ignored.
- Two failures in earlier runs exposed timing assumptions in file-manager tests. Source selection now works during schematic generation, and the playback teardown check retries refused queue admission within its existing deadline. The netlist test passed 12 additional runs and the playback pair passed five additional parallel runs.
- `cargo fmt --check` and `cargo clippy --release --locked -p clip-workbench --all-targets --no-deps -- -D warnings` passed.
- `./launch.sh build --locked` passed without compiler warnings. The optional Sigrok decoder was skipped because the libsigrokdecode development libraries were unavailable.
- The built workbench network helper returned raw and formatted JSON from a loopback HTTP server. It rejected an empty DNS name, an invalid HTTP method and an unknown request type.
- This was automated and source-level verification. It did not cover live camera, radio, MIDI, audio-interface or compositor interactions, GPU relighting, or manual visual inspection of every layout.
