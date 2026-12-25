# Constellation drum rack

## Verification

Regression coverage includes ten-to-sixteen-pad migration, settings persistence,
duplicate/invalid keyboard bindings, layout stability across frames, inline pack
browsing, logical punctuation and expired input, MIDI mapping and stale epochs,
velocity override, independent retriggering, choke groups, and linked dynamics.
Device-free mixer tests check actual output samples without opening hardware.

The private Weston/Niri acceptance scenario exercises indexing, actual star clicks,
keyboard assignment/retriggering, duplicate confirmation, pad swaps and mute links,
Studio return, rack collapse/reopen, output controls, portable versioned saves,
inline browsing, and quitting after discard in both appearances. `--hardware-keys` installs the hardware-remap
fixture and verifies remapped logical punctuation during pad assignment. Its audio sink is ALSA
null. Physical MIDI-controller interoperability, physical ALSA behavior, and
perceptual compressor quality still require listening with the user's equipment.

## Shared canvas vignette

`ui_ext::paint_canvas_edge_fade` is the shared desktop painter. It keeps the
28-pixel edge treatment from photo-similarity commit
`8826c084a6e1e6d5892da2f9e036223a3b234b30`, with eight gradient quads sharing 16
vertices. It clips to the painter and visible canvas; the clear center has no
triangles. It adds no widget or input target.

When updating the photo-similarity branch, remove its local
`file_manager::ui::gallery::paint_canvas_edge_fade` implementation and replace its
call with:

```rust
crate::ui_ext::paint_canvas_edge_fade(ui.painter(), clip_rect, colors.canvas, 28.0);
```

Keep that call after tiles/dividers/headers and before the search HUD. Keep the
photo canvas's own clipping tests; use the shared painter's geometry/bounds test
rather than retaining a second helper implementation or its old 32-vertex
assertion. The shared helper has the same arguments as the original, so no photo
layout or camera change is needed.
