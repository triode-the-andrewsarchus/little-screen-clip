# Workbench Tools Code & UI/UX Review (Dec 16, 2026)

- **Date:** 2026-12-16
- **Branch:** `feat/workbench-tools`
- **Reviewed at commit:** `0d93f135`
- **Scope:** `crates/clip-workbench/src/tools/` (all tool modules across 338 files / ~108k lines) and workbench host integration (`crates/clip-workbench/src/workbench/{update.rs,shortcuts.rs,header.rs}`, `crates/clip-workbench/src/lib.rs`)
- **Review Axes:** Code correctness (panics, safety, physics/math, concurrency, persistence, resource leaks, background jobs) and UI/UX sanity (overlaps/obscured controls at `640×400` min / `960×540` default window sizes, slider/knob reset ergonomics, undo/redo behavior, idle repaints, focus/shortcuts)

---

## Executive Summary

Overall module separation and unit test coverage are solid, with no `unsafe` issues in pure-Rust tool code (one C-side `NULL` dereference risk in `pipewire.c`). Across the added workbench tools, verified issues cluster around four systemic themes:

1. **Host/Tool Input, History & Lifecycle Mismatches:** Global `Escape` intercepts before active tools and text fields; `tools::history` defeats `Undoer` coalescing globally by calling `add_undo` every frame; `Tools::closing` omits `art.saving()` and `hardware.keyboard.writer`; `settings::Writer::start` allows concurrent writes on the 2-thread `STORAGE` pool; and several heavy background/GPU/network jobs (`relight`, `network`, `wayland_drop`, `midi_monitor`) are not cancelled or throttled cleanly.
2. **Concrete Panics, Crashes & Physics/Math Edge Cases:** Index-out-of-bounds panics in `science::format_unit`, flipped Optics Plate hover, and CAD Sketch `Delete`-while-dragging; corrupted Colemak-DH keymap; unchecked `position == NULL` in `pipewire.c`; exact-zero definite integrals flagged as `Check::Unstable`; and geometry/physics gaps in `optics` (`Grating` dispersion on Plate, GRIN 180-step exit, oblate conic mirrors, `GlassShape::Inequality`, Doppler clamping) and `speakers` (front basket collision, `port_gap` with `opposed`).
3. **Narrow-Window (`640×400` min / `960×540` default) Layout Collisions & Scroll Traps:** Non-wrapping `ui.horizontal` rows inside `ui.columns(2/3)`, `clip_rect`-relative heights inside outer `ScrollArea`s (Time Calendar/Timers), nested vertical-in-horizontal `view::grid` scrollbars, Finder negative-width calculation, Optics canvas z-order/HUD overlaps, Electronics schematic/E96 overlaps, Live Audio Tuner scale inversion below 300 px, and Art Palette/Color Lab/Relight/Time Tools clipping.
4. **Reset & Undo/Redo Ergonomics Gaps:** `view::value_slider` lacks reset-to-default helpers; `Characters::similarity_control` double-click reset is dead under `egui 0.37`; raw `egui::Slider`s in Optics, Live Audio, and Calculator Plots lack reset affordances; and `Sketch`, `Difference`, `Fretboard` preset recall, and Unicode lossy normalization have missing or partial undo behavior.

---

## 1. Tools Shell, Shared Widgets & Host Integration

1. **[High | Correctness] Global `Escape` handler runs before Tools, killing tool `Escape` shortcuts and text-edit cancellation**
   - **Locations:** `crates/clip-workbench/src/workbench/update.rs:166, 505`, `crates/clip-workbench/src/workbench/shortcuts.rs:18-35`, `crates/clip-workbench/src/lib.rs:796-799`
   - **Mechanism & Impact:** `handle_global_shortcuts` runs at `update.rs:166` before `CentralPanel` renders `WorkbenchView::Tools(category)` at `update.rs:505`. `handle_escape_shortcut` only exempts `egui::Popup::is_any_open(ctx)` and `self.tools.art.dismiss_selector()`, then calls `route_workbench_escape`, which immediately sets `self.view = WorkbenchView::Palette` (suspending tools on the next frame). It does not check `ctx.text_edit_focused()` or give active tools first crack at `Escape`. Consequently:
     - Tool `Escape` handlers are dead/unreachable: `tools/developer/generator/fields.rs:164` (`Pick::Back`), `tools/science/optics/bench.rs:318` (cancelling pending placement and stray ghost filter), and `tools/science/optics/bench/capture.rs:472` (`"Back to bench"`).
     - Pressing `Escape` while editing any tool `TextEdit` or `DragValue` ejects the user to Quick Palette and suspends active hardware/audio/MIDI/network sessions.

2. **[High | Correctness] `Tools::closing` omits `art.saving()` and `hardware.keyboard.writer`, dropping close requests or abandoning in-flight writes**
   - **Locations:** `crates/clip-workbench/src/tools/mod.rs:133-164`, `crates/clip-workbench/src/tools/art/palette/files.rs:127-129`, `crates/clip-workbench/src/tools/hardware/keys.rs:118, 194-200`, `crates/clip-workbench/src/workbench/shortcuts.rs:42-52`
   - **Mechanism & Impact:** `Tools::closing` (`tools/mod.rs:146-154`) does not poll or include `self.art.saving()`. When a close arrives during an Art export, `art/palette/files.rs:127-129` sends `CancelClose`, but `self.tools.closing` stays `false`, so `ViewportCommand::Close` is never re-issued once the export finishes and the close request is silently lost. Similarly, `hardware::keys::Tester::writer` is only polled inside `Tester::show` (`hardware/keys.rs:118`), not in `Tools::closing`, so closing or switching away from Keyboard Tester can drop an in-flight `keyboard_tester.json` write.

3. **[High | Correctness] `settings::Writer::start` allows concurrent overlapping writes to the same JSON file and drops prior `AcceptedWrite` handles**
   - **Locations:** `crates/clip-workbench/src/tools/settings.rs:14-15, 35-43`, `crates/clip-workbench/src/tools/hardware/keys.rs:194-200`, `crates/clip-workbench/src/tools/hardware/keys/layouts.rs:407-410`
   - **Mechanism & Impact:** `STORAGE` uses a 2-thread pool (`BackgroundJobs::shared(Pool::Storage, 2, 16)`). `Writer::start` unconditionally overwrites `self.job = Some(AcceptedWrite::start(&STORAGE, save))` without checking `self.busy()` or serializing/queueing writes, discarding the prior completion/error while its job keeps running concurrently. `hardware/keys.rs:194-200` invokes `self.writer.start(...)` on every ComboBox change, allowing concurrent `JsonFile::read` + `FileSource::write` calls to race or fail with revision mismatches.

4. **[Medium | Correctness] Character lookup Visual/Language slider `"Double-click to reset."` is non-functional**
   - **Locations:** `crates/clip-workbench/src/tools/mod.rs:620-632`
   - **Mechanism & Impact:** `Characters::similarity_control` creates `egui::Slider::new(&mut self.language, 0..=100).show_value(false)` and checks `slider.double_clicked()`. In `egui 0.37`, `Slider` without the value `DragValue` allocates the track with `Sense::drag()`, not `Sense::click_and_drag()`, so `slider.double_clicked()` always returns `false`.

5. **[Medium | Correctness] `tools::history` defeats `Undoer` coalescing by calling `add_undo` every frame**
   - **Locations:** `crates/clip-workbench/src/tools/history.rs:9-39`
   - **Mechanism & Impact:** Whenever `!ui.input(|i| i.pointer.any_down())`, lines 10-13 call `undo.feed_state(time, data)` immediately followed by `undo.add_undo(data)`, even when `ui.ctx().text_edit_focused()` is true (`ready` only gates `Ctrl+Z`/`Ctrl+Y`). Calling `add_undo` every frame clears `Undoer`'s flux state and bypasses its 1-second `stable_time` coalescing, creating a separate undo snapshot per keystroke or arrow/scroll tick across tools using `history()` (`optics/bench.rs`, `developer/generator.rs`, `time_tools/log.rs`, `science/speakers.rs`, `art/extra/gradient.rs`, `live_audio/views/fretboard.rs`), quickly exhausting `max_undos = 100`. Lines 14-19 also consume `Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z` even when `has_undo`/`has_redo` is false, and line 32's hover hint omits `Ctrl+Shift+Z`.

