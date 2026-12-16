# Optical Bench UI/UX Overhaul Task List

Workspace: `/home/vcarlson/little-screen-clip` (`crates/clip-workbench/src/tools/science/optics/`)

## Phase 1 — Core Bench Manipulation & Feel

- [x] **OB-1: Visual component picker with mini-ray previews**
  - Files: `bench/picker.rs`, `bench.rs`, `bench/canvas.rs`
  - Replace text `+ Component` menu with a searchable, 4-category visual Component Palette (`Imaging`, `Light & color`, `Polarization`, `Branching`).
  - Paint mini-schematics with rays for all 19 `Kind` variants, concise subtitles, disabled-reason tooltips (e.g., duplicate `Plate`), click-to-insert, and armed click-to-place on canvas (`Esc` cancels, pointer ghost preview).
  - Tests: catalog coverage across all 19 `Kind`s + headless `egui::Context` render smoke test.

- [x] **OB-2: On-canvas rotation (`Shift+drag` & tip handle) with 10°/45° snapping (`Ctrl` bypass)**
  - Files: `bench.rs`, `bench/canvas.rs`
  - Add `Shift+drag` rotation anywhere on a component plus a protruding rotation knob past the top tip of the selected component.
  - Snap angles to multiples of 10° with magnetic detents at ±45° / ±135°; bypass snapping while `Ctrl` (or `Command`) is held.
  - Draw protractor arc HUD, 10° reference ticks, and angle pill during rotation; update canvas hint bar.
  - Tests: angle normalization and `snap_angle` (10° grid, 45°/135° detents, ±180° wrap, `Ctrl` bypass).

- [x] **OB-3: Focal-point & optical-axis magnetic snapping + focal markers**
  - Files: `bench/snap.rs`, `bench.rs`, `bench/canvas.rs`
  - Compute per-component focal points (`Thin`, `Mirror`, symmetric `Thick` lensmaker, and prescription `Thick` paraxial ray-trace) plus combined system focus.
  - Draw `F` / `F'` ticks along component axes on canvas; magnetically snap dragged components to system focus, component `F`/`F'`, `Y = 0` axis, and neighbor `X`/`Y` (`Ctrl` bypasses) with snap ring & alignment guide HUD.
  - Tests: focal-point calculations (`Thin`, `Mirror`, `Thick` symmetric & prescription) and magnetic snap vs `Ctrl` bypass.

- [x] **OB-4: Double-click / label / hover reset-to-default on sliders and fields**
  - Files: `bench/controls.rs`, `bench/inspector.rs`, `bench/prescription.rs`, `bench/imaging.rs`, `bench/imaging/{film,sensor,spectral,ghosts}.rs`
  - Add reusable `reset_field` (double-click label, middle/Alt-click, or subtle inline `↺` when modified — preserving DragValue double-click typing) and `reset_slider_*` (double-click to reset).
  - Wire across `inspector.rs` using `Part::new` defaults plus `imaging.rs`, `film.rs`, `sensor.rs`, `spectral.rs`, `ghosts.rs`, and `prescription.rs`.
  - Tests: canonical defaults check + headless interaction test for slider double-click and label double-click reset.

- [ ] **OB-5: Canvas ergonomics, camera fixes, aperture/focal handles, mute/bypass, context menu & shortcuts**
  - Files: `bench/trace.rs`, `bench/project.rs`, `bench/imaging/train.rs`, `bench/canvas.rs`, `bench.rs`, `bench/inspector.rs`
  - Preserve camera across Undo/Redo; restrict double-click-to-fit to empty space (double-clicking a part resets its tilt); offset `Duplicate` along `+X` instead of `+Y`.
  - Add `#[serde(default)] muted: bool` bypass toggle on `Part` (transparent in ray trace & full-field train, dimmed/dashed drawing).
  - Add bottom aperture drag handle (`half`), `Thin` lens `F'` focal-length drag handle (`focal`), hover highlight/cursor/tooltip, `(X, Y) mm` cursor footer, `Alt+drag` tape measure, right-click component context menu, and keyboard shortcuts (`Backspace`, `Ctrl+D`, `Tab`/`Shift+Tab`, `Arrows`, `[`/`]`, `F`, `M`, `Esc`).
  - Tests: muted transparency in trace & train, legacy JSON decode compatibility, and `Duplicate` X-offset behavior.

## Phase 2 — Navigation, Train Strip & Pickers

- [ ] **OB-6: Toolbar declutter, Full-Field clarity & optical train strip**
  - Files: `bench.rs`, `bench/inspector.rs`, `bench/imaging.rs`
  - Organize primary actions vs Full-Field workspace tabs (`Bench`, `Image quality`, `Optimize`, `Tolerances`, `Ghosts`) and move `Camera` / `Spectrum` / `Pupil & bokeh` / `Thin films` into collapsible sidebar drawers with active-state indicator dots.
  - Add inline recovery actions (`Select offending component`, `Switch to Section`) when Full-Field validation fails.
  - Replace hidden `ComboBox` with an always-visible wrapped **Optical Train Strip** of chips showing mute/group badges.
  - Tests: headless `Bench::show` smoke test across Section and Full-Field pages.

