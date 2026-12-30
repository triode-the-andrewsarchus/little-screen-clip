# Runtime Python in file readers

This audit covers loading files in Files, the shared readers used by Canvas, and related indexing and studio paths. The docs site generator, test fixture scripts, build tools and user-authored scripts have different requirements. See the [format inventory](file_types-dev.md) for feature coverage.

## What to use for a new format

1. Check the existing Rust readers for the container, metadata, image or event stream. Keep recognition cheap. If a native codec needs isolation, pass the pinned input through the existing cancellable worker and sandbox. A subprocess can be worthwhile even when a Rust parser exists.
2. If a Python library provides a capability the workspace lacks, name that capability and the alternative considered. Record what still works without the library. Measure a cold open and repeated requests on a small file, including interpreter startup. Count launches for a visible folder, a board, a page change or a search cursor as applicable.
3. Keep malformed-input limits, source identity checks, cancellation, isolation and explicit partial results in any replacement. Compare real files as well as controlled fixtures. A faster reader that silently omits records or changes the image orientation is a regression.

## What to replace first

These are candidates for follow-up work. The existing readers below still use Python.

| Priority | Call path | Why it matters and what to reuse |
| --- | --- | --- |
| 1 | [Search text extraction](../crates/clip-search/src/reader.rs) → [documents.py](../scripts/search_model/documents.py) | Plain text, Markdown, CSV and logs can start a process per extraction. Implement the plain text branch alongside the Rust RTF path. Preserve BOM and NUL handling, decoding errors, byte limits, cursor semantics and coverage. For Office documents, avoid rebuilding all slide or sheet parts at each cursor. |
| 2 | [Application packages](../crates/clip-file-formats/src/inspection/software.rs) | JAR, WAR, EAR, XPI, CRX, APK, APPX and MSIX pay for all five scripts and libarchive initialization. Start with ordinary ZIP manifests using core `zip_content`, the existing XML readers and `serde_json`. Check entry limits, signed CRX prefixes, Android binary XML, icon bounds and repeated names. |
| 3 | [Design files](../crates/clip-file-formats/src/inspection/design.rs) and [saved artwork](../crates/clip-file-formats/src/inspection/artwork.rs) | Affinity Photo, Designer and Publisher previews use saved byte ranges. Dreams uses embedded PNG recovery. Use bounded offsets, CRC validation and Rust thumbnails. Sketch and IDML are ZIP with JSON or XML. Pixelmator, Pixlr and Clip Studio also need bundle, SQLite or zlib handling. Retain read-only database isolation. |
| 4 | [Packed members](../crates/clip-file-manager/src/file_manager/container_preview/inventory/packed.rs) and package inventory | RAR, 7z and CAB member listing, snapshot and selection call a libarchive bridge. Share one isolated worker with RPM, DEB and CAB inventory. Arch tar packages already have Rust tar, XZ and Zstandard building blocks. ZIP and TAR browsing are already native. |

## Where a native tool still does useful work

| Files | What Python does now | Next step |
| --- | --- | --- |
| ISO, SquashFS, AppImage, DMG, IMG and MSI | Reads headers and drives 7-Zip. MSI can launch it once per stream. | Call the sandboxed tool directly and batch stream requests. Evaluate the existing CFB reader for MSI. |
| WordPerfect, Pages and Keynote | Calls the document import tools and reads XML, ZIP and property lists. | Keep the importers and move orchestration to Rust. |
| DPX, HEICS and HEIFS | Parses headers and calls FFmpeg and FFprobe. | Reuse direct codec workers. Test alpha, track selection and variable frame timing. |
| DjVu, XPS and OpenXPS | Calls DjVu tools or xpstopng, parses page metadata and uses Pillow. | Keep the tools and decode bounded results with Rust. |
| AI, EPS, CDR, EMF, WMF and CGM | Calls Poppler, Ghostscript, Inkscape or librsvg and reads saved previews. | Prefer saved images. Measure converter time separately before porting the wrapper. |
| Lottie | Reads ZIP and JSON and calls a native animation library. | Keep native code isolated if the bridge is replaced. |
| DAE, 3DS, X3D, JT and IFC | Converts scenes through Assimp, NumPy and intermediate representations in [the scene reader](../crates/little-clip-core/src/presentation/model3d/scene.rs). | Reduce extra conversions first. Preserve groups, materials and transforms. |
| Editable PDF pages | PyMuPDF and Pillow extract page layout in [the PDF studio](../crates/clip-studios/src/pdf_view/document_tools.rs). | Cache layout by document revision and page. This is separate from PDF thumbnail strips. |

## Where Python supplies a specialist library

- Keep fontTools for PFA, PFB and SFD outline conversion until a replacement handles the same definitions. Keep KLayout for chip layouts, GIMP for XCF composites and specialist CAD, scene and diagram adapters where their importers provide missing format support.
- The scientific readers use NumPy with h5py, pyhdf, netCDF4, SciPy, Zarr or ecCodes for HDF, NetCDF, MATLAB, Zarr and GRIB. The table readers use PyArrow or DuckDB for Parquet, Arrow, Feather and DuckDB. Existing native readers cover only subsets. Check repeated launches for slices, pages and directory Zarr planning before changing engines.

## Local measurements

Measurements used small stored fixtures on one Linux machine. For the Python paths, launch a fresh Bubblewrap worker with a pinned file, the production scripts and their resource limits. Capture output, discard one warm-up, then take the median of three launches. These are worker times with a warm filesystem cache, excluding UI and queueing. The audit exercised 55 fixture paths. They do not measure large-file throughput.

| Sample or control | Median elapsed time |
| --- | ---: |
| Sandbox running `true` | 5 ms |
| Sandbox running empty Python | 16 ms |
| Shared artwork packet imports alone | 37 ms |
| IDML, Sketch, Affinity Designer or Clip Studio | 40–42 ms |
| ZIP application packages | 53–57 ms |
| Disk and installer samples | 58–71 ms |
| HEIF sequences | 122 ms |
| WMF, EMF, CDR and CGM conversion | 441–690 ms |

The controls overlap. Do not add their times.

In a separate check during a workspace build, a pinned 1 KiB text file took 50 ms through the search helper. A synthetic 12-slide PPTX took 691 ms to visit all 12 cursors sequentially. Each request rebuilt the parts list before returning one slide. Listing a small Cabinet fixture through the Files libarchive bridge took 29 ms. These measurements used the actual helper scripts and arguments with inherited file handles, one warm-up and three measured runs. They exclude the coordinator and UI. The scene and PDF recommendations come from call paths alone.

## Migrated in this pass

[BPG, JPEG XR and HD Photo](../crates/clip-file-formats/src/inspection/special_raster.rs) now parse headers in Rust. BPG prepares HEVC data for sandboxed FFmpeg. JPEG XR and HD Photo use sandboxed JxrDecApp with a pinned temporary TIFF and bounded Rust conversion. These paths work with Python disabled. Missing codecs leave header details available.

The original Python workers took 76–78 ms on `peaks.jxr` and `aurora.wdp`. With the Rust reader in a debug build, the same fixtures took about 7–10 ms including the decoder, TIFF handling and thumbnail generation. The timings use different host harnesses and are indicative. Check pixel output and reader time separately.