6. **[Medium | Correctness] `tools::cache::Cache::get` permanently caches transient `JobError::QueueFull` errors**
   - **Locations:** `crates/clip-workbench/src/tools/cache.rs:47-54, 64-72`
   - **Mechanism & Impact:** When `BackgroundJobs::global()` is full, `task.poll()` returns `Some(Err(JobError::QueueFull))`. Line 51 stores `Err("background job queue is full")` in `self.ready` for `key`, and subsequent frames hit line 64 and show that error permanently until `key` changes (contrast `tools/preview.rs:36, 108`, which clears its key on `QueueFull` to retry).

7. **[Medium | Correctness] Wayland file-drop target runs an unconditional ~13.3 Hz idle repaint loop and has transfer/offer bugs**
   - **Locations:** `crates/clip-workbench/src/tools/file_input/wayland_drop.rs:104-106, 138, 235`
   - **Mechanism & Impact:**
     - Lines 104-106 call `ctx.request_repaint_after(Duration::from_millis(75))` whenever `active` is true, keeping the workbench repainting continuously at ~13.3 FPS whenever any drop-capable tool tab (Art, Optics/Speakers, Developer Hashes) is open on Wayland even when completely idle/unfocused.
     - Line 138: `read_transfer` retries `ErrorKind::WouldBlock` but not `ErrorKind::Interrupted`, so `EINTR` aborts a drop transfer.
     - Line 235: `Event::Enter` overwrites `s.incoming = Some(offer)` without calling `.destroy()` on any prior `s.incoming` offer.

8. **[Medium | Correctness] `image_view::Viewport::navigate` permanently poisons `center` / `split` with `NaN` on zero-sized rect**
   - **Locations:** `crates/clip-workbench/src/tools/image_view.rs:31-66`
   - **Mechanism & Impact:** If `outer` (or `source`) has zero width/height during a layout frame, `size` and `scaled` become zero and lines 37, 60, and 65 divide by zero, turning `edge` into `NaN` and poisoning `self.center` via `clamp` until double-clicking to `fit()`. Line 53 (`remap_clamp` on `old.intersect(outer).x_range()`) likewise produces `NaN` in `self.split` if the visible x-range is empty.

9. **[Medium | UI/UX] Finder row layout computes negative width on the suggested row at minimum window width (`640 px`)**
   - **Locations:** `crates/clip-workbench/src/tools/finder.rs:170-195, 208-220`, `crates/clip-workbench/src/lib.rs:1208`
   - **Mechanism & Impact:** `Entry::row` reserves ~427 px for left margin + section (`176`) + name (`225`), then computes `ui.available_width() - if suggested { 196. } else { 0. }` without `.max(0.)`. At 640 px min width (~602 px inner width), `w` is negative (~`-21 px`) on the suggested row, collapsing the purpose column and pushing `"Suggested for left hand"` off the right edge. Lines 208-220 also paint selection/hover fill *after* the text labels, washing over them instead of behind them.

10. **[Medium | UI/UX] Rolling audio dock remains visible and active below the Finder on Quick Palette**
    - **Locations:** `crates/clip-workbench/src/workbench/update.rs:173-201`, `crates/clip-workbench/src/workbench/header.rs:229`, `crates/clip-workbench/src/workbench/viewers.rs:47-57`, `crates/clip-workbench/src/workbench/shortcuts.rs:5-8`
    - **Mechanism & Impact:** Opening Finder (`Ctrl+K`) hides the top `ScreenMirrorWidget`, but `update.rs:173` does not hide `rolling_audio_strip_panel` (`min_size(100.0)`), and `retire_hidden_rolling_audio` does not stop playback while Finder is open. The dock steals vertical space from Finder results (especially at 400 px min height) and stays clickable while `shortcuts.rs:5-8` disables its keyboard shortcuts.

11. **[Medium | UI/UX] `view::grid` puts its vertical scrollbar offscreen on horizontally-scrolled tables**
    - **Locations:** `crates/clip-workbench/src/tools/view.rs:240-275`
    - **Mechanism & Impact:** `view::grid` (Data Table, SQLite, Developer Generate) nests `ScrollArea::vertical().id_salt("records")` inside `ScrollArea::horizontal().id_salt("columns")` at the full expanded table width (`ui.set_width(...)`). Whenever columns exceed the viewport width, the vertical scrollbar sits offscreen at the far right edge of the table.

12. **[Medium | Correctness & UI/UX] `Sketch` has no stroke undo/redo and silently drops single-point dot strokes**
    - **Locations:** `crates/clip-workbench/src/tools/sketch.rs:10-62`, `crates/clip-workbench/src/tools/mod.rs:532-542`
    - **Mechanism & Impact:** Multi-stroke sketching provides only `"Clear drawing"` with no undo-last-stroke button or `Ctrl+Z`/`Ctrl+Y`. Furthermore, `Sense::drag()`, `Shape::line` (line 39), and `line.windows(2)` (line 51) ignore 1-point dot strokes (`i`, `j`, `!`, `?`, `:`, `÷`) while `drag_started()` still appends the 1-point `Vec` to `self.strokes`, hiding the `"Draw here"` placeholder even though nothing rendered.

13. **[Low | UI/UX] `view::value_slider` lacks shared reset-to-default ergonomics**
    - **Locations:** `crates/clip-workbench/src/tools/view.rs:21-29`
    - **Mechanism & Impact:** Unlike `clip_ui::sliders::render_context_slider` and `optics/bench/controls.rs`, `view::value_slider` wraps `egui::Slider` with no default value or double-click/middle-click reset, leaving sliders across `live_audio`, `multisample`, `midi_monitor`, `art/extra/lighting`, and `science/{waves,chemistry}` without consistent reset ergonomics.

14. **[Low | Correctness / UI/UX] Shortcut conflicts with `Shift+Tab`, open popups, and focused header controls**
    - **Locations:** `crates/clip-workbench/src/workbench/shortcuts.rs:175-178, 251-270`, `crates/clip-workbench/src/tools/finder.rs:134-136`
    - **Mechanism & Impact:**
      - `shortcuts.rs:175-178` checks `Key::Tab` without checking `modifiers.is_none()` or `ctx.egui_wants_keyboard_input()`, so `Shift+Tab` in an empty Palette search jumps to `NodeMachine`.
      - `handle_palette_nav_and_execution` (`shortcuts.rs:251-270`) does not check `!egui::Popup::is_any_open(ctx)` or non-search widget focus, so `ArrowUp`/`ArrowDown`/`Enter` inside a header overflow menu or tabbed header button simultaneously navigates/executes the Palette behind it. Similarly `finder.rs:134-136` triggers on `Enter` even with modifiers or focused header controls.

15. **[Low | Correctness] Modal prompt/loading overlays do not gate `Tools::poll_files`**
    - **Locations:** `crates/clip-workbench/src/workbench/update.rs:65-66, 155-159`, `crates/clip-workbench/src/workbench/viewers.rs:85-100`
    - **Mechanism & Impact:** `render_modal_viewers` suspends tools for `in_app_prompt`, `image_load_job`, `office_load_job`, `text_load_job`, and `viewer`, but `logic()` only gates `poll_files` on `self.viewer.is_none()`, allowing file drops to route to hidden tools under those other modal states.

16. **[Low | UI/UX] `Enter` in Character lookup search is ignored while background search is pending**
    - **Locations:** `crates/clip-workbench/src/tools/mod.rs:448-455`
    - **Mechanism & Impact:** Pressing `Enter` right after typing in `glyph_search` while `self.pending.is_some()` drops focus and silently does nothing instead of selecting the top match once ready.

---

## 2. Science & Optics Workbench (excluding Speakers)

