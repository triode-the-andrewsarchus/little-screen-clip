# Files strip timings

The [case table](strip-performance-dev.csv) lists the before and after times and speedups for each List preview, slowest first by time to first content. The [format inventory](file_types-dev.md) describes reader coverage. These are local Linux release builds on a Ryzen 9 5900XT (16 cores, 32 threads) with NVMe storage.

## One frame at 60 Hz

At `3d42e626f`, **874 of 962** release cases showed usable content within 1/60 second. The other **88** exceeded the budget, down from 97 at `0899bcc42` and 111 at `844aacbef`. Filter the [60 Hz table](strip-budget-dev.csv) by `over_budget` = `first content` to see them in descending order. Each row measures one example. Some suffixes share a reader.

The benchmark tried all 945 checked suffixes. It counts the same 950 matched examples and 12 added cases as the earlier comparison. The 20 partial, routing and metadata-only cases described below stay outside the timing totals.

Each pass started a fresh Files process with private application caches. The original order, reverse order and seeded shuffle (Python seed 968818) produced 111, 86 and 87 first-content misses respectively. Filesystem pages could stay warm and identical inputs could share work within a pass. The table uses each case’s median across the three first opens, comparing unrounded microseconds to 1/60 second. Of the 88 misses, 77 exceeded the threshold in all three passes and 11 did so in two.

| Single file | Median | 95th percentile | Over budget | At least 100 ms |
| --- | ---: | ---: | ---: | ---: |
| First content | 0.91 ms | 35.55 ms | 88 | 13 |
| Fully settled | 1.42 ms | 120.37 ms | 148 | 58 |
| Reopen | 0.79 ms | 2.36 ms | 0 | 0 |
| Loaded redraw | 0.046 ms | 0.093 ms | 0 | 0 |

Of the 88 first-content misses, 36 fit within two frames, 39 took longer than two frames but less than 100 ms, and 13 took at least 100 ms. Another 60 missed only at completion, including 22 camera files, 19 Office documents and the two boards. The 53 `occasional` cases finished late once. The remaining 761 finished on time in every pass. The longest single-file UI frame was 3.18 ms. The time to see a strip includes the wait for its workers.

Ten cases crossed into budget since the previous sweep. New readers brought both boards and three USD examples under one frame. Five other cases (DMG, CR2, RW2, NOML and XPS) fell just below the threshold without changes to their readers. UXF crossed the other way, from 16.40 to 17.08 ms. Treat small differences near one frame as run-to-run variation.

### Expensive examples in milliseconds

The first 13 rows cover every first-content median of at least 100 ms. A dash indicates that the case was outside the separate 85-case isolation run.

| Example | First content, median (range) | Settled | Fresh process per case | All ten copies visible |
| --- | ---: | ---: | ---: | ---: |
| STEP assembly, 2.48 MB | 996 (990–1,161) | 999 | 1,005 | 1,027 |
| Ditaa | 223 (219–347) | 223 | 235 | 227 |
| IFCZIP | 185 (177–304) | 187 | — | 206 |
| SolidWorks assembly | 162 (160–212) | 165 | — | 218 |
| VRML | 146 (143–613) | 146 | 144 | 159 |
| Parasolid binary | 134 (24.6–171) | 136 | — | 236 |
| MicroStation DGN | 121 (120–219) | 123 | — | 132 |
| SolidWorks part | 119 (94.8–135) | 121 | — | 134 |
| Rhino 3DM | 114 (105–167) | 116 | — | 121 |
| Bytefield | 112 (106–127) | 112 | 113 | 326 |
| OBJ teapot and glass | 112 (109–120) | 118 | — | 619 |
| JT | 106 (97.1–134) | 106 | — | 129 |
| Symbolator | 100 (90.8–132) | 100 | 98.3 | 104 |
| Vega-Lite, `.vl.json` | 71.8 (69.8–93.5) | 71.8 | 78.1 | 213 |
| PlantUML, `.puml` | 63.1 (63.1–65.3) | 63.1 | 63.7 | 186 |
| STEP box, 15 KB | 59.2 (58.8–202) | 61.3 | 63.5 | 74.0 |
| Mermaid | 33.4 (28.8–47.7) | 33.4 | 32.3 | 86.7 |
| USDZ | 18.6 (18.4–22.8) | 18.9 | 24.1 | 30.1 |
| OpenSCAD flange | 18.2 (17.3–45.8) | 22.4 | 21.0 | 28.0 |
| SeqDiag | 15.4 (15.3–18.6) | 15.4 | 17.3 | 21.8 |
| USD | 14.4 (13.8–14.7) | 14.7 | 16.4 | 18.1 |
| USDC | 12.9 (12.6–15.4) | 13.3 | 17.1 | 19.2 |
| USDA | 11.8 (11.4–20.4) | 12.2 | 16.1 | 19.3 |
| BlockDiag | 10.5 (9.8–15.3) | 10.5 | 13.3 | 19.8 |
| Altium PcbDoc | 5.5 (4.2–6.1) | 362 | 7.0 | 18.9 |
| CADSTAR CPA | 1.8 (1.5–2.2) | 278 | 4.5 | 3.8 |