- [ ] **OB-7: Searchable 53-layout preset browser & project controls polish**
  - Files: `bench/preset_browser.rs`, `bench.rs`, `bench/presets.rs`, `bench/project.rs`
  - Replace 2-level nested hover menu with searchable 53-layout preset browser (category tabs, descriptions, component/Full-Field badges, `"New bench"`, active preset tracking, Section switch notice).
  - Track `loaded_name` for exports, retain decoded project in `pending_replace` with `"Replace anyway"`/`"Dismiss"` on edit conflict, and add loading spinner + dismissible error.
  - Tests: preset search filtering across all 53 presets + `pending_replace` conflict handling.

- [ ] **OB-8: Upgraded glass catalog (Abbe map, sorting, Enter-to-pick) & interactive RGB tint picker**
  - Files: `bench/catalog.rs`, `bench/inspector.rs`
  - Add column headers, `Name` / `n_d` / `ν_d` sort toggles, clear `×` button, `Enter` to select top match, and toggleable interactive Abbe ($n_d$ vs $\nu_d$) scatter picker.
  - Preserve custom `p.light.tint` across standard glass changes (only applying/clearing `AGED` preset automatically; replace magic index `3` with `catalog::AGED`).
  - Upgrade RGB tint with `color_edit_button_srgb`, gel presets, and reset button.
  - Tests: catalog sorting/filtering and custom tint preservation across glass changes.

## Phase 3 — Secondary Panel Polish

- [ ] **OB-9: Lens prescription `Flat (∞)` toggle, curvature safety & non-destructive UX**
  - Files: `bench/prescription.rs`, `bench/lens.rs`
  - Add per-surface `"Flat (∞)"` checkbox, clamp finite radius drag outside degenerate tiny-radius failure (`|R| >= half + 1`), add `"±"` sign-flip button, `"Reset asphere"` + conic hint, and non-destructive `"Symmetric"` toggle preserving last prescription.
  - Tests: `Flat` toggle and `±` flip keep `lens.check(p)` valid.

- [ ] **OB-10: Plate preview PNG export, zoom readout, 1:1 view, spinners & row pinning**
  - Files: `bench/preview.rs`, `bench.rs`
  - Add `"Save PNG"` export via `ToolExport`, `{zoom}%` readout, `"1:1"` native pixel zoom button, live hover pixel `(x, y)` / `RGB` inspector, animated `spinner()` on background jobs, hover-to-trace-row across all compare modes with click/Shift-click row pinning, quick `"Flip plate"` hint, and clickable `"Isolated ghost"` warning badge.
  - Tests: RGBA image extraction matches exposure dimensions.

- [ ] **OB-11: Non-wiping Optimize/Tolerances study & interactive tolerance histogram**
  - Files: `bench/imaging/study.rs`, `bench.rs`
  - Preserve checked variables, extents, and options across edits and `Optimize ↔ Tolerances` switches (only invalidating stale results); add `"All"`/`"None"` toggles and nominal value readouts.
  - Add spinner + progress bar + live best merit, `%` delta indicators, interactive click/drag histogram to set `Pass below`, and re-enable the Study split divider.
  - Tests: study selections and options survive project tweaks and tab switches.

- [ ] **OB-12: Non-flickering Image Quality plots, series legends & Airy/enlarged spot view**
  - Files: `bench/imaging/plots.rs`, `bench/imaging/quality.rs`
  - Add named series legends and tooltip series names + adaptive Y-tick formatting to `Chart::draw`.
  - Keep previous `QualityPanel` results visible (with subtle `"Updating…"` spinner) during recomputation; overlay Airy disk circle on spots and support click-to-enlarge spot inspector; guard Through-focus chart against accidental drag-release refocus.
  - Tests: adaptive Y-tick formatting + `QualityPanel` retaining stale data while a job is pending.

- [ ] **OB-13: Ghosts, Spectrum curve, Sensor stages, Bokeh silhouette & zoomable CPL capture**
  - Files: `bench/imaging/{ghosts,film,spectral,sensor}.rs`, `bench/imaging.rs`, `bench/capture.rs`, `bench.rs`
  - **Ghosts**: save/restore `prior_boost` when toggling isolation, label paths with component names, add field-angle slider.
  - **Thin films**: active preset highlight, `s`/`p` chart legend, `"Apply to all glass"` button.
  - **Spectrum**: interpolate fast curve drags across bins, add wavelength ticks & 0/50/100% grid, filter curve presets, CCT color swatch, and custom-curve badge in `inspector::tint`.
  - **Sensor**: collapsible groups, disable inactive Demosaic/WB/Matrix in `Raw`/`Mosaic`/`Linear`, label R/G/B WB fields, surface `"Reset color"`, show dynamic-range readout.
  - **Pupil & bokeh**: live painted aperture silhouette.
  - **CPL capture**: `Esc` exit, zoomable/pannable viewport, active `0°/45°/90°/135°` highlight, slot clear/swap, and solved-view PNG export.
  - Tests: ghost boost save/restore, spectral bin interpolation, and sensor stage activity logic.