1. **[High | Correctness] `format_unit` index-out-of-bounds panic on values `< 1e-15`, `>= 1e18`, `Inf`, or `NaN`**
   - **Locations:** `crates/clip-workbench/src/tools/science.rs:164-170`
   - **Mechanism & Impact:** `exponent = ((value.abs().log10() / 3.).floor() as i32).clamp(-15, 15)` clamps the thousand-power exponent to `-15..=15` instead of `-5..=5`, then indexes the 11-element prefix table (`"f"`..`"P"`) at `(exponent + 5) as usize`. Values `< 1e-15` (underflow), `>= 1e18`, or `Inf` (`exponent = 15`, index `20`) panic. Triggered in `Waves` (e.g., Period `1 fs`, Vacuum + `1 fHz`, or Doppler with low `Custom` speed `c`).

2. **[High | Correctness] Out-of-bounds pixel panic hovering the top edge of a flipped Optics Plate preview**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/preview.rs:498-506`
   - **Mechanism & Impact:** `v = ((ptr.y - plate.top()) / plate.height()).clamp(0., 0.999999)`. When `self.flip` is true and `ptr.y == plate.top()` (accepted by `Rect::contains`), `v = 1.0 - 0.0 = 1.0`, yielding `py = (v * h as f32) as u32 == h`, panicking in `frame.pixels.get_pixel(px, py)`.

3. **[High | Correctness] Doppler `source`/`observer` speeds are not clamped when wave speed `c` changes**
   - **Locations:** `crates/clip-workbench/src/tools/science/waves/boundary.rs:51-71, 104-109`
   - **Mechanism & Impact:** `DragValue::range(-0.99 * c..=0.99 * c)` only clamps during active slider drags, not when switching media (e.g., `Vacuum` → `Dry air`) or lowering custom `c` below default `self.source = 35.0 m/s`. With `|a| >= 1`, classical `shift()` yields negative frequency or `Inf` (panicking `format_unit`), and relativistic `shift()`/`step` yields `NaN`.

4. **[High | Correctness] `Kind::Grating` omitted from `Part::dispersive()`, collapsing Plate exposure in RGB mode to monochromatic green**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/light.rs:69-79`, `crates/clip-workbench/src/tools/science/optics/bench/plate.rs:332-333`
   - **Mechanism & Impact:** `Part::dispersive()` omits `Kind::Grating`. In `plate::expose`, a grating scene without glass/tint/spectral curves evaluates `spectral = false` and forces `single = Some(546.1)`, so the exposed Plate misses chromatic dispersion even while the canvas renders separated RGB orders.

5. **[High | Correctness] GRIN raytracer returns `true` with ray still inside the block after 180 steps, causing bogus re-entry refraction**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/grin.rs:152, 161, 209-211`, `crates/clip-workbench/src/tools/science/optics/bench/trace.rs:791-795`
   - **Mechanism & Impact:** `step_mm = (thick.min(half * 2.) / 32.).clamp(0.35, 2.0)` with a fixed 180-step cap. For long/thin slabs (e.g., `thick = 200 mm, half = 10 mm`, max reach `112.5 mm < 200 mm`) or TIR trajectories, the loop finishes with `cur_r` inside the block and returns `true` (`path.glass == None`). The next `propagate` step hits the exit wall from inside and runs `trace_grin` again as an air→glass entry followed by `clip_exit`, producing straight interior segments and double Fresnel loss.

6. **[High | Correctness] Oblate conic mirrors (`mirror_conic > 0`) pass rays straight through the drawn outer rim**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/trace.rs:263-275, 314-319, 432`
   - **Mechanism & Impact:** `Part::curv()` enforces `radius >= half + 0.01`, which only guarantees a real conic out to `±half` when `k <= 0`. For `k > 0` (allowed up to `+10`), whenever `|y| >= R / sqrt(1 + k)`, `sag()` clamps the negative discriminant to `0` so the mirror draws to `±half`, while `conic_mirror_hit()` rejects intersections (`<= 1e-12` at line 432), letting rays pass right through the drawn rim.

7. **[Medium | Correctness] `GlassShape::Inequality` 2000 mm ray cutoff, inconsistent `f > g` end-caps, and unreloadable `x_min`/`x_max`**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/custom_glass.rs:237, 306, 314, 485-512, 552`, `crates/clip-workbench/src/tools/science/optics/bench/inspector.rs:737-743`
   - **Mechanism & Impact:**
     - `t_hi = max_t.min(2000.)` skips curves when rays originate >2000 mm away (scene coordinates reach `±10000 mm`).
     - End-caps (`492`) and `outline()` (`306, 314`) use `lo.min(hi)..=hi.max(lo)` while curve hits (`552`) require `lo <= hi + 1e-5`, letting rays enter where `f > g` and fail to exit cleanly.
     - Dragging `x_min > 499.5` in `inspector.rs:737-742` clamps `x_max` to `500.0`, leaving `x_max - x_min < 0.5`, which fails `CustomGlass::valid()` (`>= 0.5`) on JSON reload.

8. **[Medium | Correctness & UI/UX] Anamorphic `Prescription::check` omits horizontal-meridian collision check; `Radius X` reset on cement faces snaps to min radius**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/lens.rs:214-240`, `crates/clip-workbench/src/tools/science/optics/bench/prescription.rs:134, 156-160, 205-216`
   - **Mechanism & Impact:** `Prescription::check` checks `biconic_profile(0., h, p.half).is_none()` but does not check adjacent face overlap (`x_z(i) - x_z(i-1) < 0.01`) along the horizontal (`z`) meridian. In `prescription.rs:209`, `"Radius X"` passes raw `def_r` (`0.0` for cement faces) to `reset_field` instead of `reset_r`, so resetting writes `0.0`, which immediately clamps to `±min_finite_radius(p.half)` and leaves `↺` stuck visible.

9. **[Medium | Correctness] Edlén air temperature/pressure shift ignored by focus readout/snap, Quality/Spots, Ghosts, Optimize/Tolerances, and cemented layers 2–3**
   - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:153, 1168`, `imaging/spots.rs:160`, `imaging/ghosts.rs:144`, `imaging/study/search.rs:18`, `lens.rs:191-199` (with `project.rs:64-84`)
   - **Mechanism & Impact:** `draw_rays`, `probe`, `paraxial`, and `preview` use `project.traced_scene()`, while `system_focus`, `Bench::image` (focus marker & `"Move plate to focus"`), `spots::measure`, `ghosts::paths`, and `search::Metrics::measure` trace raw `&project.scene`. `Prescription::media()` also only applies `p.index_offset` to layer 1 (`p.ior(nm)`), leaving cemented layers 2 and 3 unshifted.

10. **[Medium | Correctness / UI/UX] Exiting ghost isolation via `Esc` or the preview banner leaves `stray.boost` stuck at `100×`**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench.rs:321, 571-573`, `crates/clip-workbench/src/tools/science/optics/bench/imaging/ghosts.rs:97-116, 204-207`
    - **Mechanism & Impact:** Isolating a ghost saves `prior_boost` in temp egui data and sets `stray.boost = 100.`. Clearing isolation via `Esc` or `"Isolated ghost · 100× ×"` sets `stray.only = None` without restoring `prior_boost`, leaving composite renders blown out at `100×` ghost gain.

11. **[Medium | Correctness / UI/UX] Bench keyboard shortcuts mutate the optical train while viewing non-Diagram Full-Field pages**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench.rs:310-391`
    - **Mechanism & Impact:** `handle_shortcuts` runs unconditionally in `toolbar()`. While on `Quality`, `Optimize`, `Tolerances`, or `Ghosts` (diagram hidden), `Delete`/`Backspace`, `Ctrl+D`, `M`, arrows, and `[`/`]` silently delete, duplicate, mute, move, or tilt the selected part.

12. **[Medium | UI/UX] Double-clicking a `GlassShape` contour bulge diamond resets the part's rotation (or camera zoom) before flattening the arc**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:139-151, 561-565, 816-820`
    - **Mechanism & Impact:** Canvas double-click (`139-151`) runs before `self.drag()` / `contour_handle_hit()`, resetting `part.angle` to default (or triggering `camera.fit()` if the diamond is >16 px outside bounds) before flattening the bulge.

