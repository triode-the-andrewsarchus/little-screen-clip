# Files strip timings

This is a local Linux release-build snapshot on a Ryzen 9 5900XT (16 cores, 32 threads) with local NVMe storage. The [case table](strip-performance-dev.csv) is sorted by time to a settled List row. The [format inventory](file_types-dev.md) describes what the readers actually support.

## Where time went

The sweep attempted 980 cases covering all 945 checked suffix entries in the inventory and every interactive strip example. The count includes aliases, containers, and several formats sharing a decoder or suffix. Of the 950 cases with a usable timing, **667 (70%) settled in under 16 ms on the first observation**. Their median was 1.78 ms and the 95th percentile was 338 ms. A separate three-trial run of the guide examples had 290 of 370 measured examples below 16 ms on first observation and 314 of 370 by the median of three trials.

After loading, all 950 median single-row redraws took less than 0.3 ms. The 95th percentile of those medians was 0.102 ms. Eight measured cases had at least one frame longer than 16 ms during loading. Those included Office documents, MXF and a notebook. Recording a long wall-clock frame identifies a place to investigate. It cannot distinguish CPU work from OS scheduling delays.

| Remaining cost | Example first observations | What to investigate |
| --- | --- | --- |
| Office conversion | ODP 1.75 s, ODT 1.67 s, DOCX 1.66 s | LibreOffice startup and conversion dominate. Reuse the saved PDF for the same source. Keep private profiles and isolation if experimenting with process reuse. |
| GIMP composite | XCF 1.63 s | Even with fewer plug-ins, initializing the application costs more than painting a tiny composite. A repeat with a cached thumbnail took about 1 ms. |
| Geometry and scenes | STEP 1.15 s, OpenSCAD 726 ms, Gaussian PLY 597 ms | Conversion, loading geometry and preparing multiple views. The ordinary mesh example took 1.9 ms. Measure by scene complexity and distinguish first visible view from all views ready. |
| Camera RAW | FFF 988 ms, CR3 420 ms, NEF 372 ms | Header, embedded preview and metadata paths can involve separate helpers. Repeated CR3 and NEF took about 5 ms. Keep development of sensor pixels out of the thumbnail path. |
| Imported graphics | CGM 954 ms, CDR 483 ms | Isolated vector conversion. EMF, WMF and CDR still took about 480 ms by guide median. Inkscape startup remains even if the wrapper moves to Rust. |
| Scientific arrays | Weather data 653 ms, Zarr 537 ms | Isolated readers and Python library initialization. Separate import time from decompression before replacing a reader. |
| Short movies | WebM 966 ms, MP4 188 ms | Stream probing, decoder startup and timeline sampling. Resolution, codec, length and seek costs matter. |

## Changes measured

Before runs used commit `6700ee69d` with the headless timing hooks. After runs include the changes in this pass. Times are milliseconds, rounded. The ten-row columns below use fast polling and the median of three batches of separate copies. First-open comparisons use the same files and independent temporary cache directories. Measurements from separate runs naturally vary.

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

## Reading the case table

Times use microseconds. `first_us` is the first settled observation, `redraw_us` the median of ten additional frames, and `peak_frame_us` the longest single frame including loading. `guide_median_us` is from three trials in the separate guide run. `ten_*` contains batch medians where sampled. The 60 Hz baseline used two trials. Blank fields are unmeasured. `timeout` denotes the 60-second limit. The TIFF, GenCAD and three-port Touchstone samples were rechecked individually after the main sweep. A missing suffix denotes a named file, directory or example outside the suffix list.

Only `measured` cases contribute to the headline latency counts. This records completion of a usable route, including intended code, text, byte and saved-preview views. It cannot certify semantic fidelity. The other 30 cases are retained so that failures and incomplete previews stay visible.

- `generic` covers DDS, six optical formats and three raw I/Q examples that reached byte or text strips. Manual I/Q opening and optical viewers are separate operations.
- `metadata` covers five RAW samples without embedded previews. `summary` marks the analysis recipe. `member-text` covers three package metadata files shown separately.
- `partial` includes a Xournal file with 10 of 11 page textures, a reMarkable input missing paper artwork, and a 3DXML package without a saved picture. `error` marks an MPEG elementary stream with no duration. `rejected` marks a multi-board EasyEDA Pro project requiring a single-board export.
- `related-file` indicates a related container used to probe routing for IDW, PSM, DFT, PPS and EWPRJ. Their native variants still need representative examples. `mock` is the documentation system card. The sweep never reads a live device.

