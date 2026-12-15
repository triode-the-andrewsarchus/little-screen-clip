# UI Overhaul Pass 2 — Task List

Systematic Pass 2 overhaul on `ui-overhaul`, targeting **bad loading behavior / layout shifts**, **wasted space**, and **AI-isms / design-system bypasses** across `clip-ui`, `clip-studios`, `clip-workbench`, and `clip-file-manager`.

Every transient loading indicator uses `clip_ui::ui_ext::{debounced_busy, loading_slot, loading_slot_sized, loading_icon_slot, LOADING_SHOW_DELAY_SECS}` (`180 ms` delay) and either reserves fixed geometry or renders as an overlay (`StatusToast` / anchored `Area`) so fast operations never flash or shift sibling controls. Each item below is scoped as its own commit.

---

## Pass 4A — Shared Primitives & Modals

- [x] **A1** (`fa11ff76`): Add debounced fixed-slot loading (`LOADING_SHOW_DELAY_SECS`, `debounced_busy`, `loading_slot`, `loading_slot_sized`, `loading_icon_slot`) and non-layout-shifting `StatusToast` overlay primitives in `crates/clip-ui/src/ui_ext.rs`.
- [x] **A2** (`b22753cf`): Stabilize `zoom_control_bar` percentage readout width, `selectable_text_row` padding wrap math, and `StudioShell::render_footer_with_center` toast side-width invariance in `crates/clip-ui/src/ui_ext.rs` and `crates/clip-studios/src/shell/studio_shell.rs`.
- [x] **A3** (`82e8bd53`): Deduplicate and debounce `SplitCompareView` processing badges across `crates/clip-studios/src/shell/split_compare.rs`, `crates/clip-studios/src/image_preview/tools/creative_fx/viewport.rs`, and `crates/clip-studios/src/image_preview/tools/film_look/studio.rs`.
- [x] **A4** (`d3bc55e1`): Unify remaining 6 ad-hoc modals onto shared `clip-ui` modal chrome (`modal_window_frame`, `modal_header`, right-aligned `ButtonRole` footers, Escape dismissal) across `crates/clip-studios/src/text_editor.rs`, `crates/clip-studios/src/audio_preview/export.rs`, `crates/clip-studios/src/audio_preview/tools/stem_separation.rs`, `crates/clip-workbench/src/workbench/viewers.rs`, `crates/clip-workbench/src/canvas/panels.rs`, and `crates/clip-file-manager/src/file_manager/ui/video.rs`.

---

## Pass 4B — Loading Behavior & Layout Shifts

- [x] **B1 — File Manager status bar (`file_manager_status`) viewport bounce**:
  - `crates/clip-file-manager/src/file_manager/ui.rs`, `edit_ui.rs`, `transfers/ui.rs`, `app.rs`.
  - Remove conditional bottom panel bounce for transient busy/toast states (`filesystem_busy`, `fuse_mounts.busy`, `mounts.busy`, `last_active`, `directory.skipped > 0`, `edit_busy`, `import`).
  - Route transient busy indicators through a debounced fixed slot in `file_manager_summary` (`app.rs`), and render actionable errors / active transfers / reports as floating anchored overlays above `file_manager_summary` without shifting browser geometry or hiding mutation reports.

- [x] **B2 — File Manager live search header height & maintenance confirmations**:
  - `crates/clip-file-manager/src/file_manager/search/ui.rs`, `search/columns_ui.rs`, `search/settings.rs`.
  - Reserve one compact status row under the search box so `file_manager_header` height stays constant across typing / searching / result counts; debounce search spinners; compact `search/settings.rs` confirmation rows.

- [x] **B3 — File Manager inline spinners & gallery control stability**:
  - `crates/clip-file-manager/src/file_manager/ui/list.rs`, `midi_strip/transport.rs`, `app.rs`, `transfers/ui.rs`, `shelf/view.rs`, `ui/gallery/controls.rs`, `ui/gallery/globe.rs`.
  - Replace unreserved inline spinners (MIDI synthesis/copy, `file_manager_summary`, Trash dialog, Shelf header, Gallery similarity search pill, Globe GPS scan) with debounced fixed slots or overlay toasts.

- [x] **B4 — File Manager viewer loading, error, and archive banners**:
  - `crates/clip-file-manager/src/file_manager/viewers.rs`, `viewers/chrome.rs`, `viewers/gallery.rs`.
  - Center and debounce viewer loading (`self.session.is_none()`); render active viewer errors, archive snapshot notice, and gallery status notices via overlay/reserved chrome so studios never jump.