13. **[Medium | UI/UX] Probe readout pill covers selected probe's rotation knob; rays/badges paint over HUDs & handles; HUD pills clip at canvas edges**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:197-289, 519-530, 900-910, 1029-1058, 1102-1117, 1796-1810`
    - **Mechanism & Impact:**
      - For a selected vertical `Probe`, the rotation knob at `anchor + (0, -22)` sits behind `draw_probe_readouts`'s opaque pill at `anchor - (w/2, h+10)` drawn afterward (`254` vs `197`).
      - Interactive handles (`197-199`) and Snap/Measure/Placement HUDs (`200-202`) paint before `draw_rays`, `draw_probe_readouts`, and part badges (`203-289`), so rays and badges draw over active HUDs and handles.
      - Measure, Snap, Rotation, and Placement HUDs do not clamp to `s.rect`, clipping at canvas borders.

14. **[Medium | UI/UX] Rotation handle stem line is disconnected/misplaced for `SingleRay` sources and `GlassShape` parts**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:991-996` vs `1404-1416`
    - **Mechanism & Impact:** `Surface::rotation_handle()` places the knob relative to `center` for `Source(SingleRay)` and `shape.bounds().0.y` for `GlassShape`, while `draw_rotation_handle()` only checks `Emission::Point` and draws the stem tip from `-part.half` for both.

15. **[Medium | Correctness / UI/UX] Muted bench components are completely invisible instead of rendered dimmed**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:181-196`
    - **Mechanism & Impact:** `if part.muted { continue; }` skips drawing the part geometry altogether, leaving lines 192-194 (`ink.gamma_multiply(0.32)`) dead code and showing only a floating struck-through badge.

16. **[Medium | UI/UX] `Chart` right-aligned legend overlaps left-aligned title on narrow panes**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/imaging/plots.rs:53-82` (callers: `quality.rs:251, 344, 355`, `film.rs:90`)
    - **Mechanism & Impact:** Title (`rect.top() + 8`) and legend (`rect.top() + 15`) share the top row with no width guard or wrapping, colliding in 3-column `Quality` charts and the 326 px `Thin films` sidebar chart.

17. **[Medium | Correctness] `QualityPanel::show` uses `p.scene[0].half` instead of the active Photo source's `half`**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/imaging/quality.rs:25-26`
    - **Mechanism & Impact:** `Train::build` (`train.rs:132-135`) picks the first unmuted `Emission::Photo` source, while `QualityPanel::show` reads `p.scene[0].half` directly (wrong field height if `scene[0]` is muted/non-Photo, panics if `scene` is empty).

18. **[Medium | Correctness / UX] Optimize/Tolerances (`Variable::list`) includes muted parts and `Probe`s**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/imaging/study/variables.rs:76-95`
    - **Mechanism & Impact:** `Train::build` skips muted parts and `Kind::Probe`, whereas `Variable::list` only excludes `Kind::Source`, exposing no-op variables and enabling them by default in Tolerances.

19. **[Medium | Correctness] Full-Field `Live` preview and `Ghosts` inflate ray budget to 31–81 bands in spectral mode**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/imaging/render.rs:182-191, 225-230`, `imaging/spectral.rs:81`
    - **Mechanism & Impact:** `Spectrum::samples` uses `n = budget.max(self.bands)`. With custom spectra (`31` bands) or `81`-band mode enabled, `Quality::Live` (`budget = 8`) and up to 12 ghost pairs (`budget = 4..=12`) expand to `31` or `81` pupil grid evaluations per channel (up to `2,916` grids on interactive drags).

20. **[Medium | UI/UX] Sliders/fields bypassing `controls.rs` reset helpers lack double-click-to-reset**
    - **Locations:** `optics/bench/inspector.rs:262, 615, 1063, 1143` (`Fresnel` zones, `SlitMask` count, `Diffuser` rays), `imaging/study.rs:115-125, 351-355` (Optimize & Tolerances sliders), `capture.rs:320`, `imaging/film.rs:62-79`, `imaging.rs:121`, `optics/photo.rs:141-150`, `optics.rs:295`, `waves.rs:218, 225`, `waves/tank.rs:167, 180, 183, 244`, `astronomy/map.rs:277`, `chemistry/maps.rs:154, 163`.

21. **[Low | UI/UX] Disabled Plate card hover tooltip never displays in `+ Component` picker**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/picker.rs:367-374, 417-420`
    - **Mechanism & Impact:** `allocate_exact_size(..., Sense::hover())` creates an enabled widget, so `on_disabled_hover_text(...)` never displays.

22. **[Low | Correctness] `Stokes::glass` produces `NaN` (`0.0 / 0.0`) at grazing incidence with matched indices (`ratio == 1.0, cos == 0.0`)**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/light.rs:210-215`
    - **Mechanism & Impact:** `flux = 0.0` and both denominators evaluate to `0.0`, poisoning the Stokes vector with `NaN`.

23. **[Low | Correctness / UI/UX] Context menu `"Flip / invert"` mishandles `Fresnel` and non-Photo `Source`s; focus actions break move groups**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/canvas.rs:971-979, 1247-1252`, `imaging/quality.rs:204-207`
    - **Mechanism & Impact:** `"Flip / invert"` omits `Fresnel` (rotates 180° instead of toggling `negative`) and toggles `negative` on non-Photo `Source`s. `"Move plate to focus"` / `"Focus here"` write `plate.pos` directly instead of calling `move_component`, detaching grouped plates.

24. **[Low | Correctness] `Chart::draw_inner` underflows on empty series and divides by zero on length-1 series**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/imaging/plots.rs:108, 145`
    - **Mechanism & Impact:** `data.len() - 1` panics if empty and gives `0.0 / 0.0 = NaN` if `data.len() == 1`.

25. **[Low | UI/UX] Double-clicking Lens Distortion canvas while zoomed in silently resets `lens.center`**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/photo.rs:213, 254-257`
    - **Mechanism & Impact:** Double-clicking to reset zoom via `self.view.navigate()` also triggers `place_center()`'s `self.lens.center = [0.5; 2]`.

26. **[Low | Correctness / UI/UX] Astronomy `crossings` click can format time as `"24:00"`**
    - **Locations:** `crates/clip-workbench/src/tools/science/astronomy.rs:137-140, 543`
    - **Mechanism & Impact:** `*minute = t` omits `.min(1439.)`, so `1439.5..1440.0` rounds to `1440` and formats `"24:00"`.

27. **[Low | UI/UX] Duplicate spectral editor in Full-Field sidebar & double-spaced units in `reset_field`**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/inspector.rs:95-96` vs `841-843`; `controls.rs:47` with `inspector.rs:374, 383, 1088, 1263`, `imaging/spectral.rs:49`, `imaging/sensor.rs:131, 140, 149, 193, 196, 203, 217`
    - **Mechanism & Impact:** Selecting a spectral part with Full-Field's Spectrum drawer open renders two identical 168 px `SpectralCurve::editor` panels; `reset_field` prepends `" "` to `unit`, double-spacing callers passing leading-space units.

28. **[Low | UI/UX] Per-keystroke undo entries when editing formulas or nudging parts in Optics Bench**
    - **Locations:** `crates/clip-workbench/src/tools/history.rs:10-13`, `crates/clip-workbench/src/tools/science/optics/bench.rs:224`
    - **Mechanism & Impact:** Caused by shared `history()` calling `add_undo` every frame when `!pointer.any_down()`.

29. **[Low | Correctness / Performance] `Preview::clear()` drops cached ONNX DA3 depth map on layout switch or transient error**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/preview.rs:150-157`
    - **Mechanism & Impact:** Clears `self.depth`, forcing full ONNX depth re-inference on the unchanged photo.

30. **[Low | UI/UX] Non-convex `Shape::convex_polygon` used to fill L/M/S cone curves**
    - **Locations:** `crates/clip-workbench/src/tools/science/optics/bench/spectrum.rs:702-709`
    - **Mechanism & Impact:** Bell-shaped cone curves have concave flanks; `convex_polygon` triangulates across concavities, producing slight exterior fill artifacts.

---

## 3. Speakers, Live Audio, MIDI Monitor & Multisample

### Speakers (`crates/clip-workbench/src/tools/science/speakers/`)

1. **[High | Correctness] Front-mounted woofer basket collision check misses panels and folded ducts passing vertically/diagonally through the basket**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/interior/routing.rs:138-159`, `interior.rs:127-135`
   - **Mechanism & Impact:** When `!self.opposed`, `Geometry::obstacles()` only checks endpoint containment in `[0..self.basket] × [top..bottom]` and `edge.separation(line)` against the rear vertical edge `x = self.basket`. Vertical/diagonal panels or 3-leg folded-duct vertical legs with endpoints outside `[top, bottom]` pass straight through the basket without raising a collision fault; horizontal panels near the top/bottom basket faces in front of `x = self.basket` also escape.