## Repeating the captures

Build the usual native helpers and install the readers you want to exercise as described in the [setup guide](../README.md). The benchmark uses a native release binary with the docs feature. It needs neither a browser nor a compositor. The Python driver prepares fixtures outside the timer. The measured code is the file manager's normal List view, including any workers that reader actually uses.

```sh
cargo build --release --locked -p clip-file-manager -p clip-preview-exec \
    -p clip-archive-worker -p clip-media-worker -p clip-diagrams -p little-clip-scene \
    -p little-clip-core \
    --features clip-file-manager/docs
python3 scripts/strip_benchmark.py --repeat 3 > target/strips.jsonl
python3 scripts/strip_benchmark.py --batch 10 --repeat 3 \
    --interval-us 16667 --select '^(pdf|raster|audio|source-rs|coreldraw)$'
python3 scripts/strip_benchmark.py --mixed --repeat 7 \
    --select '^(raster|sgi|audio|source-rs|cart-nes|desktop-entry|calendar|sheet|midi|subtitles)$'
python3 scripts/strip_benchmark.py --manifest groups.json --batch 10 --repeat 3
python3 scripts/strip_benchmark.py --batch 10 --scroll-frames 90 --select '^raster$'
```

Use `--manifest samples.json --show-missing` to substitute a local JSON object mapping case names to ordinary file paths. Resolve relative paths from the working directory. Use trusted fixtures. The JSON lines may contain file metadata, paths and error messages. Keep captures private. The checked-in table excludes those strings, the local manifest and all media. A default run generates the 374 guide cases. The larger local corpus adds 337 sample files, 90 language aliases, 130 generated inputs and 49 targeted probes using local test files, installed sample documents, and small constructed examples. Some probes exercise only a format family's common container. Suffix coverage counts attempts, uses the longest matching suffix and treats the numeric Multisim and Touchstone families as wildcards. It cannot establish compatibility with every variant, ambiguous name, or file size.

With `--manifest groups.json --batch N`, supply a JSON array of exactly N distinct file paths per key. For instance, `{"drawings": ["one/board.svg", "two/board.svg"]}` works with `--batch 2`. Put companions next to their respective files. The benchmark reads these paths in order, leaves their directories alone and rejects duplicate files, including hard links. For generated fixtures, `--batch` copies the private fixture directory per row to preserve companions. Mixed mode displays the selected distinct examples together.

The process warms fonts and workers on one text row. Each trial starts with a new browser state and reuses the egui context. Temporary XDG directories reset per invocation. The first trial can reuse OS pages, earlier process initialization and shared helper caches. A repeat can additionally reuse saved artifacts for that source.

`first_content_us` records the first frame with useful content per row. A null entry means none was observed. `ready_us` records the entire group settling. To test retirement and return, use `--scroll-frames` with a batch or a mixed list. This moves a short viewport down and back at a target of 60 Hz. Read `scroll_us` for time spent drawing each frame and `coverage` for pairs of loaded and visible row counts. Rows can leave the viewport before their workers finish. Scroll runs omit the settlement timer.

The timer starts after directory enumeration and row layout setup. It ends after the workers settle and List composes and tessellates the resulting rows. Fast polling waits 200 µs between busy frames, increasing to 2 ms after 50 ms. Timings include scheduling, polling and texture preparation. They exclude application launch, GPU submission and display presentation. `peak_us` is the longest wall time inside one frame. `peak_frame` counts from one and `peak_thread_us` reports the UI thread's CPU time during that same frame. A large gap can reflect waiting or preemption. `max_thread_us` is the maximum UI CPU time across all frames. Scroll traces pair each `scroll_us` measurement with its `scroll_thread_us` value. Inspect the `rows` objects, page counts and errors before comparing timings. The harness measures the observed route and worker outcome. It does not compare rendered pixels or measure full studios, Canvas pan speed, scroll latency or screen refresh.

For CPU profiles, prefix the same invocation with `perf record -e cycles:u -F 297 --` and inspect both parent and child processes with `perf report`. Use `perf stat -e cycles:u,instructions:u,cache-misses:u,branches:u,branch-misses:u --` for matched runs. Separate the cost of first publication from the cost of a cached redraw by changing `--redraws`. The [Algorithmica performance guide](https://en.algorithmica.org/hpc/) is useful background for interpreting those experiments.