Three readers account for 69 of the 88 misses in the CSV. Filter the `reader` column for `Diagram` (30), `Image` (21) or `Scene` (18). The 13 slowest examples were ten scenes and three diagrams. Of 54 diagram cases, 30 exceeded one frame in the mixed sweep and 37 exceeded it when run separately.

Median times for the simple XCF, HDF5, NetCDF-4 and PFA/PFB/SFD examples ranged from 1.5 to 10.0 ms. Their readers still delegate complex composites, unsupported dataset layouts and unusual fonts. HDF4 remains a separate path at 77.8 ms. The Samsung SRW showed a provisional embedded picture in 1.1 ms and settled in 222 ms. The Phase One IIQ took 12.8 ms in the sweep and 13.1 ms in isolation. Camera metadata and the final thumbnail still come from the complete read.

### OBJ and STEP previews

Seven pairs of fresh release processes compared `60021f241` with `78cd8d83e` on identical inputs. The two builds alternated running first. Each had a private application cache and warmed the UI on a text row. Filesystem pages could be warm. Times are medians in milliseconds. For ten files the first measurement ends when **every** row has a picture. Settled includes all four views and any surface conversion.

| Input | First content, before → after | Speedup | Settled, before → after |
| --- | ---: | ---: | ---: |
| OBJ, 18,032 triangles | 120.22 → 7.44 | 16.2× | 124.56 → 7.91 |
| OBJ, 264,514 triangles | 2,141.01 → 22.47 | 95.3× | 2,143.13 → 23.16 |
| STEP box | 63.41 → 4.07 | 15.6× | 63.41 → 4.46 |
| Compressed STEP box | 64.32 → 4.17 | 15.4× | 64.32 → 4.58 |
| Cylinder | 63.23 → 4.50 | 14.1× | 65.40 → 13.27 |
| Plate with a hole | 67.37 → 4.71 | 14.3× | 67.73 → 13.58 |
| Filleted box | 74.01 → 4.74 | 15.6× | 76.19 → 18.33 |
| Gripper mount | 105.32 → 6.59 | 16.0× | 107.50 → 31.73 |
| Camera body | 449.78 → 11.64 | 38.6× | 452.00 → 171.73 |
| Screw | 76.51 → 4.98 | 15.4× | 78.80 → 86.69 |
| Connecting rods | 291.14 → 7.47 | 39.0× | 293.38 → 295.73 |
| STEP assembly, 2.48 MB | 991.33 → 15.40 | 64.4× | 993.95 → 1,011.20 |
| Ten box sizes | 318.12 → 8.78 | 36.2× | 318.12 → 9.56 |
| Ten OBJ scales | 606.66 → 19.37 | 31.3× | 613.50 → 20.61 |
| Ten different STEP parts | 703.82 → 17.40 | 40.4× | 708.46 → 202.18 |
| Ten different OBJ files | 2,178.99 → 40.09 | 54.4× | 2,187.99 → 42.57 |
| Ten mixed OBJ and STEP files | 3,118.17 → 34.44 | 90.5× | 3,120.19 → 1,034.58 |

OBJ reads positions, normals and polygon corners in parallel. Relative indices count back from the declarations before each face. The studio reuses the row’s mesh after validating the file and its material libraries. With the same build, the cloth took 12.87 ms with relative indices and 12.08 ms with six-sided faces.