2. **[High | Correctness] `Geometry::port_gap()` ignores `self.opposed`, checking folded-duct mouth clearance against front-baffle coordinates**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/interior/routing.rs:71-102, 113`, `speakers.rs:112`
   - **Mechanism & Impact:** `port_gap()` assumes every driver sits on the front baffle with depth `self.basket` (`end.x - r < self.basket`), even when `self.opposed == true` (side-wall drivers centered at `a.center[0]`). On opposed-driver cabinets, valid return mouths near the front baffle are falsely rejected as `"Duct mouth is blocked"` while real side-basket collisions are missed.

3. **[Medium | Correctness / UI/UX] Right/middle-button drags and micro-drags on the interior canvas create degenerate 0-mm panels**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/interior/drawing.rs:72-95, 115-123`
   - **Mechanism & Impact:** Line 72 clears `self.drag` if `!primary_down()` before line 76 handles `response.drag_started()` (`Sense::click_and_drag()` responds to right/middle buttons). Right/middle-dragging or a short twitch-drag inserts a 0-mm panel (`"Panel N · Too short"`), blocking solving and export until deleted.

4. **[Medium | UI/UX] Rear-wall acoustic lining cuts diagonally across `Shape::Wedge2` cabinets**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/interior/drawing.rs:176-201`
   - **Mechanism & Impact:** `Canvas::cabinet()` draws the bent rear wall of `Wedge2` with 65 samples along `s.point([1., i/64.])`, while rear-wall lining (`wall == 5`, line 194) draws a straight line from `[1., 0.]` to `[1., 1.]` straight across the interior.

5. **[Medium | UI/UX] Over-extended 2-bend folded duct reverses its third leg outside the rear wall with misleading leg readouts**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/interior/routing.rs:50-70`, `interior/editor.rs:299-301`, `interior/drawing.rs:208-218`
   - **Mechanism & Impact:** When `bends == 2` and `turn + rise > length`, leg 3 extends backwards in `+X` through the rear wall while `editor.rs:300` displays unsigned `leg.length()` summing above `Total`.

6. **[Low | UI/UX] Negative port length in Target Volume mode protrudes out the front baffle and shows positive lengths in cut list**
   - **Locations:** `crates/clip-workbench/src/tools/science/speakers/design.rs:122-125, 243`, `interior/drawing.rs:208-218`, `geometry.rs:512`
   - **Mechanism & Impact:** Renders outward in front of the baffle (`x < 0`) while `geometry.rs:512` prints `|length|`.

### Live Audio (`crates/clip-workbench/src/tools/live_audio/`)

7. **[Medium | Correctness] Unchecked `position == NULL` dereference in PipeWire real-time audio callback**
   - **Locations:** `crates/clip-workbench/src/tools/live_audio/pipewire.c:31-39`
   - **Mechanism & Impact:** `process(void *data, struct spa_io_position *position)` reads `position->clock.duration` and `position->clock.rate.denom` without `if (!position) return;`. PipeWire permits `position == NULL`, which would segfault the real-time audio thread.

8. **[Medium | UI/UX] Tuner scale inverts below `300 px` and header/tick labels overlap on narrow workbench widths**
   - **Locations:** `crates/clip-workbench/src/tools/live_audio/views/tuner.rs:300-344, 387-408`
   - **Mechanism & Impact:** Centered 17pt frequency header collides with left 48pt note / right cents readouts below `~600 px`; 11 cent tick labels collide below `~540 px`; and `x = r.center().x + c * (r.width() - 300.) / 100.` collapses/inverts the scale at `r.width() <= 300 px`.

9. **[Medium | UI/UX] Fretboard preset recall is only partially reverted by Undo**
   - **Locations:** `crates/clip-workbench/src/tools/live_audio/views/fretboard/library.rs:274-317`, `views/fretboard.rs:119`
   - **Mechanism & Impact:** `recall()` overwrites `{ instrument, frets, left_handed, true_spacing, reference_hz }`, while `bank.undo` is `Undoer<Instrument>` only, leaving the other four fields stuck on the recalled preset after Undo.

10. **[Low | UI/UX] Fretboard `"MIDI off"` toggle silently resets on tab switch**
    - **Locations:** `crates/clip-workbench/src/tools/live_audio/views/fretboard.rs:59-63`, `live_audio.rs:418`
    - **Mechanism & Impact:** `stop_preview()` resets `self.midi = Default::default()`, clearing `self.midi.muted = false` and restarting `Worker::instrument` upon return.

11. **[Low | UI/UX] Pickup string diagram projects connector stem past bridge icon/label for negative distances**
    - **Locations:** `crates/clip-workbench/src/tools/live_audio/views/fretboard/pickup/diagram.rs:91, 94, 132-135`
    - **Mechanism & Impact:** Clamps `.min(1.)` without `.max(0.)`, drawing stems right past `line.right()` over the `"Bridge"` art when `at()` yields a negative distance.

12. **[Low | UI/UX] Inconsistent reset affordances across Live Audio controls**
    - **Locations:** `views/dynamics.rs:52-86`, `views/noise.rs:29-45`, `views/tuner.rs:132, 159-167`, `views/fretboard/pickup/details.rs:121-136`
    - **Mechanism & Impact:** Compressor/Amp-EQ sliders, Noise Cutoff, and Tuner smoothing/stretch controls lack per-slider double-click reset, and Pickup Wiring/Harness has no Reset button.

### MIDI Monitor (`crates/clip-workbench/src/tools/midi_monitor/`)

13. **[Medium | Correctness] Hot-plug connect race silently drops a newly connected port's initial MIDI state and scope lanes**
    - **Locations:** `crates/clip-workbench/src/tools/midi_monitor.rs:161-177, 192-199`, `midi_monitor/input.rs:98-112, 168-176`
    - **Mechanism & Impact:** `refresh()` subscribes `midir` before sending the `Inventory` snapshot; if `poll()` ingests initial packets on a frame before `Inventory` arrives, `self.known.get(id)` is `None != Some(name)`, so line 168 deletes the port and `scope.remove(id)` discards connect-time messages (e.g., MPE RPN 6).

14. **[Medium | UI/UX] Unconditional ~33 FPS repaint loop while MIDI Monitor is open, even when idle or frozen**
    - **Locations:** `crates/clip-workbench/src/tools/midi_monitor.rs:231-241`, `midi_monitor/input.rs:73-75`
    - **Mechanism & Impact:** `Worker::start(selection)` leaves `wake = None`, and `show()` calls `request_repaint_after(Duration::from_millis(30))` unconditionally while open, even with no devices, no traffic, frozen scope, or on static tabs (`Inputs`, `Messages`, `Voices`).

15. **[Low | Correctness] Stale RPN/NRPN Data Entry LSB persists across coarse-only MSB updates, and `CC 96/97` do not update state**
    - **Locations:** `crates/clip-workbench/src/tools/midi_monitor/decoder.rs:104-135, 225-233`
    - **Mechanism & Impact:** Sending coarse-only `CC 6` while the same RPN/NRPN is active keeps the previous `self.data[1]` LSB; `CC 96`/`97` (Data Inc/Dec) format labels without mutating `self.data` or `bend_range`.

### Multisample (`crates/clip-workbench/src/tools/multisample/`)

