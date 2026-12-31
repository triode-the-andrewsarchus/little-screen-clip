# OpenSCAD preview worker

Build from the repository root with `cargo build --release --locked -p clip-scad-worker`.
Keep the executable beside Files. It links the [NeoSCAD libraries](https://github.com/neoscad/neoscad/tree/551bfcea09e63a202cac3f201439a7c86f922889)
without the GPU, command line or server. Update the kernel patches in the root manifest
and the dependencies here together. The upstream workspace patches supply geometry
cancellation and polygon clipping behavior missing from the published kernels.

The [model loader](../little-clip-core/src/presentation/model3d/scad/render.rs)
starts a disposable, offline process with CPU, address space, time and output limits.
The renderer sees an in-memory project. The `--render-v1` arguments give the byte count
and relative name of each captured attachment, separated by the first colon.
Standard input contains those snapshots in order followed by the main source.
No script can request more files from the host. Each built-in source used
adds a `LIB` record with a zero byte, its relative name and a final zero byte.
The geometry follows with a `STL` or `DXF` tag and a zero byte. One evaluation
handles either dimension. Diagnostics use stderr.
Exit code 3 with empty stdout permits a compatibility retry. Crashes, timeouts,
resource limits and malformed output end the request.

When OpenSCAD is installed, Files passes `--prefer-system-fonts` before
`--render-v1`. A label that requests a family outside the bundled Liberation
fonts then goes to OpenSCAD for font matching. Without it, the worker warns
about font substitution and renders the label with its bundled fonts.
Set `LITTLE_CLIP_OPENSCAD_ROOT` to force a specific OpenSCAD installation.

The worker is [GPL-3.0-or-later](../../vendor/ditaa/licenses/GPL-3.0.txt).
Keep the [NeoSCAD notices](licenses/NeoSCAD-NOTICE.txt), [font license](licenses/Liberation-Fonts-OFL-1.1.txt),
[kernel licenses](licenses/) and matching source with distributions. The dependency
revisions and checksums are in the workspace lockfile. The worker uses the fonts
and [MCAD library](licenses/MCAD-LGPL-2.1.txt) from `neoscad-assets`. It searches
local snapshots before the bundled scripts. A local copy at the same relative
path overrides a library module the next time the project opens.
