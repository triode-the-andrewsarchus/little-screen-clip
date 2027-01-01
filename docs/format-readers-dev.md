# Runtime Python in file readers

This audit covers loading files in Files, the shared readers used by Canvas, and related indexing and studio paths. The docs site generator, test fixture scripts, build tools and user-authored scripts have different requirements. See the [format tracker](file_types-dev.csv) for feature coverage.

## Reading the format tracker

Use **Category** and **Extension** together. Each alias has its own row. A suffix such as `.csv` can identify a spreadsheet, waveform, radio channel list or trajectory depending on its contents. Named files and patterns keep their spelling. A trailing slash identifies a directory. Brackets describe a format with no fixed filename.

Read each capability independently. Filter for `FALSE` to find gaps and leave `N/A` out of coverage totals.

- `TRUE` means matching content has a working route. Check **Notes** for required helpers and limits. A generic text or byte fallback alone does not qualify a new format.
- `FALSE` means the feature would make sense and is missing. Keep it here even if the reader or editor would be difficult to build.
- `N/A` means there is no useful or appropriate action for this format in that view. Opening a folder navigates into it. Compiled programs, firmware and captured traces are inspection targets. Private keys, account records and live kernel interfaces stay off passive displays.

A copied path counts for the little screen. A rarely copied file can still have a useful card. A companion file without a meaningful standalone preview can be `N/A` there while the full viewer reads the complete set. These values track intended coverage. Runtime access checks live in the readers.