16. **[Low | Correctness / UI/UX] Enabling `"Loop"` on a 3-frame trimmed region immediately unchecks itself**
    - **Locations:** `crates/clip-workbench/src/tools/multisample/editor.rs:61, 75, 81, 84-88, 118`
    - **Mechanism & Impact:** When `end - start == 3`, clicking `"Loop"` sets `sustain = Some((start + 1, end - 1))` (`b - a == 1`), which line 118 `clamp()` (`a + 1 < b`) immediately resets back to `None`.

---

## 4. Art, Calculator, Calc Extra & Difference

### Art (`crates/clip-workbench/src/tools/art/` & `art.rs`)

1. **[High | Correctness] IC-Light GPU relighting subprocess is not cancelled on tab/mode switch, workbench hide (`suspend`), or image replacement**
   - **Locations:** `crates/clip-workbench/src/tools/art.rs:173-175`, `art/extra.rs:65-97`, `art/extra/images/relight.rs:98-137`
   - **Mechanism & Impact:** `Art::suspend()` clears only `self.displays` without cancelling `relight::Studio.running` (240 s CUDA subprocess). `poll()`/`source_changed()` only run while `Tool::Extra(6)` and `lighting_mode == 0` are active, leaving old subprocesses holding GPU VRAM or retaining stale buffers across tab switches and shared image replacements.

2. **[Medium | Correctness] Relight subprocess failure is silently hidden when stderr ends with a blank line**
   - **Locations:** `crates/clip-workbench/src/tools/art/extra/images/relight/inference.rs:90-94`, `relight.rs:197-199`
   - **Mechanism & Impact:** `err.lines().next_back()` returns `Some("")` when stderr ends with a blank line, and `!self.error.is_empty()` hides the error UI.

3. **[Medium | UI/UX] Relight `Steps` and `Seed` sliders lack a minimum-width clamp and squish/underflow on narrow windows**
   - **Locations:** `crates/clip-workbench/src/tools/art/extra/images/relight.rs:229, 300-325`
   - **Mechanism & Impact:** `Steps` and `Seed` compute `slider_width` without `.max(...)`; at 640 px window width (left pane ~288 px), `Seed` leaves almost no width (or `<= 0`) for the slider track.

4. **[Medium | UI/UX] Palette maker 3-column layout overflows hex/RGB, HSLuv `DragValue`s, and ramp endpoint buttons near `640 px` width**
   - **Locations:** `crates/clip-workbench/src/tools/art/palette.rs:89-91`, `palette/editor.rs:379-388, 404-431`, `palette/picker.rs:143-162`
   - **Mechanism & Impact:** ~200 px columns at 640 px width are narrower than `edit_node` (~265 px), `Picker::field` `H/S/L` (~230 px), and Ramp `"Edit #RRGGBB"` (~230 px), spilling across column boundaries.

5. **[Medium | UI/UX] Color lab A/B swatch row and unclipped Contrast preview text overflow on narrow widths**
   - **Locations:** `crates/clip-workbench/src/tools/art/extra/color.rs:171-203, 257-265`
   - **Mechanism & Impact:** `"A    #245DAA"` exceeds its ~107 px button slot in `ui.columns(2, ...)` at 640 px, pushing button B past the panel edge; 20pt Contrast sample text uses unclipped `ui.painter()` instead of `ui.painter_at(r)`.

6. **[Low | Correctness] Gradients preview cache ignores vertical resize, distorting Bayer dithering**
   - **Locations:** `crates/clip-workbench/src/tools/art/extra/gradient.rs:235-251`
   - **Mechanism & Impact:** Cache key omits `rect.height()`, stretching the 4×4 ordered dither pattern vertically on height changes.

### Calculator (`crates/clip-workbench/src/tools/calculator/` & `calculator.rs`)

7. **[High | Correctness] Definite-integral spot check falsely flags exact zero integrals as `Check::Unstable`**
   - **Locations:** `crates/clip-workbench/src/tools/calculator/check.rs:196-200`, `calculator.rs:61-75, 167-183, 266-272`
   - **Mechanism & Impact:** `else if fine == 0.0 { Check::Unstable }` flags symmetric zero definite integrals (e.g., `integral x, x=-1..1`), replacing agreeing results with `"Review result"`, hiding LaTeX/primary output and Copy, and excluding the row from `#id` / `ans`.

8. **[Medium | Correctness] `Row::reference()` hardcodes Sage (`states[1]`) and omits `"integral"`, breaking `#id` reuse of symbolic results**
   - **Locations:** `crates/clip-workbench/src/tools/calculator.rs:46-60`
   - **Mechanism & Impact:** Falls back to raw CAS source (`derivative(sin(x),x)`) when Sage fails while Woxi/Giac succeeds or when head is `"integral"`, breaking reuse in expressions like `plot #1`.

9. **[Medium | UI/UX] Plot parameter sliders cannot be reset, and Measure mode recomputes 640 AST evaluations per curve every frame**
   - **Locations:** `crates/clip-workbench/src/tools/calculator/plot/measure.rs:24-36, 91-115`, `plot/scale.rs:77-81`
   - **Mechanism & Impact:** `c.params` sliders have `.clamping(Never)` and no reset (`"Reset view"` skips them); with two Measure cursors active, `area()` runs 640 recursive AST evaluations/curve every frame without caching.

10. **[Low | Correctness & UI/UX] Live preview skips Unicode math symbols (`π`, `×`, `÷`, `−`), and Complex plane `Transform` lacks `Enter`-to-apply**
    - **Locations:** `crates/clip-workbench/src/tools/calculator/expression.rs:28-36` vs `39-44`, `panel.rs:310-325`

### Calc Extra (`crates/clip-workbench/src/tools/calc_extra/` & `calc_extra.rs`)

11. **[High | Correctness] Index-out-of-bounds panic when pressing `Delete` while dragging the last handle in CAD Sketch**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/geometry/sketch.rs:61-69, 255-261, 383-385`
    - **Mechanism & Impact:** Pressing `Delete` (or `Clear`) in `sidebar()` removes items without clearing `self.drag`, and `canvas()` -> `pointer()` indexes `self.items[i]` on the same frame, panicking OOB or corrupting the shifted item.

12. **[High | Correctness] `Camera::fit_bounds` collapses scale to `1e-5` when canvas width `< 100 px` or height `< 96 px`**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/geometry.rs:191-200`
    - **Mechanism & Impact:** Negative `(rect.width() - 100.)` or `(rect.height() - 96.)` clamps `self.scale` to `1e-5` (100,000× zoom-out).

13. **[Medium | UI/UX] Voltage divider schematic `TextEdit` inputs overlap wires, resistor bodies, and each other at default/modest widths**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/electronics/divider.rs:91-115, 167`
    - **Mechanism & Impact:** Inside `ui.columns(2, ...)`, `R1`/`R2` overlap resistors below ~890 px window width, and `R2 · Ω` overlaps `Load · Ω` below ~780 px.

14. **[Medium | UI/UX] Electronics Reference E96 8-column grid overlaps index numbers with base values even at default `960 px` window width**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/electronics/reference.rs:60, 107-161`
    - **Mechanism & Impact:** At 640–960 px window widths, 8 cells in `cols[0]` are `35–55 px` wide; the 2-digit index and `cell.center().x + 11.` 3-digit base collide below ~1100 px window width.