- [x] **B5 — File Manager scroll momentum & empty states**:
  - `crates/clip-file-manager/src/file_manager/ui.rs`, `ui/columns.rs`, `ui/gallery.rs`, `ui/list.rs`, `app.rs`.
  - Avoid resetting unrelated scroll state where `State::default()` wipes momentum prematurely (preserving existing scroll-restoration invariants); anchor top visible item when dragging Masonry thumbnail slider; replace inline empty labels and bare `Closing...` with centered `empty_state` + early returns.

- [x] **B6 — Workbench Quick Palette loading & action stability**:
  - `crates/clip-workbench/src/workbench/update.rs`, `workbench/background.rs`.
  - Remove top `"Preparing actions…"` bounce row; retain prior `palette_ops` during a 180 ms debounce; lock `"View …"` / `"Opening …"` widths via `equal_button_width`; replace transient `Panel::bottom("daemon_mutation_progress")` with overlay/footer slot; stop shifting selected row right by 24 px with conditional `Icon::Play`.

- [x] **B7 — Workbench header, viewers, overlays, rolling audio, canvas, script editor, prompt & footer**:
  - `crates/clip-workbench/src/workbench/{header,viewers,rolling_editor}.rs`, `rolling_audio_strip.rs`, `lib.rs`, `canvas/panels.rs`, `script_editor.rs`.
  - Stabilize conditional header status row, prevent full-window blankout on viewer open, deduplicate colliding `RIGHT_TOP` foreground overlays, stabilize rolling audio strip wrap & button widths, move `PromptApp` feedback off top injection, keep persistent canvas/script status rows and fixed footer height.

- [x] **B8 — Binary Diff Studio layout stability**:
  - `crates/clip-studios/src/binary_diff_view/{chrome,navigation}.rs`.
  - Fix +58 px byte-hover footer jump; eliminate deferred toolbar/minimap/sidebar pop-in; move search match count and navigation buttons to the right of `TextEdit`.

- [x] **B9 — Audio Studio loading & layout stability**:
  - `crates/clip-studios/src/audio_preview/{layout,selection}.rs`, `tools/inspect/studio.rs`, `tools/{stem_separation,hf_analysis,channel_tools,digital_decode}.rs`.
  - Move inline toast row out from between header and tabs (`StatusToast` overlay); stabilize Inspect transient slider, multi-slice bar, and tool conditional rows / dynamic label widths.

- [x] **B10 — Image Studio loading & sidebar stability**:
  - `crates/clip-studios/src/image_preview/{studio,save}.rs`, `tools/{palette,decorrelation_stretch,document_unwarp/mod,depth_map,redact/ui,resize/studio,ocr,creative_fx/masks,convert/studio}.rs`.
  - Move text-copy spinner above header to debounced header/overlay slot; avoid blanking image during save snapshots; reserve debounced `loading_slot` geometry in sidebar tools.

- [x] **B11 — Diff View, 3D Model View & MIDI View loading stability**:
  - `crates/clip-studios/src/diff_view/{studio,image_view}.rs`, `model3d_view.rs`, `midi_view/studio.rs`.
  - Keep previous diff visible during Tolerance drag (drop modal wipe and fake looping progress bar); keep 3D toolbar/footer mounted during load with stable button widths; stabilize MIDI transport & selection bar widths.

- [x] **B12 — Text, Diagram & PDF Editor loading stability**:
  - `crates/clip-studios/src/{text_editor,text_editor_wave,text_editor_wireviz,text_editor_drawing,diagram_preview}.rs`, `text_editor/mermaid.rs`, `text_editor_wireviz/canvas.rs`, `text_preview/{search,raw_code}.rs`, `pdf_view/{navigation,studio}.rs`.
  - Retain previous parsed model while re-parsing in WaveDrom/Mermaid/WireViz with a subtle debounced corner pill (no white washout veil); anchor text search nav buttons after input; pre-estimate minimap overflow; stabilize Undo/Redo, Excalidraw controls, PDF Find/OCR spinners, and initial thumbnail aspect.

- [x] **B13 — Specialized Viewers startup, indexing, and loading banners**:
  - `crates/clip-file-manager/src/file_manager/{geography/viewer/assets_panel.rs,terrain_download.rs,constellation/ui/controls.rs,constellation/pack_shelf_ui.rs,database/mod.rs,packets_view/filter_ui.rs,signal_view/session.rs,system/inspector.rs}`.
  - Convert jumping banners (including 5 s pad-height resize in `pack_shelf_ui.rs`) into fixed-slot or overlay indicators.

- [x] **B14 — Specialized Viewers mid-toolbar spinners & edit/re-query wipes**:
  - `crates/clip-file-manager/src/file_manager/{signal_view,packets_view,can_view,vcv_strip,ebook}.rs`, `tags_view/{signal,trace}.rs`, `multisample/mod.rs`, `geography/{viewer/toolbar,finder}.rs`, `container_preview/archive.rs`, `font_strip/viewer.rs`, `eda/spice_schematic.rs`, `can_view/intervals.rs`, `notebook/viewer.rs`, `constellation/pack_shelf_ui.rs`.
  - Reserve debounced loading slots and retain prior rendered content during re-queries.