STEP can show placed boundary curves while a worker builds the solid. Orbit, zoom, pan and axis changes carry over. Closed shells with simple planar faces can finish directly. For small solids the isolated worker tries [stepmesh](https://crates.io/crates/stepmesh/0.2.0) for up to 200 ms. Other surfaces go to Open CASCADE DRAW. The screw and connecting rods still need DRAW. The 2.48 MB assembly goes directly to DRAW for the surfaces. Its first view improved by 64× while full conversion still took about a second.

The geometry check compared 29 inputs, including parts from [stepmesh](https://github.com/serdarvaran/stepmesh/tree/1f30d798ae4635de2ccad87d886e7d965add2037), [step_link](https://github.com/jorgeandrecastro/step_link/tree/15a2564d4b0fca1f46de9b69047a2be70cab9e91) and [step.parts](https://github.com/earthtojake/step.parts/tree/b38799b4a378d24f6ade064073d39565fbc51638). Both builds rejected one unresolved external reference. Of the remaining 28, four used planar faces, 20 used stepmesh and four used DRAW. Relative to the previous DRAW meshes, the largest differences were 0.047 mm in axis bounds, 0.74% in triangle surface area and 1.24% in signed volume. These are comparisons of display meshes.

With both general scene workers occupied, a blank OBJ row could wait behind surface conversions. Giving visible rows their first pass before shading reduced the time to see all ten rows in the mixed folder from 118 to 34 ms in nine paired runs. Worker limits stayed the same.

The interactive viewer was timed separately on an RTX 3090 using a headless OpenGL context, including GPU completion and excluding display synchronization. Over 31 loaded frames at 1080p, rotating the large OBJ dropped from 27.0 to 0.33 ms per frame and wireframe rotation from 165.3 to 0.40 ms. The old software renderer sampled the mesh. The GPU drew all 264,514 triangles. At 3840 × 2160 the corresponding GPU medians were 0.44 and 0.53 ms. In a separate cold viewer run, the 9,610 assembly edges took 13.84 ms to reach the framebuffer. While the surfaces loaded, 622 moving frames took a median of 1.77 ms and a 95th percentile of 2.20 ms.

The desktop viewer uses OpenGL 3.3 and a depth buffer when available. In `[model3d]`, set `gpu_triangle_limit = 0` for software rendering. The shipped setting allows one million triangles. Existing sections without that key inherit `workbench_triangle_limit`.

### USD and board previews

These separate comparisons use medians in milliseconds across five pairs of fresh release processes. The old and new builds took turns running first. Each process warmed the shared UI with a text row and used private application caches. First content is the first visible angle or the first image of saved copper routing. The settled measurement includes all four angles or the completed KiCad import. Ten-file measurements end once every row has a picture. The varied USD sets change geometry between files.

| Input | First content, before → after | Speedup | Settled, before → after | Ten copies | Ten different models |
| --- | ---: | ---: | ---: | ---: | ---: |
| USDA | 261.4 → 16.3 | 16.0× | 263.6 → 16.8 | 255.4 → 22.2 | 1,235.0 → 74.0 |
| USD | 246.0 → 16.2 | 15.2× | 246.0 → 16.6 | 251.4 → 23.0 | 1,236.0 → 76.2 |
| USDC | 241.0 → 15.3 | 15.7× | 241.0 → 16.1 | 257.0 → 21.4 | 1,212.0 → 78.4 |
| USDZ | 272.0 → 22.6 | 12.0× | 272.6 → 23.0 | 282.4 → 33.0 | 1,359.4 → 114.3 |
| Altium PcbDoc | 362.3 → 7.1 | 51.1× | 362.3 → 366.4 | 362.8 → 13.7 | — |
| CADSTAR CPA | 260.8 → 4.7 | 56.0× | 260.8 → 264.2 | 259.2 → 7.0 | — |

For 25 scenes with 3,822 triangles, the [Rust USD reader](../crates/little-clip-scene/src/bin/usd/mod.rs) matched the reference worker on geometry, groups, colors and texture coordinates. Texture values differed by at most one level per 8-bit channel. Composed stages still use OpenUSD in the sandbox.

[Board strips](../crates/little-clip-core/src/eda/strip.rs) mark their initial image as a routing preview. It omits pours and other features that require the full import. KiCad still supplies the final image and statistics. The two Altium samples matched the earlier footprint, net, track and via counts. The largest final pixel difference was two levels per 8-bit channel, also seen between repeat imports with the old build. The CADSTAR sample contained two rotated footprints and a route with bends in both directions. Its final image differed by at most one level per channel.

### OpenSCAD follow-up

The [NeoSCAD worker](../crates/clip-scad-worker/README.md) replaced the OpenSCAD 2021.01 CLI on the default path. In two alternating pairs of release runs, these were the mean first-open times from Files. For batches, the clock stops when every row has content. The distinct scripts change the flange diameter.

| Flange preview | CLI | Rust worker | Speedup |
| --- | ---: | ---: | ---: |
| First angle | 548 ms | 28.4 ms | 19.3× |
| Four angles | 570 ms | 54.4 ms | 10.5× |
| Ten copies | 665 ms | 183 ms | 3.6× |
| Ten different diameters | 2,730 ms | 243 ms | 11.2× |

The flange and 48 installed examples also ran against OpenSCAD 2026.11 RC1. The worker matched bounds, surface area and volume on 41 solids within 0.005% (absolute tolerance 0.00005 near zero). The clock comparison supplied the same `MCAD/fonts.scad` to both renderers. All five flat drawings matched on outline and segment counts, bounds, length and area. The installed 2021.01 CLI handled a custom system font and a legacy `polyhedron(triangles=…)` call. Files displayed all four angles for all 48 examples with geometry. The echo-only example opened as source.

### Shared mesh drawing

The [mesh rasterizer](../crates/clip-kernels/src/mesh.rs) scans the shaded triangle and its antialiased outline together. At 192 × 108 it needs 776 bytes for the scratch row. The isolated flange draw took 1.31 ms per angle, down from 9.05 ms. On eight strip-sized meshes, the mean channel difference from the previous renderer was at most 1.1 out of 255 over the union of painted pixels.

Two alternating pairs of warmed Files runs compared this change with `189c2067c`. The 44 inputs included 27 cases from the main sweep, six additional scripts and 11 generated STL meshes. First content met the 60 Hz budget on 23 inputs, up from 18. All four views finished within budget on 22, up from 13.

| Input | First content, ms | Four angles, ms |
| --- | ---: | ---: |
| OpenSCAD flange | 28.7 → 20.4 | 55.6 → 23.1 |
| Same flange as STL | 10.0 → 2.3 | 36.9 → 6.5 |
| OpenSCAD example 024 | 291.9 → 275.8 | 362.9 → 285.4 |
| Same example as STL | 26.7 → 5.8 | 97.8 → 15.9 |
| 5,180-triangle STL sphere | 20.1 → 3.9 | 77.6 → 11.9 |
| FBX teapot and glass | 22.4 → 15.9 | 45.0 → 18.6 |
| OBJ teapot and glass | 129.4 → 111.5 | 179.3 → 117.8 |

In a separate batch test, all ten copies of the flange showed content in 48 ms, down from 184 ms. Ten different diameters took 115 ms, down from 245 ms. Script evaluation and CAD conversion still dominate complex projects.

### OpenSCAD concurrency

Files starts with two scene imports and can use up to three spare workers for visible scripts. Each active row needs three available logical CPUs and 3 GiB of headroom to justify expanding the pool. Workers check both limits again before opening an extra script. Large files and low or unknown memory retain the single-import restriction.

Six alternating pairs of fresh processes compared this policy with `6e7907987`. For ten different flange diameters, the first visible row took 23.8 ms instead of 21.3 ms. The median time until **every row** showed a view fell from 114.2 to 48.8 ms, with all 40 views ready in 54.8 ms instead of 118.8 ms. At a fixed 16,667 µs paint interval, every row was visible after 68.2 ms instead of 168.1 ms. Ten identical inputs took 27.5 ms instead of 47.9 ms with continuous polling.

Restricting the process to four logical CPUs kept the original two slots. Across four alternating pairs the ten different scripts showed content in 106.5 ms compared with 107.3 ms.

### Assimp scenes

The [scene worker](../crates/little-clip-scene/src/bin/assimp/mod.rs) reads Assimp’s staged export directly. Four alternating pairs of release runs compared this change with `f0999051e`. The batch column measures the wait for the last of ten copies to show its first view.

| Input | First view, ms | Four views, ms | Ten visible, ms |
| --- | ---: | ---: | ---: |
| Collada beacon | 84.2 → 12.7 | 85.3 → 13.3 | 100.3 → 22.7 |
| 3DS beacon | 81.4 → 12.1 | 82.5 → 13.5 | 97.8 → 22.4 |
| X3D beacon | 80.3 → 11.4 | 82.5 → 12.9 | 97.4 → 24.0 |
| IFC tower | 85.3 → 14.6 | 85.3 → 15.1 | 93.5 → 22.3 |
| IFCZIP via IfcOpenShell | 169.5 → 167.5 | 171.6 → 169.6 | 189.5 → 192.1 |

Of 39 additional [Assimp samples](https://github.com/assimp/assimp/tree/af54993b308899ae95c08b6f14a40aa961d93eb2/test/models), 34 produced geometry. Both paths returned identical metadata, groups, coordinates and colors across 72,310 triangles. The installed Assimp crashed inside the sandbox on four Collada inputs on both paths. One X3D drawing contained lines only. Six generated texture cases also matched on UVs, with at most one level of difference per sampled color channel. Individual pixels near transparency boundaries can differ more after resizing.

### BlockDiag family

The [Rust strip renderer](../crates/clip-diagrams/src/diagram/blockdiag/preview.rs) uses the editor's scanner. It declines the entire source when it cannot lay out a feature. The Python/Pillow reference renderer handles those drawings and still supplies the editor and exports. The diagram worker stays isolated on both paths.

Six alternating pairs of fresh release processes compared the Python path before the native layouts with `0899bcc42`. These are median milliseconds from requesting rows to seeing content in every row. The last column uses ten different inputs, so a cached copy cannot stand in for another drawing.

| Example | One file | Speedup | Ten copies | Ten different files |
| --- | ---: | ---: | ---: | ---: |
| BlockDiag | 151.2 → 13.8 | 10.9× | 164.9 → 23.2 | 473.7 → 38.2 |
| ActDiag | 158.1 → 14.0 | 11.3× | 163.8 → 25.6 | 480.1 → 39.6 |
| SeqDiag | 169.6 → 16.9 | 10.0× | 184.1 → 31.9 | 532.0 → 52.2 |
| NwDiag | 158.8 → 15.9 | 10.0× | 170.4 → 26.9 | 492.2 → 44.5 |
| PacketDiag | 143.8 → 13.5 | 10.7× | 154.2 → 24.9 | 453.1 → 36.7 |
| RackDiag | 163.7 → 15.6 | 10.5× | 174.0 → 24.1 | 510.0 → 42.6 |

The compatibility check covered 202 upstream examples and tests from [BlockDiag](https://github.com/blockdiag/blockdiag/tree/ce37f0c18dc7f88caab3d3b24aac4f3f066b793c), [ActDiag](https://github.com/blockdiag/actdiag/tree/f74203528d6ae3ba43898f93505e01d153677062), [SeqDiag](https://github.com/blockdiag/seqdiag/tree/9ffd7bf4e65f2508f3f7a2041f77564bc44deafa) and [NwDiag](https://github.com/blockdiag/nwdiag/tree/04bbb4581e90ea891fe826be6c82f4aaee522f26), which includes PacketDiag and RackDiag. Both paths accepted 172 and rejected 30. Process tracing showed 170 of the accepted drawings stayed in Rust. A multibyte label example and a font override used the companion. All 172 output dimensions matched. Layout and text rasterization can differ slightly from the reference.

Separately, the [packed strip reply](diagrams/vector-previews-dev.md) avoids encoding PNG, serializing its bytes as JSON numbers and decoding the PNG again. With the same renderer, the two transports agreed on every pixel, SVG and warning in all 54 diagram cases. This comparison isolates the transport change from differences between the Rust and Python layouts.

### Reading the 60 Hz table

- `first_ms` and `settled_ms` give the medians across first opens. The adjacent counts and ranges show run-to-run variation. `isolated_first_ms` covers 85 selected cases with three more fresh processes each, including every diagram. All processes warm common UI resources with a small text file before timing.
- `reopen_ms` measures two more opens in the original-order process. `redraw_ms` takes the median of ten loaded draws on each first open and then the median across passes. `peak_frame_ms` is the longest frame across all five observations of that file.
- `ten_` records a separate run with ten distinct copies of each input. Of 962 batches, 106 took over one frame to show the first row, 197 took over one frame to show all ten and 250 took over one frame to settle. Identical copies can reuse work. Different files in a folder can take longer.
- All ten-copy batches kept the UI frame under 16.67 ms in this run. The longest elapsed frame was 10.01 ms and the highest UI-thread CPU time in any frame was 9.61 ms. The two columns track separate maxima.

## Earlier matched comparison

The matched sweep compares the browser at `9a106383e` with refreshed helpers to `0ccb5bab0` with its release helpers. Each row in the table below compares the same cases. Times are milliseconds. Speedup is the earlier time divided by the later time, calculated before rounding. A value below 1× means the later measurement was slower. The 95th percentile describes the long waits across examples, with each case weighted once.

| One file, 950 cases | Median | 95th percentile | Under 16 ms | At least 100 ms |
| --- | ---: | ---: | ---: | ---: |
| First content | 1.556 → 1.016 (1.53×) | 281.28 → 92.82 (3.03×) | 672 → 816 | 156 → 42 |
| Fully settled | 1.746 → 1.516 (1.15×) | 293.92 → 164.93 (1.78×) | 670 → 765 | 159 → 84 |
| Reopened and settled | 0.963 → 0.774 (1.24×) | 180.80 → 2.22 (81.55×) | 733 → 950 | 90 → 0 |
| Longest frame per case | 0.223 → 0.174 (1.28×) | 11.189 → 0.845 (13.24×) | 929 → 950 | 0 → 0 |
| Loaded redraw | 0.045 → 0.045 (1.00×) | 0.093 → 0.090 (1.04×) | 950 → 950 | 0 → 0 |

| Ten copies, 947 matched batches | Median | 95th percentile | Under 16 ms | At least 100 ms |
| --- | ---: | ---: | ---: | ---: |
| All ten have content | 3.707 → 2.906 (1.28×) | 1,320.41 → 201.16 (6.56×) | 645 → 716 | 249 → 92 |
| All settled | 4.334 → 3.892 (1.11×) | 1,626.78 → 420.85 (3.87×) | 642 → 693 | 249 → 125 |
| All reopened and settled | 2.557 → 2.076 (1.23×) | 811.99 → 7.14 (113.68×) | 694 → 945 | 211 → 0 |
| Longest frame per batch | 0.685 → 0.661 (1.04×) | 69.42 → 4.17 (16.65×) | 751 → 928 | 25 → 0 |
| Loaded redraw | 0.240 → 0.242 (0.99×) | 0.677 → 0.671 (1.01×) | 947 → 947 | 0 → 0 |

**Ten separate copies can share identical work.** Distinct inputs still need decoding. In alternating runs, ten copies of an OpenSCAD flange reached first content in 666 ms instead of 2,716 ms. With ten different diameters the same change measured 2,732 ms instead of 2,716 ms. Ten identical Ditaa diagrams went from 688 to 233 ms, while ten differently labeled diagrams went from 693 to 696 ms. The mixed scroll test below uses distinct files.

### Examples in milliseconds

For 136 of the 950 cases, first content was at least 10× faster. For 68 cases, full settlement was at least 10× faster. In particular the bounded readers for common scientific layouts can skip interpreter and library startup. Complex variants can still require the isolated reader. One example cannot establish a speedup for an entire format.

| Example | First content | Fully settled | Ten copies settled |
| --- | ---: | ---: | ---: |
| Zarr | 248.27 → 0.53 (469×) | 248.27 → 0.53 (469×) | 1,060.51 → 2.10 (505×) |
| GRIB2 | 437.69 → 1.35 (323×) | 437.69 → 1.35 (323×) | 1,418.34 → 2.27 (626×) |
| MATLAB | 210.71 → 0.67 (313×) | 210.71 → 0.67 (313×) | 836.45 → 2.40 (348×) |
| Classic NetCDF | 125.40 → 1.11 (113×) | 125.40 → 1.11 (113×) | 321.10 → 2.51 (128×) |
| UMLet UXF | 620.10 → 20.26 (30.61×) | 620.10 → 20.26 (30.61×) | 1,760.25 → 26.51 (66.41×) |
| RAR | 68.26 → 2.20 (31.07×) | 138.21 → 6.65 (20.79×) | 886.30 → 35.43 (25.02×) |
| Arrow IPC | 125.16 → 6.78 (18.45×) | 125.16 → 6.78 (18.45×) | 411.13 → 21.81 (18.85×) |
| Parquet | 217.72 → 12.96 (16.80×) | 217.72 → 12.96 (16.80×) | 425.75 → 22.43 (18.98×) |
| FLAC | 56.60 → 0.96 (58.78×) | 56.60 → 4.50 (12.57×) | 174.21 → 11.04 (15.78×) |
| MP3 | 54.63 → 1.10 (49.62×) | 54.63 → 5.79 (9.44×) | 173.28 → 15.24 (11.37×) |
| MP4 | 83.90 → 6.77 (12.39×) | 170.29 → 15.19 (11.21×) | 1,025.96 → 36.16 (28.37×) |
| CR3 | 399.70 → 11.31 (35.35×) | 399.70 → 238.94 (1.67×) | 1,319.93 → 723.64 (1.82×) |
| DOCX | 1,569.15 → 11.38 (138×) | 1,573.42 → 1,528.42 (1.03×) | 13,920 → 6,934 (2.01×) |
| Rust source | 19.50 → 0.84 (23.32×) | 19.93 → 21.24 (0.94×) | 21.48 → 22.36 (0.96×) |
| Gaussian PLY | 473.18 → 0.72 (653×) | 483.85 → 598.93 (0.81×) | 763.57 → 653.93 (1.17×) |
| STEP assembly | 1,058.86 → 935.66 (1.13×) | 1,078.00 → 956.87 (1.13×) | 10,822.72 → 1,112.10 (9.73×) |
| OpenSCAD | 530.36 → 525.08 (1.01×) | 553.65 → 546.34 (1.01×) | 5,431.33 → 679.94 (7.99×) |

**What appears first matters.** Office files can show a saved preview or source summary while conversion runs. Code can show the text map before syntax colors arrive. Audio can show metadata before the waveform, video a poster before a timeline and splats a CPU projection before the final views. The Gaussian and Rust examples took longer to finish in this capture. The CSV includes slowdowns. In particular BPG went from 64 to 169 ms in the sweep, then measured 45–57 ms across ten fresh processes. Recheck single observations before attributing a regression.

### Scrolling through different files

For three 90-frame passes per list, the files, order and recorded offsets matched across builds. Coverage divides the total number of visible rows with content by all visible row observations. Each frame contributes its actual visible row count.

| List | Coverage | 95th percentile frame time |
| --- | ---: | ---: |
| 14 light examples | 94.4% → 94.7% | 1.04 → 1.02 ms |
| 13 media, RAW and PDF examples | 82.5% → 94.6% | 3.14 → 0.65 ms |
| 15 heavy examples including CAD, vectors, arrays and diagrams | 20.7% → 72.9% | 3.45 → 2.10 ms |

The heavy list still has empty rows during scrolling despite short frame times. The largest remaining first waits include geometry construction, external graphics imports, scientific readers and diagram engines. Office conversion is still prominent among completed previews. Measure these paths separately from the cost of redrawing a loaded row.

## Earlier measurements

The earlier pass compared `6700ee69d` with timing hooks against the initial optimization pass at `e667e2019`. These observations precede the matched sweep above. They use milliseconds and fast polling. Ten-row observations use the median of three batches of separate copies. First opens use the same files and independent temporary cache directories.

| Work | Before | After |
| --- | ---: | ---: |
| Ten ordinary PCM WAV waveforms | 120.88 | 1.80 |
| Ten eight-page PDFs | 560.99 | 94.17 |
| Ten SGI previews | 8.74 | 2.68 |
| Ten TIFF previews | 6.58 | 2.23 |
| Ten Rust source rows | 4.13 | 2.50 |
| Ten desktop entries | 2.85 | 1.34 |
| Redraw ten loaded SGI strips | 1.95 | 0.42 |
| First open of a 48×32 TIFF | 177–181 | 2.4–2.6 |
| First open of the XCF in a paired run | 6,942 | 1,646 |
| First timeline for the three-second MP4 | 7,607 | 183 |

A mixed list of ten distinct examples took **28–30 ms** to settle on the first trial in three new processes. Two baseline processes took 186 and 311 ms. The median over subsequent trials fell from 43.4 to 2.9 ms. Summing the individual repeat medians for the same ten examples gives 7.6 ms after the changes. The first Rust source row alone still took about 20 ms. Of 28 same-format ten-row batches, 21 had a median below 16 ms. The slowest in that set were tracker music (367 ms), UML (312 ms), Pixelmator (293 ms), BPG (144 ms) and PDF (94 ms).

At a 16.667 ms polling interval, a job completed just after submission is observed at the next frame or later. Median settlement across 27 ten-row batches was 18.1 ms. The PDF group dropped from 688 to 120 ms at this cadence. Two runs of ten CDR rows previously timed out after 60 seconds. After the changes, their median was 1.46 seconds.

- List now admits up to ten ordinary image or text-family requests to the existing four-worker pools. Keeping a bounded queue fed avoids waiting for another frame to admit each wave. Gallery neighbors still wait for visible tiles. Scrolling and view changes retire obsolete work. The measurements do not justify speculative launches of heavyweight converters for unseen rows.
- Artwork strips keep the primary texture and release duplicate per-sheet images. The retained working set matters when the visible rows compete for the same cache budget. Full viewers and Canvas keep their independent data.
- A single mesh draws the color strip. The histogram converts each fill color once per channel and reserves storage. Two runs of 150 redraws per trial across ten-row image batches showed around 30 billion user cycles before and 15 billion after, with retired instructions falling from 57 to 29 billion. Cache misses changed much less (226–229 million to 203–206 million). These process-tree counts include setup. No custom SIMD, new GPU path or unsafe code was needed.
- Plain PCM WAVs with an exact, tag-free layout skip the external metadata probe. Small TIFFs that already fit use the bounded primary decoder before searching for embedded JPEGs. A process trace confirmed no media probe or ExifTool for those two cases.
- Direct PDFs batch up to eight consecutive visible pages per Poppler call, with bounded output and single-page fallback. An eight-page trace showed one `pdfinfo` and one `pdftoppm`. The middle of long documents stays skipped. Office conversion, notebook rendering and hover remain separate.
- Small clips up to 30 seconds and 720p worth of pixels use the existing sequential decoder with ordinary frames. The indexed path remains available. The MP4 comparison includes first-use helper initialization. Repeat timings were about 130–150 ms in both builds.
- The GIMP sandbox originally limited discovery to the PNG and Python batch plug-ins. The current renderer needs only the batch interpreter on standard installations. It retains native compositing and reads bounded rows from GEGL after color conversion and scaling. The special-case timings do not establish that every XCF or video has the same speedup.

## Measuring partial results and scrolling

The benchmark also reports `first_content_us` in input order. This is the first frame with a loaded image, waveform, rendered view, document or format-specific summary. A pending indicator and a PDF page count alone do not qualify. A null entry means that no qualifying result was observed. Compare this time with `ready_us` to see how much work continues after the first result.

After browsing graphics, check audio rows for gaps between `peak_us` and `peak_thread_us`. In one trace a worker forked while the UI waited on a lock. The [preview launcher](../crates/clip-preview-exec/src/main.rs) lets the host use `posix_spawn` and applies the child limits and parent guard before replacing itself with the reader. The same PID remains under the normal timeout, cancellation and reaping policy. Without a trusted adjacent launcher the host uses the direct path.

In two runs each with and without the launcher, the twelve audio groups each contained ten distinct files. They followed the same graphics workload in processes with 653–678 MiB resident. The median of the groups’ worst frames went from 36–39 ms to 1.2–1.3 ms. Median time to finish the group went from 215–219 ms to 166–169 ms. No system-call tracer was active in those four runs.

```bash
python3 scripts/strip_benchmark.py --mixed --scroll-frames 90 --select '^(video|raw|calendar|sheet|midi|office|pdf|audio|raster|subtitles)$'
```

Scrolling uses a 1200 × 520 point viewport. It requests offsets down through the virtualized rows and back at 60 Hz, recording the actual clamped offsets, per-frame CPU-side wall time in microseconds and `coverage` pairs of loaded and visible rows. It exercises normal worker admission and cancellation without waiting for offscreen results. It does not simulate wheel acceleration, count GPU presentation time or measure input latency.

To exercise a whole local folder in one browser, pass its path explicitly. The harness reads the directory once, includes hidden files and directory packages, and skips symlinks, special files and system-interface entries. Only visible previews and the browser’s normal lookahead run. No samples are copied.

```bash
python3 scripts/strip_benchmark.py --scroll-directory "$HOME/Documents/type_testing/all" --scroll-frames 2400 --repeat 1
```

`setup_us` includes directory reading and browser setup. Match each `scroll_us` and `scroll_thread_us` sample to its start time in `scroll_started_us` (microseconds on the monotonic clock) and the zero-based row indices in `onscreen`. These let you align stalls with local profiler samples without including filenames in the report.

`entries` counts the eligible rows, `visited` counts distinct rows that reached the viewport and `painted` counts those that showed useful content while visible. For each visited row that never showed content, `missed` pairs its zero-based list index with the number of frames it was visible. A fast pass can skip rows or retire work early. Increase `--scroll-frames` up to 7200 to move more slowly. The usual sixteen-file cap still applies to simultaneous mixed views and batches.

## Reading the case table

The CSV includes 982 cases and all 945 checked suffix entries. Aliases, related containers and multiple samples of one suffix are separate cases. A missing suffix denotes a named file, directory or example outside the suffix list. This tracks observed routes and errors. It cannot certify pixel or semantic fidelity.

- `measured` marks the 950 matched single cases. In batches, three of these reached the 60-second limit in the earlier build. The `ten_baseline` column marks those timeouts. The newer build settled those groups in 113 ms (editors), 167 ms (SeqDiag) and 109 ms (Excalidraw JSON). Their ratios are blank.
- `added` records 12 further usable observations without a comparable earlier route. These include DDS, six optical formats, multi-board EasyEDA Pro, MPEG elementary video, Xournal with all page textures and two more guide examples. Across all 962 currently timed cases, 827 showed content in under 16 ms, 776 settled in under 16 ms and all 962 reopened in under 16 ms.
- The remaining 20 cases have no timing credit. Three raw I/Q examples reached generic strips, five RAW files offered metadata only, three package members opened separately as text and the analysis recipe offered a summary. Two partial samples lack reMarkable paper artwork or a 3DXML saved picture. Five related containers probed routing for IDW, PSM, DFT, PPS and EWPRJ. One system card is a mock. The sweep never reads a live device.

Every timed column ends in `_before_ms` or `_after_ms`. The adjacent `_speedup` is a ratio. The `ten_` prefix measures an entire batch of separate copies. Times within a batch overlap.

- `content` records the first trial's time until every row has content. The newer harness also waits for required text, font, binary and MIDI rasters where the earlier harness could count a summary. With the earlier summary rule, the newer single median would be 0.946 ms and the number under 16 ms is unchanged.
- `settled` is first-trial completion. `reopen` is the median completion time on trials two and three with new browser state and reusable caches.
- `redraw` takes the median of ten loaded frames per trial, then the median across trials. `peak` is the longest frame across all three trials. Both measure wall time on the UI thread and can include scheduling waits.

## Repeating the captures

Build the usual native helpers and install the readers you want to exercise as described in the [setup guide](../README.md). The benchmark uses a native release binary with the docs feature. It needs neither a browser nor a compositor. The Python driver prepares fixtures outside the timer. The measured code is the file manager's normal List view, including any workers that reader actually uses.

```sh
cargo build --release --locked -p clip-file-manager -p clip-preview-exec \
    -p clip-archive-worker -p clip-media-worker -p clip-diagrams -p little-clip-scene \
    -p little-clip-core -p clip-file-formats -p clip-table-worker -p clip-font-worker \
    -p clip-scad-worker --features clip-file-manager/docs
python3 scripts/strip_benchmark.py --repeat 3 > target/strips.jsonl
python3 scripts/strip_benchmark.py --batch 10 --repeat 3 \
    --interval-us 16667 --select '^(pdf|raster|audio|source-rs|coreldraw)$'
python3 scripts/strip_benchmark.py --mixed --repeat 7 \
    --select '^(raster|sgi|audio|source-rs|cart-nes|desktop-entry|calendar|sheet|midi|subtitles)$'
python3 scripts/strip_benchmark.py --manifest groups.json --batch 10 --repeat 3
python3 scripts/strip_benchmark.py --batch 10 --scroll-frames 90 --select '^raster$'
```

Use `--manifest samples.json --show-missing` to substitute a local JSON object mapping case names to ordinary file paths. Resolve relative paths from the working directory. Use trusted fixtures. The JSON lines may contain file metadata, paths and error messages. Keep captures private. The checked-in table excludes those strings, the local manifest and all media. A default run generates the guide cases. The later sweep used 376 guide cases, 337 sample files, 90 language aliases, 130 generated inputs and 49 targeted probes using local test files, installed sample documents, and small constructed examples. Some probes exercise only a format family's common container. Suffix coverage counts attempts, uses the longest matching suffix and treats the numeric Multisim and Touchstone families as wildcards. It cannot establish compatibility with every variant, ambiguous name, or file size.

With `--manifest groups.json --batch N`, supply a JSON array of exactly N distinct file paths per key. For instance, `{"drawings": ["one/board.svg", "two/board.svg"]}` works with `--batch 2`. Put companions next to their respective files. The benchmark reads these paths in order, leaves their directories alone and rejects duplicate files, including hard links. For generated fixtures, `--batch` copies the private fixture directory per row to preserve companions. Mixed mode displays the selected distinct examples together.

The process warms fonts and workers on one text row. Each trial starts with a new browser state and reuses the egui context. Temporary XDG directories reset per invocation. The first trial can reuse OS pages, earlier process initialization and shared helper caches. A repeat can additionally reuse saved artifacts for that source.

`first_summary_us` records the earliest usable summary, `first_content_us` waits for the row's required raster, and `first_timeline_us` tracks video timeline textures separately from posters. A null entry means none was observed. `ready_us` records the entire group settling. To test retirement and return, use `--scroll-frames` with a batch or a mixed list. Read `scroll_us` for time spent drawing each frame and `coverage` for pairs of loaded and visible row counts. Rows can leave the viewport before their workers finish. Scroll runs omit the settlement timer.

The timer starts after directory enumeration and row layout setup. It ends after the workers settle and List composes and tessellates the resulting rows. Fast polling waits 200 µs between busy frames, increasing to 2 ms after 50 ms. Timings include scheduling, polling and texture preparation. They exclude application launch, GPU submission and display presentation. `peak_us` is the longest wall time inside one frame. `peak_frame` counts from one and `peak_thread_us` reports the UI thread's CPU time during that same frame. A large gap can reflect waiting or preemption. `max_thread_us` is the maximum UI CPU time across all frames. Scroll traces pair each `scroll_us` measurement with its `scroll_thread_us` value. Inspect the `rows` objects, page counts and errors before comparing timings. The harness measures the observed route and worker outcome. It does not compare rendered pixels or measure full studios, Canvas pan speed, scroll latency or screen refresh.

For CPU profiles, prefix the same invocation with `perf record -e cycles:u -F 297 --` and inspect both parent and child processes with `perf report`. Use `perf stat -e cycles:u,instructions:u,cache-misses:u,branches:u,branch-misses:u --` for matched runs. Separate the cost of first publication from the cost of a cached redraw by changing `--redraws`. The [Algorithmica performance guide](https://en.algorithmica.org/hpc/) is useful background for interpreting those experiments.