15. **[Medium | UI/UX] Electronics Part Markings decoded values overflow unclipped outside their card into the Resistor bands column**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/electronics/markings.rs:54-88`
    - **Mechanism & Impact:** Uses unclipped `ui.painter()` instead of `ui.painter_at(r)` at `left + 190.` without wrapping or truncation.

16. **[Low | UI/UX] Uncertainty active correlation chip fails to highlight when dropdown order is reversed**
    - **Locations:** `crates/clip-workbench/src/tools/calc_extra/uncertainty/sensitivity.rs:239-240, 262-271`
    - **Mechanism & Impact:** `links` normalizes `(a.min(b), a.max(b))`, while highlight check compares raw `*current == [a, b]`.

### Difference (`crates/clip-workbench/src/tools/difference/`)

17. **[Medium | Correctness] Finite-time Lyapunov exponent collapses to `-inf` on any single zero-derivative trajectory point**
    - **Locations:** `crates/clip-workbench/src/tools/difference/linear.rs:35-55`
    - **Mechanism & Impact:** Accumulating `(0.0_f64).ln() = -inf` at any zero central difference poisons the entire average.

18. **[Medium | UI/UX] Parameter `Range` menu silently shifts `p.min` downward when `Step` is increased above `max - min`**
    - **Locations:** `crates/clip-workbench/src/tools/difference/editor.rs:232-248`
    - **Mechanism & Impact:** `DragValue` clamps existing `p.min` on the next frame against `..=p.max - p.step`.

19. **[Low | UI/UX] Difference Undo/Redo lacks keyboard shortcuts and Filter DSP code export lacks an outer scroll container on short windows**
    - **Locations:** `crates/clip-workbench/src/tools/difference/mod.rs:334-347`, `implementation.rs:220-269`

---

## 5. Network, Developer, Hardware & Bits

### Hardware (`crates/clip-workbench/src/tools/hardware/`)

1. **[High | Correctness] Corrupted Colemak-DH keymap**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/keys/layouts.rs:258-281`
   - **Mechanism & Impact:** `LayoutId::ColemakDh` omits `"KeyH" => "M"` and shifts `KeyJ`..`Quote` one key right (`M, N, E, I, O`), duplicating `"H"` and removing `'` completely.

2. **[Medium | Correctness] Keyboard layout persistence races, missing close guard, and unrecoverable corrupt-file state**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/keys.rs:78-119, 194-200`, `keys/layouts.rs:407-410`, `tools/mod.rs:133-164`
   - **Mechanism & Impact:** `init_job` completion overwrites user edits made while subprocess detection ran; `Tools::closing()` skips `writer`; rapid selections start concurrent writes on `STORAGE`; and `save_prefs_at()` calls `JsonFile::read::<Prefs>(path)?` first, permanently blocking saves if `keyboard_tester.json` is malformed on disk.

3. **[Medium | Correctness] System keyboard layout auto-detection edge cases**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/keys/layouts.rs:483-493, 582-587`
   - **Mechanism & Impact:** `XKB_DEFAULT_LAYOUT` is not split on `,` (multi-layout `"us,de"` fails), and `parse_hyprctl_devices` picks the first keyboard entry instead of preferring `"main": true` (power-button / video-bus devices can shadow the real keyboard).