---

## Pass 4C — Wasted Space & Chrome Consolidation

- [x] **C1 — Remove outer `SPACE_MD` margin wrappers around `StudioShell`**:
  - `crates/clip-studios/src/{model3d_view,splat_view,diff_view/studio,binary_diff_view/chrome,midi_view/studio}.rs`.

- [x] **C2 — Populate empty `StudioShell::render_header` bars & fold stacked toolbars**:
  - [x] C2a (`clip-studios`): fold header controls / zoom / text diff mode / text editor save actions into `StudioShell::render_header` (`model3d_view`, `midi_view`, `diff_view/{studio,text}`, `text_editor`).
  - [x] C2b (`clip-file-manager` document/media/data viewers): `database`, `calendar`, `mail`, `embroidery`, `notebook`, `ebook`, `container_preview/archive`, `multisample`, `gcode`, `font_strip`.
  - [x] C2c (`clip-file-manager` RF/signal/capture viewers): `touchstone_view`, `packets_view`, `flowgraph_view`, `radio_view`, `pulse_view`, `signal_view`, `iq_view`, `tags_view`, `can_view`, `engineering_compare`.

- [x] **C3 — Reclaim Workbench vertical & horizontal space**:
  - Merge brand + tabs + theme toggle onto one compact row in `header.rs`; cap mirror height on compact windows; condense Node Machine toolbar & Script Editor chrome; drop duplicate script edit button; replace `- 20.0` / `- 75.0` width hacks.

- [x] **C4 — Reclaim File Manager browser & preview space**:
  - Gate `"Clear held files"` on active clipboard; compact icon-only `Hidden` toggle; move Shelf `"Add selected"` / `"Capture clipboard"` to header and narrow row label; hide single-photo viewer filmstrip; right-dock `search/ui.rs` buttons (remove `- 320.0`); anchor `similarity_status_hud`; pin `Search settings` Save/Cancel footer; remove duplicate `"Close"` buttons and Masonry double-filename tooltip.

- [x] **C5 — Reclaim Studio & Specialized Viewer space**:
  - [x] C5a (`clip-studios`): condense Audio Inspect/Stems/HF/Digital Decode, Binary Diff header/Blocks pill & 68 px cards, MIDI single-button track solo, Text Preview triple stats, PDF duplicate page counter & inline close button, Subtitle chrome, Image View deduplicated EXIF & Markup no-op Reset removal, Mermaid `show_source: false` & conditional notice boxes.
  - [x] C5b (`clip-file-manager`): `multisample` 145 px bottom void; non-resizable 56%/32% sidebars in `pulse_view`/`flowgraph_view`; Earth empty left sidebar; remaining `- N` layout hacks.

---

## Pass 4D — AI-isms, Unicode-to-SVG, Theme & Widget Cleanup

- [x] **D1 — Clean copy, Debug leaks, engine jargon, fake progress bars & trailing `\n` tooltips**:
  - Strip Rust `Debug` leaks, library/engine jargon, fake looping progress bars, verbose tutorial/disclaimer paragraphs, and trailing `\n` tooltips across `clip-workbench`, `clip-studios`, and `clip-file-manager`.

- [x] **D2 — Replace Unicode UI glyphs with `Icon::*` SVGs or painted swatches**:
  - Convert `×`, `›`, `‹`, `↑`, `↓`, `▸`, `↶`, `↷`, `⇄`, `⟳`, `✦`, `█`, `●`, `■`, `↗` across `clip-workbench`, `clip-studios`, and `clip-file-manager`.

- [ ] **D3 — Fix dark-only hardcoded `Color32` fills bypassing `WorkbenchColors`**:
  - Migrate hardcoded dark surfaces/strokes across `splat_view`, `hf_analysis`, `markup/overlay`, `redact/ui`, `binary_diff_view`, `vcv_strip`, `iq_view/panels`, `system/storage/ui`, `embroidery`, `search/ui`, `ui/music`, `viewers/gallery`, `pdf_view/interaction`, and `clip-ui` (`ui_appearance.rs` / `ui_tabs.rs`).

- [ ] **D4 — Migrate remaining raw widgets & empty states to `clip-ui` primitives**:
  - Migrate remaining raw `ui.button`, `egui::Slider`, `mode_tab_button` boolean toggles, competing `ButtonRole::Primary` buttons, and ad-hoc empty states to `ButtonRole`, `buttons::toggle`, `buttons::choice`, `sliders`, `section_header`, and `empty_state`.
