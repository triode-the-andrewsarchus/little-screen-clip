# Optical Bench New Components Task List

Workspace: `/home/vcarlson/little-screen-clip` (`crates/clip-workbench/src/tools/science/optics/`)

## Phase 1 — Scattering, Mirrors, Filters & Masks

- [x] **OC-1: Diffuser / frosted ground glass (scattering screen)**
  - Files: `bench/trace.rs`, `bench/light.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/snap.rs`, `bench/presets.rs`, `bench/plate.rs`
  - Add `Kind::Diffuser` scattering transmitted rays into configurable angular spread (`diffuser_spread`), fan count (`diffuser_rays`), and transmission (`diffuser_transmission`) with Gaussian angular weighting and partial depolarization.
  - Render frosted bar on canvas, schematic in picker, quick inspector presets (`Mist 8°`, `Frosted 25°`, `Softbox 65°`), and `"Frosted diffuser"` preset.
  - Tests: energy conservation, spread scaling, partial depolarization, and single-ray plate diffusion.

- [x] **OC-2: Conic & parabolic mirrors**
  - Files: `bench/trace.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/presets.rs`
  - Add `mirror_conic` (`-10.0..=10.0`, default `0.0`) on `Part`, exact quadratic ray-conic vertex-sheet intersection in `Part::conic_mirror_hit`, conic sag curve rendering, quick presets (`Sphere (0)`, `Parabola (−1)`, `Ellipse (−0.5)`, `Hyperbola (−2)`), and `"Parabolic mirror"` preset.
  - Tests: parabolic mirror (`k = -1`) focuses both paraxial and marginal collimated rays at `pos.x - R/2` with zero spherical aberration.

- [ ] **OC-3: Graduated ND & split-color gel filter**
  - Files: `bench/trace.rs`, `bench/light.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/presets.rs`, `bench/plate.rs`
  - Extend `Kind::Filter` with vertical spatial gradient fields (`filter_grad`, `filter_tint_b`, `filter_density_a`, `filter_density_b`), `Part::filter_transmission(h, nm)` used by both Section and Full-Field `oblique_filter`, gradient bar rendering, inspector presets (`Grad ND 3-stop`, `Warm -> Cool gel`, `Cyan -> Magenta`), and `"Graduated ND & gel"` preset.
  - Tests: spatial variation across top/bottom rays in Section and Full-Field modes.

- [ ] **OC-4: Parametric Multi-Slit Mask / Gobo / Ronchi ruling**
  - Files: `bench/trace.rs`, `bench/imaging/train.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/snap.rs`, `bench/presets.rs`, `bench/imaging/tests.rs`
  - Add `Kind::SlitMask` with `slit_count`, `slit_duty`, and `slit_invert` across both Section raytrace and Full-Field 3D `Train`.
  - Render slotted bars on canvas, picker schematic, inspector presets (`Single slit`, `Double slit`, `5-bar gobo`, `Ronchi 16`), and `"Multi-slit gobo"` preset.
  - Tests: slit/bar transmission/blocking + invert toggle, and Full-Field image modulation.

## Phase 2 — Advanced Physical Optics & Prisms

- [ ] **OC-5: GRIN (gradient-index) glass & mirage medium**
  - Files: `bench/grin.rs`, `bench.rs`, `bench/trace.rs`, `bench/light.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/presets.rs`
  - Add `Kind::Grin` (`ParabolicY`, `LinearY`, `Radial`) traced via RK4 eikonal integration (`dr/dtau = p`, `dp/dtau = n * grad_n`) with entry/exit Fresnel refraction and TIR handling, plus `"GRIN mirage & lens"` preset.
  - Tests: parabolic GRIN convergence toward optical axis and linear mirage bending toward higher index.

- [ ] **OC-6: Stepped Fresnel lens**
  - Files: `bench/trace.rs`, `bench/light.rs`, `bench/project.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/snap.rs`, `bench/presets.rs`
  - Add `Kind::Fresnel` with discrete sawtooth facets computed from target `focal`, `negative`, reference index, and `fresnel_zones` (`2..=32`), glass dispersion, sawtooth canvas drawing, and `"Stepped Fresnel lens"` preset.
  - Tests: collimated ray convergence toward focus and chromatic dispersion (`blue` bends more than `red`).

- [ ] **OC-7: Corner-cube retroreflector**
  - Files: `bench/trace.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/snap.rs`, `bench/presets.rs`
  - Add `Kind::Retroreflector` modeling 90° dual-bounce orthogonal mirror faces returning rays antiparallel regardless of tilt, with V-mirror canvas rendering, picker card, and `"Corner-cube retroreflector"` preset.
  - Tests: `(out.d + in.d).norm() < 1e-8` across tilt angles.

- [ ] **OC-8: Classic TIR prism & axicon presets in Custom Glass**
  - Files: `bench/custom_glass.rs`, `bench/inspector.rs`, `bench/presets.rs`
  - Add `right_angle_prism()`, `dove_prism()`, `porro_prism()`, and `axicon()` presets to `CustomGlass` and inspector buttons, plus `"Axicon ring beam"` preset.
  - Tests: validity checks, Porro 180° TIR beam reversal, and symmetric axicon beam crossing.

## Phase 3 — Non-Blocking Diagnostics

- [ ] **OC-9: Non-blocking mid-beam Power & Waist Probe (virtual photometer)**
  - Files: `bench/probe.rs`, `bench.rs`, `bench/trace.rs`, `bench/imaging/train.rs`, `bench/canvas.rs`, `bench/inspector.rs`, `bench/picker.rs`, `bench/controls.rs`, `bench/snap.rs`, `bench/presets.rs`
  - Add transparent `Kind::Probe` measuring passing flux (%), beam width, RMS waist, centroid Y, and RGB channel balance at any plane without blocking Section rays or Full-Field imaging, with live on-canvas readout pill and `"Beam waist probe"` preset.
  - Tests: non-blocking invariance, tight waist at focus vs expanded width out of focus.
