# Local input handling in egui-winit

The upstream source is egui-winit 0.38.1 under MIT or Apache-2.0.
Changes to `src/lib.rs` call `src/local_input.rs` and `src/key_test.rs`
and guard the read of the PRIMARY selection. All other Rust files
and the Cargo manifest match the crate published on crates.io.

- Files lists and audio/MIDI strips opt into raw clipboard shortcuts
  while focused. This avoids a native text read on file paste. A focus
  shortcut such as Ctrl+F restores text clipboard handling for the rest
  of the input batch. Upstream's switch controls the entire viewport.
- Constellation subscribes to a bounded queue of unmodified logical
  characters for its configurable pads. This preserves shifted punctuation
  on the active keyboard layout, including keys absent from egui's Key enum.
- The keyboard tester takes physical key presses and releases only while
  armed and focused. Focus loss discards pending events and disarms it.
- Middle-click reads PRIMARY only over text cursors. Middle-drag on
  a canvas must never wait for another application's clipboard response.

Wayland sizing, IME cursor placement, logical-to-physical fallback and
monitor refresh reporting use upstream behavior. The sky viewer takes the
rate from the active viewport and falls back to predicted frame time.

## Checking an update

Compare `src/lib.rs` to the published crate and review the hooks again.
Use a private Weston/Niri session with owned files and its own clipboard.
Check file and text cut, copy and paste including Ctrl+F and Ctrl+V in
one input batch. Assign shifted apostrophe, semicolon and 1 to pads,
undo each change and check focus loss in the keyboard tester. Check that
middle-drag pans a diagram and that a text cursor can still paste PRIMARY.