4. **[Medium | Correctness] Live device reader aborts on `EINTR` from `poll()`**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/stream.rs:121-125`
   - **Mechanism & Impact:** `rustix::event::poll(...)?` propagates `EINTR`, terminating active Webcam or HackRF streams on delivered signals.

5. **[Medium | Correctness] V4L2 device busy race on rapid camera restart/retake**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/camera.rs:101-126, 194-216`, `stream.rs:20-24, 78-87`
   - **Mechanism & Impact:** Dropping `Feed` takes up to 150 ms before `ffmpeg` exits, while `Camera::start()` spawns a new `ffmpeg` on `/dev/videoN` immediately (unlike `radio.rs`'s 240 ms cooldown).

6. **[Medium | UI/UX] ISO `Enter` rendered as two split `"Enter"` keycaps with egui ID collision**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/keys/layouts.rs:76-77`, `keys.rs:299, 354`
   - **Mechanism & Impact:** Renders two separate `"Enter"` boxes/dots and calls `ui.interact(r, ui.scope_id().with("Enter"), Sense::hover())` twice per frame with the same ID.

7. **[Medium | UI/UX] Keyboard tester clips vertically on wide/short windows**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/keys.rs:277-281`
   - **Mechanism & Impact:** Sizes keys solely from `available_width()` with no `available_height()` bound or `ScrollArea`, clipping bottom rows and held-key readouts on wide, short windows.

8. **[Low | UI/UX] Toggling `Listen` restarts HackRF capture and wipes the waterfall**
   - **Locations:** `crates/clip-workbench/src/tools/hardware/radio.rs:235-244`

### Bits (`crates/clip-workbench/src/tools/bits/` & `bits.rs`)

9. **[High | Correctness] Synchronous filesystem I/O on the UI thread for custom CRC settings**
   - **Locations:** `crates/clip-workbench/src/tools/bits.rs:661`, `bits/custom.rs:180-232, 254-256`
   - **Mechanism & Impact:** Loads `bit-crc.json` synchronously on first open and runs `create_content_directory` + atomic temp-file write/rename synchronously on the UI thread on *every valid keystroke* in Poly/Init/XOR out.

10. **[Low | UI/UX] Hidden invalid `XOR out` field produces a misleading error beside valid Poly/Init fields**
    - **Locations:** `crates/clip-workbench/src/tools/bits/custom.rs:47-108`

11. **[Low | UI/UX] Custom fixed-point `"New value"` input ignores `Enter`**
    - **Locations:** `crates/clip-workbench/src/tools/bits/details.rs:181-199`

### Developer (`crates/clip-workbench/src/tools/developer/` & `developer.rs`)

12. **[Medium | Correctness] JSON `"Minify"` re-serializes on the UI thread every frame**
    - **Locations:** `crates/clip-workbench/src/tools/developer/structured.rs:170-176`
    - **Mechanism & Impact:** Re-runs `v.to_string()` on every repaint when `self.compact && self.to == 0` on up to 1 MB documents.

13. **[Medium | Correctness] `Generator` simple modes build up to ~1.6 MB of text synchronously on the UI thread**
    - **Locations:** `crates/clip-workbench/src/tools/developer/generator.rs:177-179, 214-226`

14. **[Medium | Correctness] Regex replacement size guard falsely rejects small literal replacements on large matches**
    - **Locations:** `crates/clip-workbench/src/tools/developer/patterns.rs:65-67`
    - **Mechanism & Impact:** `replacement.len().saturating_mul(range.len().max(1)) > 4_000_000` rejects short literal replacements like `"hello"` on 1 MB `.*` matches.

15. **[Low | Correctness] SQLite CSV load ignores cancellation and runs before the 1 s timeout handler**
    - **Locations:** `crates/clip-workbench/src/tools/developer/sql.rs:83-85, 124-162`

16. **[Low | UI/UX] Unclamped negative-width arithmetic and missing Clear affordances**
    - **Locations:** `crates/clip-workbench/src/tools/developer/inspect.rs:297, 370`, `hashes.rs:198-215, 279`, `sql.rs:51-70`

17. **[Low | UI/UX] Frozen Timestamp tab repaints every second even when days/years away**
    - **Locations:** `crates/clip-workbench/src/tools/developer/inspect.rs:198-202`

### Network (`crates/clip-workbench/src/tools/network/`)

18. **[High | Correctness] Shared 3-thread `JOBS` pool starvation & uncancelled network probes on tab switch**
    - **Locations:** `crates/clip-workbench/src/tools/network/mod.rs:33-34, 163-172`, `wake.rs:214-216, 265-272`, `web/http.rs:25, 242`, `web/tls.rs:100-107, 244`
    - **Mechanism & Impact:** `Wake::transmit()` runs 30 s `probe::check_wake()` on `JOBS` (`Pool::External`), and `Wake::leave()` / `Network::suspend()` leave `Wake`, DNS, HTTP (15 s), and TLS (up to 25 s) tasks running with `cancel` ignored, starving all network tools for up to 30 s.

19. **[Medium | Correctness / UI/UX] Idle subprocess polling and unnecessary repaints**
    - **Locations:** `crates/clip-workbench/src/tools/network/mod.rs:193-198`, `links.rs:38-60, 407-432`, `inspect.rs:92-94`
    - **Mechanism & Impact:** `Links::poll()` spawns 4–5 subprocesses every 5 s on static/idle tabs (`Calculators`, `Wake`, stopped `Ping`); `Latency` repaints at 10 Hz even while frozen (`self.frozen.is_some()`); `Connections` repaints at 500 ms for a 2 s `ss` poll.

20. **[Medium | UI/UX] Bufferbloat labels bypass `view::trace_color()`, hurting light-mode contrast**
    - **Locations:** `crates/clip-workbench/src/tools/network/monitor.rs:314-319`

21. **[Low | Correctness] LAN speed runs Download even after Upload fails**
    - **Locations:** `crates/clip-workbench/src/tools/network/lan.rs:47-54`

22. **[Low | UI/UX] HTTP `"Copy text"` ignores `"Format JSON"` toggle**
    - **Locations:** `crates/clip-workbench/src/tools/network/web/http.rs:182-186, 202-207`

23. **[Low | UI/UX] In-place MAC canonicalization mutates active `TextEdit` every frame once valid**
    - **Locations:** `crates/clip-workbench/src/tools/network/wake.rs:554-556`

24. **[Low | UI/UX] Missing filter Clear buttons and unclamped filter widths in Services, Events, and Connections**
    - **Locations:** `crates/clip-workbench/src/tools/network/services.rs:148-152`, `events.rs:77-81`, `inspect.rs:60-64`

---

## 6. Time Tools, Words, Language Extra & Data

### Time Tools (`crates/clip-workbench/src/tools/time_tools.rs` & `time_tools/*`)

1. **[High | UI/UX] Scroll-fighting dynamic height inside outer `ScrollArea` (Calendar & Stopwatch laps)**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools.rs:37-46`, `time_tools/calendar.rs:123`, `time_tools/timers.rs:351`
   - **Mechanism & Impact:** Inside an outer `ScrollArea::vertical()`, `ui.clip_rect().bottom() - ui.cursor().top()` grows as you scroll down (since `cursor.top()` moves upward while `clip_rect.bottom()` stays fixed), expanding the calendar (`214 → 452 px`) or lap table while scrolling toward lower sections.

2. **[Medium | Correctness] Filtering Session Log by an active-only task immediately snaps back**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/log.rs:91-97, 294-311`, `timers.rs:28`
   - **Mechanism & Impact:** `breakdown()` offers filter buttons for `totals()` (which includes running `self.current`), while lines 91-97 clear `self.filter` if `self.entries` has no completed entry for it, flashing `"Completed sessions · 0"` and snapping back on the next 40 ms tick.

3. **[Medium | UI/UX] Countdown inputs and Stopwatch readout overflow/clip at narrow widths (`640–750 px`)**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/timers.rs:113-150, 214, 289-303`, `timers/dial.rs:8`
   - **Mechanism & Impact:** Alongside the `>=152 px` dial in `ui.columns(2, ...)`, Countdown `minutes + seconds` (~143 px) clips `seconds` and Stopwatch 26pt `"00:00:00.00"` (~172 px) clips off the right edge.

4. **[Medium | UI/UX] Session Log rows clip `"Edit"` and `"Remove session"` buttons at narrow widths**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/log.rs:98, 183-210`

5. **[Medium | UI/UX] Calendar non-wrapping headers overlap buttons and 3-month grid crowds weekday headers at `640 px`**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/calendar.rs:53, 62-75, 211-224, 253, 317-329`

6. **[Medium | UI/UX] World Clock row headers overlap `Remove`/`Copy` buttons over date/offset text at `640 px`**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/world.rs:185-216`

7. **[Medium | UI/UX] Timecode rate table clips `Error` and `Copy` columns without horizontal scroll (`640–780 px`)**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/frames.rs:165, 316-337`

8. **[Low | Correctness] Alert-bar timer dismissals are silently unsaved after a prior storage error**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/timers/schedule.rs:198-205`, `timers.rs:178, 199, 218-224`

9. **[Low | Correctness] Elapsed-time `DragValue` shifts frames on unmodified values in `Down`/`Up` rounding modes**
   - **Locations:** `crates/clip-workbench/src/tools/time_tools/frames.rs:238-264`

### Words (`crates/clip-workbench/src/tools/words.rs` & `words/*`)

10. **[Medium | Correctness] Open-syllable words (empty coda) always return zero near rhymes**
    - **Locations:** `crates/clip-workbench/src/tools/words/rhymes.rs:84-95, 182-247`, `words.rs:361`
    - **Mechanism & Impact:** 4,221 `words.db.zst` entries (`day`, `sky`, `blue`, `see`, `go`) have `coda == ""`, which fails `!coda.is_empty()` and substitution lookups, producing `"Near rhymes 0"`.

11. **[Medium | UI/UX] Uncapped, unvirtualized rhyme buttons laid out every frame**
    - **Locations:** `crates/clip-workbench/src/tools/words.rs:364-401`, `words/rhymes.rs:131-134`
    - **Mechanism & Impact:** Renders 2,000–3,000+ individual `egui::Button`s inside a non-virtualized `horizontal_wrapped` on every frame for common words like `"night"`, `"in"`, or `"run"`.

12. **[Medium | Correctness] Continuous focus stealing when clipboard state is unloaded**
    - **Locations:** `crates/clip-workbench/src/tools/words.rs:76-82, 152-154`
    - **Mechanism & Impact:** When `slots` is `None` (daemon unavailable), `self.initialized` stays `false`, calling `field.request_focus()` on every frame until the user edits text.

13. **[Low | Correctness] Suggestion pre-filter mixes UTF-8 byte lengths with character edit-distance limit**
    - **Locations:** `crates/clip-workbench/src/tools/words/lookup.rs:152-156`

### Language Extra (`crates/clip-workbench/src/tools/language_extra.rs` & `language_extra/*`)

14. **[High | Correctness] Pack-listing failure permanently locks the Translate tab with no retry or setup UI**
    - **Locations:** `crates/clip-workbench/src/tools/language_extra/translation.rs:149-159`
    - **Mechanism & Impact:** `self.packs.get(ui, false, (), list)` caches `Err(...)` forever under key `()` and returns early before rendering `setup(ui)` or `"Refresh packs"`.

15. **[Medium | UI/UX] Unicode Normalization rows overlap `Copy`/`Apply` buttons over description/byte-count at `< 860 px` widths**
    - **Locations:** `crates/clip-workbench/src/tools/language_extra/analysis.rs:473, 497-515`

16. **[Low | UI/UX] Lossy `NFKC`/`NFKD` `Apply` has no revert/undo control and bypasses `char_limit(16384)`**
    - **Locations:** `crates/clip-workbench/src/tools/language_extra/analysis.rs:519-521`

### Data (`crates/clip-workbench/src/tools/data.rs` & `data/*`)

17. **[Medium | Correctness] Leading blank line breaks TSV and semicolon delimiter detection**
    - **Locations:** `crates/clip-workbench/src/tools/data.rs:23-30`
    - **Mechanism & Impact:** Only inspects `text.lines().next()`, defaulting to `b','` if line 1 is blank even though `csv::Reader` skips blank lines afterward.

18. **[Medium | UI/UX] Heatmap legend contradicts cell coloring and overflows at `640 px` width**
    - **Locations:** `crates/clip-workbench/src/tools/data/charts.rs:373-389, 412-425, 446`
    - **Mechanism & Impact:** Legend reads `"Gray cells have no numeric value"`, while missing cells are unshaded `"—"` and numeric midpoints (`t = 0.5`) are solid gray (`from_gray(62)`).

19. **[Medium | Correctness] Uncached per-frame full-table reparsing/sorting on UI thread**
    - **Locations:** `crates/clip-workbench/src/tools/data.rs:162-168`, `data/charts.rs:92-103, 260-283, 366-371`
    - **Mechanism & Impact:** Preview filter matching, statistics, distribution binning, and heatmap bounds reparse/sort up to 20k rows / 250k cells on every frame.

20. **[Low | Correctness] Linear fit overflows `(x - mean)^3` to `NaN` at large X scales (`|x - mean| > ~1e103`)**
    - **Locations:** `crates/clip-workbench/src/tools/data/stats.rs:54, 67`

21. **[Low | UI/UX] Fixed `{:+.6}` equation formatting hides small coefficients and `Predict at X` does not adapt to data scale**
    - **Locations:** `crates/clip-workbench/src/tools/data/charts.rs:189-206`, `data.rs:96`

22. **[Low | UI/UX] Plot minimum height floor (`150 px`) overridden or omitted on short windows**
    - **Locations:** `crates/clip-workbench/src/tools/data/charts.rs:146, 231, 290`, `data.rs:447`