- **File strip** covers content shown in the [Files list](File%20Manager/file-strips-user.md), including a recognized source excerpt, saved thumbnail or decoded metadata.
- **Big viewer** means opening the file brings up a built-in reader or studio. External handoff and ordinary folder navigation are excluded.
- **Canvas** covers a preview or focused reader for a [local JSON Canvas attachment](Studios/documents-user.md#json-canvas). Focused readers are read-only. Linked content stays within the board or vault, and loading a website takes an explicit action.
- **Little screen** means a single file on the clipboard can display content, including a source excerpt or still frame. A filename or count alone is insufficient.
- **Big viewer editing** means the opened session can change content. Raster edits to a composite or developed RAW image count even when the result must be saved separately. Changing playback, visibility or preview settings, renaming and exporting an unchanged selection do not count.

The [timing guide](strip-performance-dev.md#format-tracker-timings) explains the two millisecond columns and how to refresh them. Update the affected capabilities when a reader changes.

To compare formats, select two to eight ordinary files in Files and choose **File → Compare selected files**. **Decoded fields** compares available properties and **Compare bytes** opens an aligned diff at the chosen offset. Waveforms share an elapsed time axis and channels with the same unit share a scale. Preliminary properties are labeled until the full recording has been scanned.

### Shared reader limits

See [optional file readers](../README.md#optional-file-readers) for installation and the [diagram editor catalog](diagrams/diagram-editors-user.md) for supported standalone files and Markdown blocks.

- **Camera RAW** strips try embedded JPEGs first and queue a reduced sensor render if necessary. Picture Studio and focused Canvas cards can use FlashRAW with isolated LibRaw fallback, including half-size development for large sensors. Photos uses embedded images. ExifTool provides selected EXIF, IPTC and XMP fields. Sidecars stay separate.
- **Font comparison** samples up to 16 outline faces, name and layout records, declared table checksums and a subset of advances. Bitmap comparisons include pixel fingerprints and glyph metrics. AFM and PFM use their named records. Use the byte diff to check for identical files.
- **3D scene conversion** runs offline in bubblewrap with limits of 96 MiB of input, one million triangles and 16 texture tiles.
- **Electronics** drawings support aligned artwork comparisons for KiCad, Gerber, Excellon, LTspice and compatible imported designs. Projects and library indexes use decoded fields. Board conversion needs KiCad 10 or later and bubblewrap.
- **Archives and disk images** count listed files once in size maps and leave uninspected ranges unknown. Passive previews do not mount images, run code, request external media or contact trackers.
- **Boot files** require a matching name and signature. Strips and Canvas omit the full symbol index. Input and decompression each allow 256 MiB, maps 48 MiB and menus 1 MiB. The boot archive reader allows 64 layers and 65,536 entries. The index allows 524,288 items and 24 MiB for names.

## What to use for a new format

1. Check the existing Rust readers for the container, metadata, image or event stream. Keep recognition cheap. If a native codec needs isolation, pass the pinned input through the existing cancellable worker and sandbox. A subprocess can be worthwhile even when a Rust parser exists.
2. If a Python library provides a capability the workspace lacks, name that capability and the alternative considered. Record what still works without the library. Measure a cold open and repeated requests on a small file, including interpreter startup. Count launches for a visible folder, a board, a page change or a search cursor as applicable.
3. Keep malformed-input limits, source identity checks, cancellation, isolation and explicit partial results in any replacement. Compare real files as well as controlled fixtures. A faster reader that silently omits records or changes the image orientation is a regression.

## Readers that no longer need Python

| Path | What runs now |
| --- | --- |
| [Vector drawings](../crates/clip-file-formats/src/inspection/artwork/vector.rs) | Rust reads AI, EPS, CDR, EMF and WMF headers and records. Saved CorelDRAW previews, placeable WMF polygons with a null pen, and simple EMF fill paths with solid brushes need no converter. Text, bitmaps, unsupported transforms or other unhandled records send the entire metafile to Inkscape. For a single page, libcdr's `cdr2xhtml` can skip Inkscape. Poppler, Ghostscript, Inkscape and librsvg run in separate sandboxes as needed. |
| [Packed archives](../crates/clip-archive-worker/src/main.rs) | The disposable Rust worker uses [rs-libarchive](https://docs.rs/rs-libarchive/0.1.0/archive/) for RAR, 7z and Cabinet members, including CBR and CB7 pages. It opens only the pinned input, enables only the requested format and streams ordinal headers and selected bytes to Files. The host still checks names, duplicates and snapshot limits. |
| [Search text](../crates/clip-search/src/reader/documents.rs) | The disposable Rust search reader handles plain text, Markdown, CSV, logs, source code and HTML. It checks BOMs and embedded NULs, bounds UTF-8 output and reports partial coverage. |
| [Office search](../crates/clip-search/src/reader/documents/office.rs) | DOCX, ODT, PPTX and XLSX share a bounded extraction. The reader returns up to 512 parts within one 8 MiB text budget. Indexing, literal search and answers keep separate part locations and consume subsequent cursors from that result. A fresh request still validates the source. |
| [Application packages](../crates/clip-file-formats/src/inspection/software/applications.rs) | JAR, WAR, EAR, XPI, CRX, APK, AppX and MSIX use a bounded ZIP index, manifest parsers and Rust icons. Fixed single-volume ZIP64 is supported for package indexes. Signature presence does not establish trust. |
| [Arch packages](../crates/clip-file-formats/src/inspection/software/arch.rs) | Zstandard and XZ feed a streaming TAR inventory. The limits are 512 MiB compressed, 128 MiB decoded, 2 MiB per candidate and eight seconds. Links and install scripts are data only. |
| [MSI](../crates/clip-file-formats/src/inspection/software/msi.rs) | The Rust CFB reader checks the installer directory and reads a fixed set of table streams. This avoids a 7-Zip launch per stream. Inputs are capped at 512 MiB. Unknown code pages fall back to Windows-1252. |
| [Filesystems](../crates/clip-file-formats/src/inspection/software/filesystem.rs) and [disk images](../crates/clip-file-formats/src/inspection/software/disk.rs) | Rust checks headers and geometry for ISO, SquashFS, type 2 AppImages, DMG and IMG. Sandboxed 7-Zip supplies inventories and selected AppImage artwork with one shared deadline. Images stay unmounted. |
| [Design documents](../crates/clip-file-formats/src/inspection/design.rs) | Affinity reads the current save's thumbnail pointer. Legacy Pixlr PXD decodes bounded zlib records and the ARGB composite. Pixelmator Pro shares the PXD extension. The isolated Rust [design worker](../crates/clip-file-formats/src/bin/clip-design-worker/main.rs) reads Classic and Pro layer indexes and saved composites for Files strips and Canvas. It opens a read-only SQLite snapshot and prefers the smaller Quick Look thumbnail. |
| [dotLottie](../crates/clip-lottie-worker/src/main.rs) | The sandboxed worker reads only the package manifest and the selected animation JSON. It calls [tlottie](https://github.com/dkaraush/tlottie) directly to render up to 12 strip frames or 64 viewer frames per request. It flags omitted raster layers and never follows external references. |
| [Artwork](../crates/clip-file-formats/src/inspection/artwork.rs) | Sketch and IDML read package metadata, saved previews, layout and style information. IDML links remain references. Procreate Dreams checks PNG chunks and CRCs within two bounded windows. |
| [Still images](../crates/clip-file-formats/src/inspection/special_raster.rs) | BPG sends each first-frame plane to the sandboxed `clip-media-preview` HEVC decoder, with the FFmpeg CLI as fallback. For JXR and WDP, JxrDecApp writes a seekable TIFF on the sandbox’s private tmpfs. Files receives at most 32 MiB through stdout. The launcher only passes a pinned, read-only source. Rust parses headers even if the codec is unavailable. SGI, XPM and XBM use the shared Rust image pipeline. |
| [DPX](../crates/clip-file-formats/src/inspection/artwork/film.rs) and [HEIF sequences](../crates/clip-file-formats/src/inspection/heif.rs) | Rust reads frame metadata and dispatches FFmpeg directly in Bubblewrap. HEICS and HEIFS also use FFprobe for tracks, alpha and frame timing. |
| [Fixed pages](../crates/clip-file-formats/src/inspection/paging/documents.rs) | DjVuLibre and xpstopng render the requested page in isolation. Rust reads XPS and OpenXPS document order and limits the decoded image. |
| [WordPerfect, Pages and Keynote](../crates/clip-file-formats/src/inspection/artwork/office.rs) | Rust reads the container, property lists and saved previews, then interprets events from isolated libwpd and libetonyek tools. Large documents can still spend most of their time inside the importer. |

## Remaining Python dependencies

| Path | Reason and next step |
| --- | --- |
| [Binary CGM](../crates/clip-file-formats/src/inspection/artwork/vector/metafile.rs) | Rust counts pictures and records and renders single version 1 pictures made of solid, direct-color polygons with default integer precision. Other drawings go through Inkscape and its `cgm_input.py` extension. Metadata stays available when the extension is missing. |
| [Package inventories](../crates/clip-file-formats/src/inspection/software.rs) | DEB, RPM and the Cabinet software report use system libarchive. A standalone build missing the adjacent `clip-archive-worker` can also [read packed archives](../crates/clip-file-manager/src/file_manager/container_preview/inventory/packed.rs) with Python and libarchive. Build the worker alongside Files to avoid this fallback. A failed native read never retries in Python. |
| Clip Studio Paint and Pixelmator | The isolated Python reader still handles Clip Studio databases and Pixelmator’s full layer viewer, including layer geometry, bitmaps and archived drawing commands. Passive Pixelmator previews use this reader if the Rust worker is missing or explicitly defers an unsupported TIFF layout to Pillow. Crashes, timeouts and rejection of the index do not trigger a retry. |
| DAE, 3DS, X3D, Blender and IFC | [The scene worker](../crates/little-clip-scene/src/bin/assimp/mod.rs) reads the isolated Assimp export in Rust, including the hierarchy, materials, map atlas and storeys. The Blender importer accepts plain, gzip and Zstandard projects with a 96 MiB limit on both encoded and expanded data. It imports static geometry without staging companion files or running project scripts. The viewer keeps the embedded picture if import fails. An installation missing `clip-scene-worker` can still use the Python adapter. IFC and IFCZIP projects that Assimp cannot import can use IfcOpenShell. See the [matched timings](strip-performance-dev.md#assimp-scenes). |
| USD, USDA, USDC and USDZ | The [Rust scene worker](../crates/little-clip-scene/src/bin/usd/mod.rs) handles single-layer meshes, basic solids, transforms, visibility and diffuse materials at the stage start time. It reads an in-memory layer with filesystem resolution disabled. Textures come from the package or from files the host admitted into the sandbox. Composed stages, unsupported material graphs and missing workers still use Python OpenUSD. |
| JT | [The scene adapter](../crates/little-clip-core/src/presentation/model3d/scene.py) uses the specialized cq_jt decoder. |
| Editable PDF pages | [The PDF studio](../crates/clip-studios/src/pdf_view/document_tools.rs) uses PyMuPDF and Pillow for layout. Cache by document revision and page if repeated calls dominate. PDF thumbnail strips use a separate path. |

## Where Python supplies a specialist library

- For BlockDiag, ActDiag, SeqDiag, NwDiag, PacketDiag and RackDiag, Files first attempts [Rust strip layout](../crates/clip-diagrams/src/diagram/blockdiag/preview.rs) in the isolated worker. It reuses the source scanner and bundled font metrics. Inputs over 32 KiB, unsupported labels, fonts and layout features send the whole drawing to the reference companion. Keep Python/Pillow for those cases and for the editor and export. [Paired release measurements](strip-performance-dev.md#blockdiag-family) include both approaches.
- `clip-font-worker` converts standard Type 1 PFA and PFB outlines and FontForge SFD foregrounds to bounded OpenType faces in a read-only sandbox. Keep fontTools for unusual transforms, multiple masters, unsupported sources and installations without the worker.
- Keep KLayout for chip layouts, GIMP for complex XCF composites and specialist CAD, scene and diagram adapters where their importers provide missing format support.
- The [native array readers](../crates/clip-file-formats/src/inspection/arrays/native.rs) handle common numeric MATLAB Level 5, classic NetCDF, Zarr v2/v3 and GRIB inputs. They use positional reads and limit ordinary file inputs to 16 MiB. Directory Zarr has separate limits for metadata and requested chunks. Unsupported catalogs go to the specialist reader as a unit so variable indices and slice selection stay consistent.
- The [weather reader](../crates/clip-file-formats/src/inspection/arrays/native/grib.rs) samples simple packing at the requested pixels. It accepts twelve pressure-level fields on regular latitude–longitude grids with explicit spacing. See the [GRIB1 packing rules](https://www.nco.ncep.noaa.gov/pmb/docs/on388/section4.html) and the GRIB2 [grid](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp3-0.shtml), [product](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp4-0.shtml) and [packing](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-0.shtml) templates. Bitmaps, unknown tables, nonstandard scans and other products use ecCodes. The ignored `native_grids_match_eccodes_for_every_fixture_plane` test checks both editions against the isolated reader.
- The read-only `clip-table-worker` sandbox samples a single strided plane from small (≤16 MiB) dense numeric HDF5, NetCDF-4 and MATLAB 7.3 files. It declines a whole catalog when it cannot preserve field order, shape, units or missing-value rules. Keep NumPy, h5py, pyhdf, netCDF4, SciPy, Zarr and ecCodes for larger files, HDF4, specialized layouts and installations without the worker.
- `clip-table-worker` reads flat Parquet, Arrow IPC and Feather v2 pages in the read-only sandbox. Keep PyArrow for specialized columns and installations without the worker. DuckDB still uses its Python reader.

## Measurements before migration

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

In a separate check during a workspace build, a pinned 1 KiB text file took 50 ms through the search helper. A synthetic 12-slide PPTX took 691 ms to visit all 12 cursors sequentially. Each request rebuilt the parts list before returning one slide. Listing a small Cabinet fixture through the Files libarchive bridge took 29 ms. These historical measurements used the actual helper scripts and arguments with inherited file handles, one warm-up and three measured runs. They exclude the coordinator and UI. The scene and PDF recommendations come from call paths alone.

## Follow-up measurements

These are warm-cache observations on the same Linux machine. The new readers ran in debug builds. Small samples emphasize startup cost. Differences in harnesses and system load make these indicative timings.

| Sample | Previous worker | New reader |
| --- | ---: | ---: |
| 1 KiB plain text | 50 ms | 17 ms |
| All 12 PPTX slides | 691 ms | 22 ms |
| Eight small ZIP application formats | 53–57 ms | 0.6–0.9 ms |
| Atlas MSI installer | 71 ms | 0.6 ms |
| Atlas IMG and DMG volumes | 58–60 ms | 17–29 ms |
| ISO and SquashFS samples | 60–61 ms | 11–14 ms |
| Affinity Designer, Sketch and IDML fixtures | 40–42 ms | 0.2–2.7 ms |
| JPEG XR and HD Photo | 76–78 ms | 7–10 ms |
| DPX test bars and a 10-bit RGB image | 133–161 ms | 50–65 ms |
| HEICS and HEIFS, side-by-side run | 159–172 ms | 90–95 ms |
| DjVu and XPS strips | 81–90 ms | 17–22 ms |
| WordPerfect, Pages and Keynote examples | 46–48 ms | 6–10 ms |

The new search times include Files process startup, guarded reads and a JSON round trip. The old times counted just the Python children. The first new calls took 20 ms and 31 ms respectively. All 12 slides now arrive in one reply. For previews, compare pixels, layer names, text order and partial-coverage flags in addition to elapsed time. Test missing codecs separately from the absence of Python.
