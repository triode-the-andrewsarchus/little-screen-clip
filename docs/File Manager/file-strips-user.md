# File preview strips

In List view, each strip shows a file’s contents alongside its name. Choose a section to browse its strips, or search for a format or extension. Files checks the contents when several formats share a name. A damaged, unsupported or incomplete file can fall back to a simpler row.

## Audio and video

### Reading a timeline

Time runs from left to right. Each timeline fits its own duration, so the same distance can cover seconds in one row and minutes in another. Hover over the tallest part of the subtitle strip to read the overlapping cues.

- **Audio waveform** Look to the right of the cover art or file icon. Height shows peak amplitude. Red emphasizes bass, green the midrange and blue the treble. In the sweep below, watch the color change as the pitch rises.
- **MIDI piano roll** Each bar starts when a note begins and extends for its duration. Higher notes sit higher in the strip. Colors distinguish track and channel combinations. A wide pitch range can put some notes outside the visible window.
- **Captions and video** Caption bars cover the time each cue is on screen. Gaps mean no cue is active. The video strip condenses frames into narrow columns. Hover at a color change to inspect the corresponding frame.
- **Selecting a passage** Drag across audio or MIDI to mark a range. In desktop Files, click to play from a point, press **Space** to play a selected passage once, or use **Ctrl+C** to copy it. A vertical line tracks playback.
- **Video clips** In desktop Files, drag across the timeline to loop a clip. The start and end frames bracket the looping preview. Move either handle to adjust the cut. Right-click the timeline to copy a frame.
- **Instruments and patches** On a sample keyboard, pitch rises to the right and velocity increases upward. Saturated keys mark recorded pitches, muted colors show repitched samples and gray indicates gaps. In a Rack patch, follow cables between modules.

| Format | File names | Preview |
| --- | --- | --- |
| [Subtitle cues](strip:subtitles) | .srt .vtt .ass .ssa | SubRip, WebVTT and SubStation Alpha cue coverage and overlaps. Hover over a bar to read its caption. Taller bars show simultaneous captions. |
| [TTML captions](strip:ttml) | .ttml | Timed Text paragraphs on the cue timeline. Open a cue to inspect its text and source. |
| [Audio](strip:audio) | .mp2 .mp3 .wav .wave .flac .ogg .oga .m4a .m4b .aac .adts .caf .mka .alac .aiff .aif .aifc .opus .wma .xwma .xwm .ncw .ac3 .ape .mpc .tta .wv .au .snd .dsf .dff .amr .dts | Waveform or [Dadaspec](../dadaspec-user.md) spectrogram. Drag to select a range. An audio header distinguishes Sun/NeXT `.snd` and raw DTS from other uses of these names. |
| [Tracker audio](strip:tracker) | .mod .xm .s3m .it | Rendered waveform. Hover to see a pattern excerpt and instrument names for supported module layouts. Open the Audio Studio or focus a Canvas attachment for more pattern rows and the saved order excerpt. Playback uses the media worker and an FFmpeg build with libopenmpt. |
| [Staff notation](strip:notation) | .musicxml .mxl .abc .ly .ily | Quick staff excerpt. Open the file and choose **Engrave full score** for paginated notation. |
| [HLS playlists](strip:hls) | .m3u8 .m3u | Read segment durations or compare variant bitrates. Media and encryption keys stay offline. |
| [MPEG-DASH manifests](strip:dash) | .mpd | Compare advertised bandwidth, codecs and frame sizes. Select a representation to see its segment template. |
| [Media fragments](strip:fragment) | .m4s | Inspect the box layout, sample runs, track timing or initialization records without playing the stream. |
| [Playlists](strip:playlist) | .m3u .m3u8 .pls .xspf .asx | Ordered track names. XML ASX lists use the first reference for each entry. Open the list and select a relative local audio file to play it. |
| [Cue sheets](strip:cue-sheet) | .cue | Track numbers, titles and start times. Open the sheet and select a chapter to play its bounded range in the referenced local audio file. |
| [MIDI](strip:midi) | .mid .midi .kar .rmi | Piano roll with time and pitch. Select a passage to audition it. |
| [Video](strip:video) | .mp4 .mkv .webm .mov .avi .m4v .flv .wmv .ogv .ts .mpeg .mpg .3gp .qt .m2ts .mts .f4v .asf .vob .3g2 .mxf .insv | Frame timeline. Insta360 shows one recorded video stream. Hover to scrub or drag to loop a clip. Transport streams share names with TypeScript. |
| [Elementary MPEG video](strip:mpeg-video) | .m1v .m2v | MPEG-1 or MPEG-2 video frame preview. Raw streams may need playback to establish their duration. |
| [Pure Data patches](strip:patches) | .pd | Follow the cables between saved objects. Select a subpatch and open it to inspect its own wiring. |
| [Max patches](strip:maxpatch) | .maxpat | Follow each cable to its inlet or outlet and open saved subpatches. The patch stays stopped. |
| [MPC pad banks](strip:mpc-program) | .pgm | Colored pads have assigned samples. Open the map and select a pad for its layers, note and velocity ranges. |
| [MIDI program changes](strip:midi-program) | .pgm | Compare selections on each channel. The ruler shows message order or MIDI ticks. |
| [Scala ratios](strip:scala-tuning) | .scala | The gaps show pitch intervals. Open the ruler to change the reference frequency. Scala source code stays in the editor. |
| [Scala cents](strip:scl) | .scl | Degree zero is the implicit unison. The labels below the ruler give cents above or below it. |
| [Synth presets](strip:presets) | .vstpreset .sysx .vcvs .vcvm | View saved identifiers, parameter data or packet boundaries. Files does not load the plug-in or send MIDI. |
| [Wavetables](strip:wavetable) | .wt | Compare cycles and move through the table to inspect the waveform. |
| [Audacity and timeline projects](strip:timeline) | .aup .aup3 .aup4 .lscdaw | See tracks, clips, notes and labels from the saved index. Open the [timeline editor](../Studios/timeline-user.md) to arrange a copy. |
| [DAW projects](strip:music-project) | .dawproject .rpp .als .bwproject | Arrangement clips, tracks, device names and automation where available. Media references are shown as text. Ableton track colors approximate the saved palette indices shown in track details. Bitwig shows recognized arranger clips and falls back to saved metadata for unsupported structures. |
| [MuseScore packages](strip:score-package) | .mscz | Score metadata and counts for parts, measures and notes. |
| [Multisample instruments](strip:instruments) | .sfz .sf2 .nki .dspreset .dslibrary .multisample .xrni .exs .xml | [Keyboard and velocity mapping](../multisample_readers-user.md). EXS and XML need a recognized instrument with mapped regions. |
| [VCV Rack](strip:rack) | .vcv .vcvss | Patch or selection with modules and cables. |

## Images and design

### Reading an image row

Start with the raster image below. Move across the color strip to find where each color came from. Hover over either square to read its hash, or click to copy the value in desktop Files. Widen the window to see more details on the right.

- **Thumbnail** The picture keeps its proportions and follows the file’s orientation. Hover for a larger view. The dimensions describe the image in pixels. For camera RAW files, Files tries the embedded preview first. A photo without one can take longer to appear while Files develops a small preview.
- **Color strip** Each stripe averages a small region of the thumbnail. A winding path called a Hilbert curve keeps neighboring regions close together. Hover to highlight the region and see its hex color. Click to copy it in desktop Files.
- **RGB histogram** The three curves count sampled red, green and blue values. Values run from 0 on the left to 255 on the right. A tall peak means many pixels share that value. The gradient below has a constant blue channel, so blue forms one sharp spike.
- **Left square · exact hash** Files draws this pattern from the file’s SHA-256 hash. Compare the full values to check for identical files. Even changing only the embedded date can change this square while leaving the picture unchanged.
- **Right square · perceptual hash** The average color sets the hue. Each cell of an 8 × 8 grid compares brightness with its neighbor to the right (dHash). The TIFF’s gradient darkens in the same direction throughout, so its square looks solid. Similar patterns can help you spot resized or recompressed copies.
- **EXIF details** These fields come from the image itself. Look for camera model, aperture, ISO, exposure time, focal length and date. Hover for lens and software details when available. Compare the TIFF’s embedded date with **Modified**, which belongs to the file system.

Brushes, fonts and embroidery have their own previews. Hover over a brush tip or font sample for details. Move across the embroidery strip to follow the stitch order and see the stitch count.

For an **AI character card**, hover over the small portrait and move the pointer from side to side. Look for the moving highlight and tilt. Compare creators and tags before opening the [character profile](../Studios/images-user.md#ai-character-cards).

| Format | File names | Preview |
| --- | --- | --- |
| [Raster images](strip:raster) | .jpg .jpeg .insp .jfif .png .apng .gif .webp .tif .tiff .tga .bmp .ico .pcx .hdr .exr .pbm .pam .ppm .pgm .pnm .ff .qoi | Thumbnail, dimensions and image details. GIFs also support motion previews. |
| [BPG](strip:bpg) | .bpg | Inspect the first frame and check for an extra transparency plane or animation timing. |
| [JPEG XR](strip:jxr) | .jxr | Preview the oriented image and inspect its sample format. |
| [HD Photo](strip:wdp) | .wdp | Check stored dimensions and color information. |
| [Silicon Graphics](strip:sgi) | .sgi | Planar samples appear together as a full-color image. |
| [SGI RGB](strip:sgi-rgb) | .rgb | Uses the SGI header to recover dimensions and channels. |
| [Portable graymap](strip:graymap) | .pgm | P2 text and P5 binary graymaps show a grayscale thumbnail. |
| [X pixmap](strip:xpm) | .xpm | Inspect the colors and transparent pixels of a palette image. |
| [X bitmap](strip:xbm) | .xbm | Zoom into the one-bit pattern in the image viewer. |
| [Windows cursor](strip:cursor) | .cur | The largest cursor is shown. Open image metadata to see the available sizes and the hotspot where a click takes effect. |
| [AI character cards](strip:character-card) | .png .webp | Embedded profile, artwork, tags and greeting counts. Hover over the portrait. |
| [HEIF, JPEG XL and JPEG 2000](strip:codecs) | .heif .heic .avif .jxl .jp2 .jpg2 .jpf .j2k .j2c .jpc | Decoded image when the installed codecs support it. |
| [Scalable graphics](strip:svg) | .svg .svgz | Vector artwork fitted to the preview. |
| [Layered images](strip:layers) | .psd .kra .xcf .ora | Open a saved composite to inspect the layer tree or export a raster edit. XCF uses a separate GIMP renderer. |
| [Illustrator](strip:illustrator) | .ai | The first PDF-compatible page or a legacy PostScript preview. Select a record to inspect the saved drawing. |
| [CorelDRAW](strip:coreldraw) | .cdr | Inspect the saved preview or a rendered import alongside document records. |
| [Encapsulated PostScript](strip:eps) | .eps | Compare the declared bounds with the rendered artwork. |
| [Enhanced Metafile](strip:emf) | .emf | See the drawing and inspect record types. |
| [Windows Metafile](strip:wmf) | .wmf | Inspect a Windows drawing. A .wfm file needs a matching metafile header to take this route. |
| [Computer Graphics Metafile](strip:cgm) | .cgm | Inspect pictures and drawing records in binary CGM files. |
| [Affinity](strip:affinity) | .afphoto .afdesign .afpub | The current saved thumbnail and container details. A document without a thumbnail shows its records. |
| [Pixelmator Pro and Pixlr](strip:pixelmator-pro) | .pxd | Look for a Quick Look image and layer records, or the saved Pixlr composite. Cython declarations keep their text preview. |
| [Pixelmator Classic](strip:pixelmator) | .pxm | View the saved canvas and layer records. For a folder package, click the strip to inspect the document. |
| [Film frames](strip:film) | .dpx | Inspect the color bars, timecode, film edge code and transfer characteristic. The display copy is 8-bit. |
| [Procreate Dreams](strip:dreams) | .drm | Experimental. Look for verified embedded PNGs in a Valkyrie container. This synthetic example tests one image split across blocks. |
| [HEIC sequences](strip:heics) | .heics | The strip loops the opening frames. Open the viewer to scrub the full timed track within the frame limit. |
| [HEIF sequences](strip:heifs) | .heifs | Play at the saved frame times, including variable-rate sequences. |
| [Clip Studio Paint](strip:illustration) | .clip | Zoom into the saved canvas preview. Select a layer to inspect its visibility and opacity. |
| [Sketch layouts](strip:sketch) | .sketch | Choose a page or artboard and switch between the saved image and layer bounds. Select a swatch to read its color. |
| [InDesign layouts](strip:indesign) | .idml | Choose a spread and select a text frame to read its story. Search for fonts, colors and linked artwork. The outlines show frame bounds. |
| [Photo sidecars](strip:sidecar) | .xmp .aae .cos | Search saved ratings, keywords and adjustments. In Files, open a sidecar to compare nearby records and check a supported crop against the original photo. The viewer leaves the photo unchanged. |
| [Camera RAW](strip:raw) | .raw .cr2 .cr3 .crw .nef .nrw .arw .srf .sr2 .dng .raf .orf .rw2 .pef .srw .iiq .mos .3fr .fff .mrw .x3f .kdc .dcr .dcs .erf .mef .mdc .ari .bay .cap .drf .k25 .gpr .rwl | Embedded picture or reduced sensor preview. If neither is available, check the camera details. Open for sensor development and metadata. Coverage depends on the camera. Phase One .cap needs a camera header. SPICE waveforms also use .raw. |
| [Brushes and presets](strip:brushes) | .abr .brush .brushset .kpp .bundle .sut .gbr .gih .vbr .mpyb .myb .afbrushes | Open a library to try up to 256 presets with different colors or overlapping strokes. Gerber artwork can also use .gbr. |
| [Aseprite animation](strip:sprite) | .aseprite .ase | The first 64 frames use the saved timing. Open the animation to loop an available tag. |
| [Color palettes](strip:swatches) | .gpl .ase .act .pal | Swatches in file order. Enlarge the preview to see color names. |
| [Color grading](strip:grading) | .cube | Compare the same photo, hue ramp, grays and warm tones before and after the 3D lookup table. Open **Split view** and drag the divider across the photo to check a particular highlight or shadow. |
| [ComfyUI workflow](strip:workflow) | .json | Pan and zoom the saved graph. **Original file** returns to the JSON. Files never runs the workflow. |
| [Image with workflow](strip:workflow-png) | .png | Open the graph and choose **Original file** to see the image. |
| [Bitmap fonts](strip:bitmap-font) | .bdf .pcf .psf .psfu .pcf.gz .psf.gz .psfu.gz .fon .fnt | Read bitmap glyphs at their pixel resolution. Select a size in a Windows font library and type a sample. |
| [Display profiles](strip:color-profile) | .icc .icm | The colored plot locates the saved RGB primaries and white point. The curves show how the profile maps input values to linear light. Open a profile to compare it with sRGB, Display P3 or Adobe RGB. The xy area ratio compares triangle sizes. Two triangles with the same area can cover different colors. Profiles without matrix or curve data retain their available metadata. |
| [GPU textures](strip:textures) | .dds .ktx .ktx2 .vtf | Inspect individual color channels, mip levels, faces and layers. |
| [dotLottie animations](strip:animation) | .lottie | Watch the start of the animation. Open the file to choose an animation, scrub frames, set the speed or loop it. **Raster layers omitted** means the animation includes images that the vector renderer skips. |
| [Fonts](strip:fonts) | .ttf .ttc .otf .otc .woff .woff2 .eot .pfa .pfb .sfd | Type a sample, choose a face and check names, license and OpenType features. |
| [Font metrics](strip:font-metrics) | .afm .pfm | Each bar shows the horizontal advance of a glyph. Select one in the viewer or search for kerning pairs. |
| [Embroidery](strip:embroidery) | .pec .pes .phb .phc .jef .ptn .jef+ .jpx .exp .stx .sew .hus .vip .dst .tap .exy .dsb .dsz .fxy .10o .inb .ksm .u01 .zxy .stc .vp3 .xxx .tbf .shv .emd .mit .pcs .pcq .pmv .spx .zhs | Thread colors and sewn paths. |

## Documents and data

### Finding a page or record

The header tells you what the row counts. A document can have more pages, cells or events than fit in the strip. Hover over an item to identify it before opening the file in desktop Files.

- **Pages** Read numbered thumbnails from left to right. A gap between the first and last groups stands for all the intervening pages. Hover over a thumbnail for the page number and a larger view.
- **PDF ranges** Drag across pages to select them. Dragging across a gap includes the hidden pages too. Click the gap to enter first and last page numbers. In desktop Files, **Copy pages** creates a PDF of the selection.
- **Tables** A spreadsheet shows the top left of a sheet, with its name and dimensions above. A SQLite row lists schema objects instead. Each card identifies a table or view and shows a column count when available.
- **Jupyter cells** Read cells in notebook order. The top band shows cell types and the strokes sketch the source. A mark along the bottom means saved output, with red for an error. Hover for cell numbers and an excerpt.
- **Books and messages** A book shows chapters or comic pages. In an email, look past the subject and excerpt for attachment cards. Hover over a card for the full name, file type and size.
- **Dates and metadata** Calendar bars show events over time. Hover for the title and interval, and check the time zone in the header. Markdown can show front matter beside the [text minimap](strip:text), including a title or a parsing error.

| Format | File names | Preview |
| --- | --- | --- |
| [Fixed pages](strip:paper) | .xps .oxps | First page. Open to page through the document and zoom in. |
| [DjVu scans](strip:scans) | .djvu .djv | Scan preview with page navigation and zoom. |
| [Bibliographies](strip:bibliography) | .bib .ris | Filter by title, author or year. Select an entry to copy its citation or inspect the saved fields. |
| [PDF](strip:pdf) | .pdf | Page thumbnails. Click a page to open it or select a range to copy. |
| [WordPerfect](strip:wordperfect) | .wpd | Read the document, then inspect version, styles and metadata. |
| [Apple Pages](strip:pages) | .pages | Saved preview and extracted text from a packaged document. |
| [Apple Keynote](strip:keynote) | .key | Browse saved slide images and select slide text. Private keys are excluded. |
| [Office documents](strip:office) | .doc .docx .odt .abw .odm .rtf .ppt .pptx .odp .docm .dotx .dotm .ott .odg .otg .pptm .potx .potm .ppsx .ppsm .pps .otp | Page previews after conversion. Drawings, slides and some templates need LibreOffice. AbiWord and self-contained OpenDocument master documents need both LibreOffice and bubblewrap. Master documents with linked chapters are unsupported. Macros stay disabled. |
| [Spreadsheets and delimited text](strip:sheet) | .csv .tsv .xlsx .xls .xlsb .ods .xlsm .xltx .xltm .xlam .ots | Worksheet cells. Measurements, radio channels and trajectories can take priority over a CSV grid. |
| [Handwritten notebooks](strip:handwriting) | .note .xopp .xoj .rm .rmdoc .rmn | Supernote, Xournal and reMarkable pages, subject to header and version checks. |
| [Jupyter](strip:notebook) | .ipynb | Notebook cells and saved content. |
| [Books](strip:books) | .epub .fb2 | Chapter previews and navigation into the text, with saved cover art where present. |
| [Comics](strip:comics) | .cbz .cbt .cb7 .cbr | Choose a thumbnail on the left or use the arrow keys to turn pages. Scroll to zoom and drag to pan. Double-click to fit the page, or choose **Fit width** to read from the top. |
| [Email](strip:email) | .eml | Message details. A recognized Proxmark dump uses the tag strip. |
| [Outlook messages](strip:outlook) | .msg .oft winmail.dat | Read the message or draft, inspect saved properties and select an attachment to see its name, type and size. Rich-text-only messages need bubblewrap and `clip-design-worker`. |
| [Mailboxes](strip:mailbox) | .mbox | Message subjects, envelopes and excerpts. Select a message to read its available details. |
| [Saved web pages](strip:web-archive) | .mht .mhtml | Offline message and page excerpts. Choose **Show offline layout** to see saved styles and embedded images when available. |
| [Contacts](strip:contact) | .vcf .vcard | Contact fields and an embedded portrait when present. |
| [Web shortcuts](strip:shortcut) | .url .webloc .gdoc .gsheet .gslides .gform .gdraw | Check the address, then choose **Load web page** to browse inside Files or follow the link in your browser. |
| [Local HTML](strip:offline-html) | .html .htm .xhtml | The strip shows headings and text. Open the file for an optional offline layout with inline styles. |
| [Calendar](strip:calendar) | .ics | Calendar entries and dates. |
| [SQLite](strip:database) | .sqlite .sqlite3 .db .db3 | Database tables and schema information. |
| [Arrow and Parquet tables](strip:columnar) | .arrow .feather .parquet .duckdb .ddb | Open to page through rows and columns. Select a base table for DuckDB. |
| [HDF datasets](strip:hdf) | .hdf .h4 .hdf4 .h5 .hdf5 | Browse dataset paths and select a numeric array. Move a dimension slider to sample another plane. |
| [Raster maps](strip:geo-raster) | .tif .tiff .geotif .geotiff .cog .hgt .asc .grd .img .bt | Click a point to pin its coordinates and sample values. Change the RGB bands for false color, or use Terrain and Relief on elevations. Surfer, ERDAS and Binary Terrain need the optional GDAL tools. |
| [Image volumes](strip:volume) | .nii .nii.gz .nrrd | Drag across a slice to line up all three planes. Scroll to step through slices, drag the volume to rotate it or double-click a pane to expand it. **Level** and **Width** adjust contrast. Large volumes are sampled. In Files, a single neighboring mask on the same grid adds a **Segmentation** panel. For `scan.nii.gz` or `scan.nrrd`, use `scan.seg.nrrd`, `scan_seg.nii` or `scan_dseg.nii`. Both NIfTI mask names also work with `.gz`. Click a region and choose **Isolate** to see just that label. |
| [DICOM images](strip:dicom) | .dcm | Open a slice to see compatible neighbors in the same folder. A dedicated folder can show several series. These local previews are for inspection only. Image pixels may contain identifying text. |
| [NumPy arrays](strip:numpy) | .npy .npz | Pick an array, move through its leading axes and inspect values, profiles or a histogram. Complex numbers show magnitude. Object arrays show metadata only. |
| [NetCDF variables](strip:netcdf) | .nc .nc4 | Check the units and dimensions, then compare a row profile with the heatmap. |
| [MATLAB workspaces](strip:matlab) | .mat | Choose a saved variable and inspect a plane, profile or histogram. Large Level 5 arrays can show metadata only. |
| [Zarr stores](strip:zarr) | .zarr zarr.json .zarray .zgroup | Click the strip to inspect a store or **Open folder** to browse it. Pick an array in **Datasets**. Switch between **Heatmap**, **Profile** and **Histogram**. Files keeps the chart choice as you switch datasets. You can also open a metadata file or a zipped .zarr store. |
| [Weather fields](strip:weather) | .grib .grib2 .grb .grb2 | Choose a variable, time and level. Point at the grid to see a value and its location. Toggle **Borders** on regular latitude–longitude grids. Some grids have metadata only. |
| [Model tensors and graphs](strip:tensor-models) | .safetensors .gguf .onnx | Declared tensor shapes, model metadata or graph operators. Inspection does not run the model. |
| [Chess games](strip:chess) | .pgn | Recorded moves and replayed board positions. |
| [Family records](strip:genealogy) | .ged | People, families and links from GEDCOM records. |
| [Markdown](strip:markdown) | .md .markdown .mdown | Text minimap with front matter when present. |
| [Obsidian Bases](strip:base) | .base | Saved views, filters and properties. Open the [Base viewer](../Studios/data-user.md#obsidian-bases) to see matching notes. |
| [License summaries](strip:license) | LICENSE COPYING .md .txt | Three columns summarize a matching template. **Closest template** flags different wording. Open the [License tab](../Studios/documents-user.md#licenses) to compare edits. |

## Models, maps and fabrication

### Reading a spatial preview

Each row fits its subject into the available space. Use the dimensions and units to compare sizes across files. Two objects that fill the same area on screen can be very different sizes.

- **Orbit views** The pictures show the same scene from different angles. Hover over one to start a rotating view. A Blender file can supply a single saved picture instead.
- **STEP edges** While Files builds curved surfaces, you may see the part’s edges first. Open the [3D viewer](../Studios/spatial-user.md#3d-meshes) to orbit or zoom right away. The shaded model keeps your view.
- **OBJ colors** Keep the referenced `.mtl` files with the model. If a library is missing, the geometry still appears, but its materials can lose their colors.
- **Scene details** For a mesh, compare the original triangle count with the number drawn in the preview. The axis label tells you which way is up. A Gaussian scene lists its point count, color space, center and radius in scene units.
- **Material samples** Each named sample shows how one material looks under lighting. Hover to inspect the material and its texture references. Compare Jade, Amber and Marine in the example below.
- **Toolpaths** G-code shows the path from above in the XY plane. Thin muted lines mark rapid travel. Heavier lines distinguish cutting or feed moves from extrusion. The ring marks the final position shown.
- **Map features** The overview locates the shapes. Cards name individual features and count their recorded positions. In the example, compare the single point at Blue pier with the two endpoints of Ferry route.
- **Trajectories and worlds** For an orbit, check the dates and reference frame before comparing paths. A Minecraft map represents saved world or region data. Open the file in Files to explore beyond the overview.

| Format | File names | Preview |
| --- | --- | --- |
| [Motion capture](strip:motion) | .bvh | Hover to loop the motion. Open to orbit the skeleton, inspect a joint and play or scrub poses. |
| [LiDAR surveys](strip:lidar) | .las .laz | Inspect a sampled point cloud. Switch between elevation, intensity, classification and recorded color when available. |
| [Sensor recordings](strip:sensor-recording) | .bag .mcap | Choose a topic, then **Compare** on another. Drag the timeline to align the most recent frames, signals or scans. In a ROS 2 recording folder open the folder preview to include the segments in its manifest. Large logs show sampled data. |
| [Robot assemblies](strip:robot) | .urdf .sdf | Move joints and compare visual and collision geometry. |
| [Level resources](strip:levels) | .wad .pk3 .pk4 | Browse saved maps, plan views and supported textures. |
| [Compiled maps](strip:valvemap) | .bsp | Pan and zoom across the overhead plan. Find entities, coordinates and map sections in the records below. |
| [Hammer maps](strip:hammer) | .vmf | Inspect the world and entity brushes. The plan shows the underlying brush geometry for displaced surfaces. |
| [Valve materials](strip:valvematerials) | .vmt | Read shader parameters and inspect the base texture when its VTF file is available beneath the material folder. |
| [Valve packages](strip:valvepackages) | .vpk | Open the directory file to search paths and read sizes, archive numbers and stored checksums. |
| [OpenSCAD](strip:openscad) | .scad | Orbit a solid, change its parameters and follow the outline to the original script. Try the [flange example](../Studios/spatial-user.md#openscad). |
| [Building models](strip:ifc) | .ifc | Open the model to isolate a storey or see the whole building. |
| [USD scenes](strip:usd) | .usd .usda .usdc | Inspect the static geometry, part paths and stage properties. |
| [Packaged USD](strip:usdz) | .usdz | Orbit the scene and inspect available embedded textures. |
| [COLLADA](strip:collada) | .dae | Compare transformed parts of the saved scene. |
| [3D Studio](strip:studio-mesh) | .3ds | Inspect the static mesh, material colors and parts. |
| [VRML](strip:vrml) | .wrl | Browse VRML 2 shapes and their saved colors. |
| [X3D](strip:x3d) | .x3d | Orbit the static XML scene and isolate a part. |
| [Laser scans](strip:e57) | .e57 | Compare sampled scans by position, elevation, intensity or saved color. |
| [Camera reconstruction](strip:colmap) | cameras, images and points3D (.txt or .bin) | Orbit the sparse cloud and inspect the viewing directions of the cameras. Keep companion files together. |
| [STEP](strip:step) | .step .stp .p21 .stpz | Check dimensions and open the details for the schema, author, source system and how the surfaces were built. |
| [3D meshes](strip:mesh) | .stl .obj .gltf .glb .fbx .ply .vrm .iges .igs | Orbit views of the scene. GLB and PLY content determine the renderer. IGES requires the isolated CAD helper. |
| [Gaussian scenes](strip:gaussian) | .ply .splat .sog .spz .glb | Orbit previews for supported splat data. |
| [ChituBox](strip:resin) | .ctb | Review print settings and step through readable exposure masks. Protected layers retain the job overview. |
| [Anycubic Photon](strip:photon) | .photon | Compare the saved preview with the primary exposure plane for a selected layer. |
| [Photon Workshop](strip:pwma) | .pws .pwma | Scrub the layers and inspect exposure and lift settings. |
| [Print packages](strip:print-package) | .3mf .amf | Mesh previews with saved units and available print metadata. |
| [Published drawings](strip:dwf) | .dwf .dwfx | Browse saved views and inspect sheet, model and resource details. |
| [CAD drawings](strip:cad-drawing) | .dxf | Follow outlines, curved polylines, block instances and saved dimension geometry in ASCII drawings. |
| [FreeCAD packages](strip:cad-package) | .fcstd | Saved thumbnail and feature properties from the project package. |
| [Blender](strip:blender) | .blend | Shows the saved picture or a view of the mesh if there’s no picture. Open the file to orbit compatible meshes. If the scene can’t be imported, the viewer keeps the saved picture. |
| [Wavefront materials](strip:materials) | .mtl | Move across a material to change the light on the sphere. Select it to inspect colors and texture references. Click a hex value to copy it. Choose **Source** for the text. |
| [LightBurn](strip:lightburn) | .lbrn .lbrn2 | Review the layout, isolate a cut or engraving layer, and check saved speed, power and passes. Drag to pan and scroll to zoom. The preview never controls hardware. |
| [G-code](strip:toolpath) | .gcode .gco | Inspect the toolpath and read the slicer’s reported time, material and temperatures when available. |
| [GIS layers](strip:gis) | .osm .gpkg .shp .shx .dbf .prj | Inspect local vector layers and feature properties. Keep shapefile companions together. |
| [Geographic data](strip:maps) | .gpx .geojson .rctrk .poi .kml .kmz .tcx | Tracks, shapes or points of interest. KML links and overlays stay offline. TCX tracks show gaps where GPS positions are missing. |
| [Fitness activities](strip:fitness) | .fit | Activity track and recorded sensor values where available. |
| [Astronomical images](strip:astronomy) | .fits .xisf | Image preview with saved header and capture information. |
| [Solar system trajectories](strip:orbits) | .txt .csv .dat .eph .horizons .json .oem .kvn .xml | Recognized [JPL Horizons, CCSDS and CSV paths](../examples/solar-system/README-user.md). |
| [Minecraft Java](strip:minecraft) | level.dat level.dat_old .mca | 4x-tall map preview for a recognized world folder, level or region. |
| [Block structures](strip:voxel) | .schematic .schem .litematic | Drag to orbit, slice the model and select a block type from its palette. Colors are approximate. |
| [Named binary tags](strip:nbt) | .nbt | Expand groups and search tag names, types and sampled values. |
| [McRegion maps](strip:mc-region) | .mcr | Locate occupied chunk slots and inspect storage offsets and modification times. |
| [Bedrock worlds](strip:bedrock) | .mcworld .mctemplate | Inspect the world name, icon, saved settings and archive inventory. |
| [Bedrock packs](strip:bedrockpacks) | .mcpack .mcaddon | Read the manifest, version and modules and see the included pack icon. |

## Electronics and measurements

### Choosing the right scale

Check the units in the header and on each plot first. Moving right can mean a later instant in a recording, a higher frequency in a sweep or a different position on a board.

- **Boards and schematics** Read the reported dimensions and layer or component counts alongside the drawing. A Gerber layer shows plotted artwork, a drill file shows holes and slots, and a schematic shows connections. A partial preview can leave out geometry.
- **EasyEDA Pro projects** The numbered tiles fit each layout independently. Dots mark placements and vias. Choose a PCB by number and name in the desktop viewer for its imported footprints, layers and nets. **Overview** returns to the whole project. Detailed import requires KiCad 10 or newer and bubblewrap.
- **Analog traces** Colors separate measurement channels. Hover over an oscilloscope or power recording for channel names and units. Drag to mark a time interval. In desktop Files, **Ctrl+C** copies the first channel’s samples in that interval as CSV.
- **Digital signals** Each logic lane follows one channel through time. Flat stretches hold a state and steps mark transitions. Compare the regular clock with the data lane below. Pulse strips show bursts and gaps for individual signals.
- **Frequency sweeps** Touchstone plots can show magnitude, phase and standing wave ratio (VSWR). Each panel covers the labeled frequency range. In the example, find the dip in the S11 reflection magnitude and compare that frequency on the phase plot.
- **Traffic counts** Packet and CAN bars group traffic into time intervals. Taller bars mean more packets or frames in that interval. On a CAN strip, a warning color marks an interval with errors. Hover for counts and a sample frame when available.
- **Radio and tag data** An I/Q waterfall puts time across the row and frequency up the side. A radio channel list uses RX and TX for receive and transmit frequencies. For a tag, compare the bytes present with the reported capacity.

In an analysis session, each bar spans one recording. The shaded area marks the saved time window. The preview reads the session file alone, so you can see the timing even when recordings are offline. Open the session in Files or double-click its Canvas tile to load the traces. For circuit files, see [EDA file inspection and previews](../eda_previews-user.md).

| Format | File names | Preview |
| --- | --- | --- |
| [Gerber and drill files](strip:gerber) | .ger .gbr .pho .gbrjob .drl .xln | [Board layers and drill patterns](../eda_previews-user.md). Files checks .gbr for a brush or a board. |
| [Placement and plot data](strip:plot) | .pos .hpgl .plt | Pick-and-place coordinates or HPGL drawing. LTspice plot settings also use .plt. |
| [PADS Layout](strip:pads) | .pcb | [Board outline, footprints, routing and saved copper](../Studios/engineering-user.md#pads-boards). |
| [KiCad](strip:kicad) | .kicad_pcb .kicad_sch .kicad_pro .kicad_mod .kicad_sym | Board, schematic, project, footprint or symbol library. |
| [EasyEDA Pro](strip:easyeda-pro) | .epro .zip | Compare the routing and outlines of two layouts in one project. |
| [SPICE and LTspice](strip:spice) | .cir .sp .spice .asc .raw .plt | Netlist, schematic, waveform or plot settings. Files checks shared suffixes before choosing this preview. |
| [Oscilloscope](strip:scope) | .wfm .csv .bin .trc | Signal traces. Shared names require matching measurement headers. |
| [Analysis session](strip:analysis) | .clip-analysis | Compare recording intervals against the saved window. The header shows recording and equation counts. |
| [Power recording](strip:power) | .jls | Recorded measurement channels. |
| [Touchstone](strip:touchstone) | .s1p … .s128p .ts | Network parameter sweeps for 1–128 ports. A .ts file must contain Touchstone data. |
| [Logic analyzer](strip:logic) | .sr .sal .vcd .dsl .bin | Digital channel transitions, including identified DSView and binary captures. |
| [Network packets](strip:packets) | .pcap .pcapng .cap .ntar snort.log snort.log.N | Packet activity. N is a numeric suffix. These names also accept .gz, .zst, .zstd and .lz4 compression. |
| [HTTP archive](strip:http-archive) | .har | Request timings grouped into a waterfall. The recorded requests are displayed without being sent. |
| [CAN bus](strip:can) | .asc .blf .log .candump .trc .trace | Recognized vehicle bus frames and timing. |
| [CAN databases](strip:can-database) | .dbc | Message and signal definitions. Select a signal for its bit range, unit and scale. |
| [Infrared and radio pulses](strip:infrared) | .ir .sub | Pulse trains, including Flipper radio data with a matching header. |
| [NFC and RFID](strip:tags) | .ndef .nfc .rfid .mfd .eml .trace .pm3 | Messages, tag memory, Proxmark signals or traces. |
| [1-Wire](strip:onewire) | .ibtn | Flipper iButton data. |
| [Radio programming](strip:radio) | .chirp .icf .csv | CHIRP or Icom radio channels. |
| [GNU Radio](strip:flowgraph) | .grc | Flowgraph blocks and connections. |
| [I/Q samples](strip:iq) | .sigmf-meta .sigmf-data .cs8 .ci8 .cu8 .cs16 .ci16 .cf32 .iq | SigMF uses the paired metadata. For raw recordings, check the assumed encoding under **Raw interpretation** and optionally enter the sample rate and center frequency in Hz. Without a rate the axes use samples and cycles per sample. |

## Firmware and hardware

### Reading an address map

Each block of color represents a run of bytes with a known address. The end labels are hexadecimal. A gap means the file supplies no data there. A double slash marks a large gap that Files shortened to keep separate memory banks visible. Open the file and enable **True scale** to restore the gap.

- **Firmware** The six Coast station files below describe the same four ranges. Compare the shapes even though the file sizes differ. Check the record or block count on the right. A multi-target UF2 lists each family separately.
- **Linker reports** When the linker supplies both, the upper band shows memory regions and the lower band shows the sections assigned to them. A region can be larger than the sections it holds.
- **Hardware trees** The diagram connects parents to children. In a large tree, the top four levels appear as bands. Wider branches have more entries under them. The counts and first few names appear alongside.
- **FPGA files** Configuration files show offsets within the file. A scan sequence uses command order. No preview sends commands to a board.

| Format | File names | Preview |
| --- | --- | --- |
| [Intel HEX](strip:hex) | .hex | Mapped data, gaps and record checksums. |
| [Motorola S-record](strip:srec) | .srec | Address ranges reconstructed from data records. |
| [Motorola S1](strip:s19) | .s19 | A sample with 16-bit addresses. |
| [Motorola S2](strip:s28) | .s28 | The same data with 24-bit addresses. |
| [Motorola S3](strip:s37) | .s37 | The same data with 32-bit addresses. |
| [UF2](strip:uf2) | .uf2 | Flash blocks grouped by target family. |
| [Linker memory map](strip:linker-map) | .map | Recognized GNU ld, LLVM lld, Keil or IAR reports. |
| [Peripheral registers](strip:svd) | .svd | Device, peripheral, register and field counts. |
| [Device tree source](strip:dts) | .dts | Hardware nodes and their properties. |
| [Device tree include](strip:dtsi) | .dtsi | Local definitions and references in the fragment. |
| [Flattened device tree](strip:dtb) | .dtb | The compiled hierarchy and property inventory. |
| [FPGA bitstream](strip:bit) | .bit | Recognized Xilinx and Lattice headers and configuration data. |
| [Altera SRAM object](strip:sof) | .sof | Declared records and their byte ranges. |
| [Serial Vector Format](strip:svf) | .svf | Scan commands and control steps in order. |

## Bootloaders and kernels

### Reading a boot image

A **File layout** uses offsets within the saved file. In the x86 examples, the first band contains setup code, followed by a small prefix and the compressed kernel. In **Addresses**, the scale switches to virtual addresses. A section such as `.bss` can reserve memory while occupying no space in the file.

- **Kernels** Open a strip for the saved version, architecture and layout. The viewer adds **Sections** and **Symbols** when those tables are available. A stripped kernel may only have sections.
- **Early filesystems** The numbers on the folders are archive layers in load order. Switch between **Sizes** and **File tree**. A module's size is its stored size inside the archive, including any compression applied to the module itself.
- **Boot menus and loaders** Select a menu entry to read its protocol and paths. Files shows the saved options without opening their targets or running boot code. A matching CRC checks the covered bytes only.

| Format | File names | Preview |
| --- | --- | --- |
| [Linux boot image](strip:bzimage) | bzImage | Locate the setup code and gzip payload. |
| [Compressed kernel](strip:vmlinuz) | vmlinuz | Read the version and inspect the XZ payload. |
| [Kernel ELF](strip:vmlinux) | vmlinux | Explore sections, addresses, symbols and built-in drivers. |
| [Symbol map](strip:system-map) | System.map | Select a band to see the first and last names in an address range. |
| [Initial RAM disk](strip:initrd) | initrd.img | Open the XZ archive to explore the filesystem. |
| [Layered initramfs](strip:initramfs) | initramfs | Compare the early microcode layer with the compressed filesystem. |
| [Limine menu](strip:limine) | limine.conf, limine.cfg | Inspect the Linux, rescue and EFI entries. |
| [Arm64 kernel](strip:arm-image) | Image | Read the load offset and declared memory size. |
| [RISC-V kernel](strip:riscv-image) | Image | Inspect the version and architecture flags. |
| [ARM kernel](strip:zimage) | zImage | Check the saved start and end addresses. |
| [Legacy U-Boot image](strip:uimage) | uImage | Check the load address, entry point and both CRCs. |
| [TI OMAP loader](strip:mlo) | MLO | Find the load address and first-stage payload. |
| [Allwinner loader](strip:spl) | SPL | Separate the first stage from following data. |
| [U-Boot binary](strip:uboot) | u-boot.bin | Find the embedded build string. |

## Profiling and crash dumps

### Reading stacks, events and addresses

- **Stacks** Read from the widest root at the bottom toward its callees. Each block spans a share of the recorded weight. Two adjacent stacks can come from different points in the run.
- **Timelines** Read left to right. Bars show elapsed time and thin marks show individual events. Open a trace to select a block and read the thread, start offset and duration when available.
- **Crashes** Select a range in the viewer for the saved address and size. Some dumps include only metadata for a mapped region. The preview leaves memory contents out.

| Format | File names | Preview |
| --- | --- | --- |
| [Linux perf](strip:perf-data) | perf.data, perf.data.old | Follow recorded instruction pointers and call chains. |
| [pprof](strip:pprof) | .pprof, .pprof.gz | Compare weights across call paths. Open Hotspots to switch measurements. |
| [Perfetto](strip:perfetto) | .pftrace, .perfetto-trace | Inspect recorded track events and CPU scheduling slices. |
| [Chrome trace](strip:chrome-trace) | trace.json, .trace.json, .trace | Find overlapping work on different threads. |
| [Windows ETL](strip:etl) | .etl | Inspect event markers, providers and recorded clock ticks. |
| [Linux core](strip:elf-core) | core, core.*, .core | Check signals, thread IDs, mappings and permissions. |
| [Minidump](strip:minidump) | .dmp, .mdmp | Inspect the exception, modules and captured address ranges. |

## Linux configuration

### Reading saved settings

Follow the lines from a file to its declared settings. On a service, **After** orders units and **Wants** requests another unit. A name on a line does not tell you whether that unit is installed or running.

Open **Source** to edit the file. **Overview** keeps the snapshot taken at open. Reopen after saving to refresh it. Files never launches an application, starts a unit, visits a mount or applies a device rule while reading these previews.

| Format | File names | Preview |
| --- | --- | --- |
| [Desktop entry](strip:desktop-entry) | .desktop | Inspect translated names, actions, file associations and the saved command. |
| [Service](strip:systemd-service) | .service | Read the service type and startup commands. D-Bus activation files show their bus name and executable. |
| [Timer](strip:systemd-timer) | .timer | Find the schedule and the unit it triggers. |
| [Socket](strip:systemd-socket) | .socket | Inspect listening addresses and the service they activate. |
| [Mount](strip:systemd-mount) | .mount | Compare source, mount point, filesystem and options. |
| [Target](strip:systemd-target) | .target | See which units are requested together and how they are ordered. |
| [Path](strip:systemd-path) | .path | Find watched paths and the unit named by each trigger. |
| [Device rules](strip:udev-rules) | .rules | Read matches on the left and assignments on the right. Select a group for all clauses. |

## Diagrams

### Reading the drawing and its source

Compare the first two examples. Pikchr and Mermaid describe the same three steps in different languages. Follow the arrows from **Source** through **Native renderer** to **Preview**, then hover over each drawing to check the detected format.

- **File header** The name and line count describe the source file. A single line can draw many objects. Files looks inside shared formats such as XML, JSON and YAML to choose a renderer.
- **Drawing area** The first thumbnail shows the whole diagram. When space permits, enlarged sections follow it from left to right, starting at the top of the drawing. Most diagram strips expand to 2x or 3x height, while wide timing diagrams stay at standard height. Consecutive tall-narrow diagrams of the same format can appear side by side in separate cards (up to 3 across at 4x–6x height to fit the frame). Hover anywhere on the row for a larger view and the first rendering note. Open the file to zoom in or read the remaining notes.
- **Source fallback** Unrecognized text can appear as a [minimap](strip:text). An alert over the minimap means Files identified a diagram but has no drawing to show yet. Hover to read the format and any available diagnostic.

[Browse the diagram examples](../examples/diagrams/README-user.md) to inspect the source files.

| Format | File names | Preview |
| --- | --- | --- |
| [Pikchr and ASCII drawings](strip:drawings) | .pikchr .svgbob .bob .goat .ditaa | Drawing or rendered text art. |
| [Flowcharts and graphs](strip:graphs) | .mermaid .mmd .lini .gv .graphviz .dot .d2 | Mermaid, Lini, Graphviz or D2 graph. |
| [JSON Canvas](strip:canvas) | .canvas | Board overview with a node list. Select a node to open the [canvas viewer](../Studios/documents-user.md#json-canvas) at its position. |
| [BPMN](strip:bpmn) | .bpmn .bpmn2 .xml | Business process diagram. |
| [Timing and hardware](strip:timing) | .wavejson .wavedrom .json .json5 .symbolator .symbolator.v .symbolator.vlog .symbolator.vhd .symbolator.vhdl | Signal timing or hardware ports. |
| [Visio drawings](strip:visio) | .vsdx .vdx .vsd | Browse pages, zoom in on connectors and search labels in the rendered drawing. Requires LibreOffice Draw and bubblewrap. |
| [Drawing editors](strip:editors) | .excalidraw .excalidraw.json .json .drawio .dio .drawio.xml .dio.xml .xml | Excalidraw or diagrams.net drawing. |
| [Wiring](strip:wiring) | .wireviz .wire.yaml .wire.yml .yaml .yml | WireViz harness. |
| [UML and architecture](strip:uml) | .nomnoml .noml .plantuml .puml .pu .iuml .structurizr .dsl .umlet .uxf .xml | Class, deployment, sequence or architecture drawing. |
| [Mind maps](strip:mindmap) | .xmind | Hover over a sheet for a labelled mind map. Move across the strip to browse sheets and pan large maps. Open the file to find a topic, collapse branches and read notes. |
| [Godot scenes and resources](strip:godot) | .tscn .tres .godot | Follow the scene tree and inspect saved properties. **Scene positions** plots 2D node origins. |
| [Scratch projects](strip:scratch) | .sb3 | Select a sprite to inspect its saved stage position, costumes and block stacks. Projects stay stopped. |
| [Blockly workspaces](strip:blockly) | .blocks .xml .json | Follow nested statements and inputs. Select a block to inspect its fields. |
| [Node-RED flows](strip:node-red) | .json | Choose a tab or subflow and trace the connections between nodes. The viewer omits credentials and parameters. |
| [n8n workflows](strip:n8n) | .json | Choose a workflow and follow its connections. The viewer shows saved positions and leaves actions inactive. |
| [Database diagrams](strip:schema) | .dbml .erd .er | Tables, fields and relationships. XML variants retain their text view. |
| [Bytefield](strip:bytefield) | .bytefield .edn .bf | Packet layout. |
| [Vega charts](strip:charts) | .vega .vegalite .vega.json .vg.json .vega-lite.json .vegalite.json .vl.json .json | Vega or Vega-Lite chart. |
| [Blockdiag family](strip:blockdiag) | .blockdiag .seqdiag .actdiag .nwdiag .packetdiag .rackdiag .diag | Blocks, sequences, activities, networks, packets or racks. |
| [TeX drawings](strip:tex) | .tikz .pgf .pgfplots .tex | TikZ and PGF graphics with matching source. |

## Folders, archives and binaries

### Reading contents and file boundaries

Folder and archive strips show items inside a container. Binary strips show positions inside one file. Compare the Harbor folder and ZIP below to see how the same files appear in both.

- **Contents** The **Open** tile refers to the whole folder or archive. Each smaller card represents an entry. Hover to read its name and inspect a preview when available. In desktop Files, scroll sideways to reach more cards.
- **Counts and limits** A plus sign after the item count means Files has seen at least that many entries. **More inside** signals an incomplete listing. An omitted count explains why fewer cards may appear than the total suggests.
- **Binary thumbnail** An executable can supply its own icon. Otherwise the square shows a pattern made from the file’s SHA-256 hash. Hover over either to read the full fingerprint.
- **Byte values** Read from the start of the file on the left to the end on the right. Darker marks mean lower byte values and brighter marks mean higher ones. Dense regions show averages. The example includes text, zeroes, repeated ramps from 0 through 255 and a run of FF bytes.
- **Byte distribution** Colors along the lower edge show the proportions of different byte classes. The white line rises as the byte values in a region become more evenly distributed. Hover for the local entropy and counts.
- **Offsets and sections** Hover over the byte strip to find a position. The prefix `0x` means the byte offset is in hexadecimal. Colored spans identify named sections when Files recognizes the file structure.
- **Sizes** Compare the listed, unpacked sizes of files and directories by area. Open a folder in the treemap to see its contents. The file tree also includes empty files.
- **Disk layout** Follow byte offsets from left to right. Colored regions describe the image structure or guest mappings. A mapped sector can still be free inside the guest filesystem.
- **Linux system entries** The eye icon marks a row you can inspect in desktop Files. The summary describes the device or kernel object. In the synthetic null device example, **1:3** is the major and minor device number, followed by what happens on reads and writes.

| Format | File names | Preview |
| --- | --- | --- |
| [Directories](strip:folders) | Folder | Child cards for browsing a folder’s contents. |
| [Linux packages](strip:software) | .deb .rpm .pkg.tar.zst .pkg.tar.xz .AppImage | Inspect package details, dependencies where available, file sizes and folders without installing anything. |
| [Android applications](strip:android) | .apk | Read the package name, permissions and SDK levels. A bundled icon may differ from the launcher’s adaptive icon. |
| [Java archives](strip:java-archive) | .jar .war .ear | Inspect manifest attributes, bundled dependencies and file sizes. |
| [Chrome extensions](strip:chrome-extension) | .crx | Check requested permissions and host access before browsing the included files. |
| [Firefox extensions](strip:firefox-extension) | .xpi | Review the WebExtension manifest and browse files without installing the extension. |
| [Windows Installer](strip:installer) | .msi | Check the product, version, publisher and declared file destinations without installing anything. |
| [AppX applications](strip:appx) | .appx | Check package identity, publisher, capabilities and dependencies. |
| [MSIX applications](strip:msix) | .msix | Inspect the package manifest, declared device support and the sizes of bundled files. |
| [Windows cabinets](strip:cab) | .cab | Check the compression method and file inventory. Open the archive to preview supported members of a standalone cabinet. |
| [Apple disk images](strip:apple-disk) | .dmg | Read the UDIF layout and available volume contents without mounting. |
| [Disk images](strip:disk-image) | .img | Recognized partition maps and volumes. Select a directory to see listed sizes. |
| [ISO 9660 images](strip:iso) | .iso | Read volume details and compare directory sizes without mounting the disc. |
| [SquashFS images](strip:squashfs) | .squashfs .sqfs | Check the compression method, inode count and block size, then browse the directory tree. |
| [VirtualBox disks](strip:vdi) | .vdi | Compare guest capacity with mapped blocks. A partition band appears when the guest header is readable. |
| [VMware disks](strip:vmdk) | .vmdk | Inspect sparse grains or descriptor extents. Separate disk files stay closed. |
| [QEMU disks](strip:qcow2) | .qcow2 | Compare mapped and backed ranges. Check for saved snapshots and backing references. |
| [VirtualBox machines](strip:vbox) | .vbox | Follow connections from the machine to controllers, storage and network adapters. |
| [Virtual appliance descriptors](strip:ovf) | .ovf | Check the systems and their declared hardware, disks and networks. |
| [Virtual appliance archives](strip:ova) | .ova | Inspect the enclosed descriptor and archive inventory without extracting disks. |
| [CHD media](strip:chd) | .chd | Inspect stored hunk geometry and compression. Optical tracks show relative lengths in frames. |
| [BitTorrent metainfo](strip:torrent) | .torrent | See the file order and piece boundaries. No trackers or peers are contacted. |
| [Archives](strip:archives) | .zip .tar .tar.gz .tgz .tar.bz2 .tbz2 .tbz .tar.xz .txz .tar.zst .tzst | Member cards for ZIP, TAR and compressed TAR archives. Recognized ZIP documents can switch between their reader and **Archive contents**. |
| [7z and RAR archives](strip:packed-archives) | .7z .rar | Bounded member inventory. Available member previews depend on the archive and installed helper. |
| [CPIO and LHA archives](strip:cpio) | .cpio .lha .lzh | Browse the member list or open a supported file in a private copy. Linked files and device entries are rejected. Older LHA compression methods may allow listing only. |
| [Compressed files](strip:compressed-stream) | .gz .bz2 .xz .zst | One decompressed stream, with a bounded preview when the stored content is recognizable. |
| [Binary and executable files](strip:binary) | .bin .elf .so .so.N .dll .exe .o .a .dylib .wasm | Byte brightness, named sections where available and a cursor offset. Open a listed type to inspect section offsets, byte frequencies and entropy without running the file. Static libraries show member ranges. |
| [Linux system entries](strip:system) | /dev /sys /proc /sys/fs/cgroup | Special device and kernel rows show permitted metadata or system observations. The example uses synthetic metadata for the null device. |

### Exploring Linux system entries

Click the **eye** or the preview strip to inspect an object. Hover over shortened readings to see more. Try the [memory, sensor and device examples](browsing-user.md#devices-and-system-entries).

- **Which device is this?** Start in `/dev`. Several names can point to the same disk. Open an alias group to see how the names resolve. A terminal may show both an observed open descriptor and a possible controlling terminal. A descriptor alone does not tell you who is actively using the device.
- **What is connected or configured?** Start in `/sys/class` for devices by function or `/sys/bus` for drivers and registrations. Follow the related objects to trace a parent, connector or interface. A count of registered names can include virtual devices. When you inspect an attribute, its selected value appears first, with alternatives when the kernel lists them.
- **What is the system waiting for?** Inspect `/proc` to compare available memory, load and resource pressure. Open `/proc/pressure` to compare CPU, memory and I/O stalls over the same interval. **Full scale** fixes the chart at 100% so that small delays take up less space.
- **What is using the CPU?** Open `/proc/stat` to compare logical CPUs. The first reading covers time since boot. Later readings show the latest interval. Inspect a numbered process folder to compare CPU use, resident memory, open descriptors and family links. Here 100% represents one logical CPU. **Sampling…** means the inspector needs another reading.
- **Which disk is busy?** In `/proc/diskstats`, compare reads and writes. A dash indicates that the inspector has no comparable interval. Open a device to explore its partitions. Parent disks, partitions and logical devices can describe the same I/O.
- **Is my RAID array rebuilding?** Inspect the array under `/sys/block`. The member tree lists devices, including spares. Compare the configured and degraded role counts. During recovery, click **Operation fields** to see the kernel action and its sector counts.
- **Is this image attached to a loop device?** Right-click a regular file and choose **Inspect loop associations**. A match shows the device and its disk sequence. A partial scan can miss attachments. Open the loop device to check the backing offset and mapped length. If the disk sequence changes, refresh before following the path.
- **What is on this flash device?** An MTD partition map shows physical ranges. A UBI volume shows its logical reservation. For dynamic volumes the data size is the capacity. Filesystem free space is a separate measurement.
- **Which kernel is running?** Open **Running kernel** in the `/proc` overview or inspect `/proc/version`. The release, build and machine type come from `uname`. The matching entries under `/proc/sys/kernel` put the selected value first. Files leaves their contents unread.
- **Which drivers are loaded?** In `/proc/modules`, order modules by size, references or name. **Users** lists other modules that use the selected one. A reference count can include other users. Follow the module name to inspect the corresponding `/sys/module` entry when available.
- **Is the battery charging?** Open a battery under `/sys/class/power_supply`. Check **Status** and the reported charge level. An adapter can be online while the battery is idle. The full-to-design ratio estimates how much capacity the battery retains compared with its original rating.
- **Is traffic flowing?** Inspect an interface under `/sys/class/net`. Compare its configured state, carrier and addresses with the most recent receive and send rates. A connected link alone says little about whether a remote service is reachable.

**Metadata only** means Files left the contents unread. From `/proc/cmdline`, choose **System uptime** for the estimated boot time or **Running kernel** for the build. From `/proc/swaps` or `/proc/vmstat`, choose **Memory and swap** to check available RAM and free swap. From a process’s `status` entry, follow **Inspect** to the numbered process folder for CPU use, memory and thread count.

At `/sys/kernel/config`, `/sys/fs/bpf` and `/sys/fs/pstore`, **Directory sample** counts visible entries one level down. Select a count for coverage details. **No directory listing** means Files could not obtain a sample. An empty directory shows zero counts.

Follow **Memory pressure** from the memory report to check for stalls. Follow **I/O pressure** from disk activity to see if tasks are waiting. These links appear when the related reports are available in the same procfs mount. **Back in inspector** restores the previous report.

Select a linked reading or use **Ctrl+F** to filter by field, value or path. **Fields** shows the table, **Related** shows links, and **Sources** reveals raw readings, source paths and observation times. **Gaps** includes unavailable fields and older values kept after a failed refresh. An **Earlier snapshot** shows the last recorded device readings with their times. Select a reading to check the source and the reason it could not be updated. A gap does not mean zero. **Esc** clears the filter before it closes the inspector.

A chart starts with a single point marked **First reading**. Choose **Track** when numerical readings are available. Pick one, such as available memory or temperature, to graph its last 60 readings while the inspector updates. Hover over a point to see its value and time. The scale follows the lowest and highest readings. Breaks mark pauses and unavailable samples.

Use **Pause** to hold the current view and **Refresh** to take another reading. **Changes** compares displayed values for fields observed successfully at both times. **Difference** shows the signed change for comparable readings. A change from 45% to 50% is +5 percentage points (pp). Choose **Compare from now** to start a new comparison without clearing the graph. Both last only in the inspector.

**Namespace view** shows the mount, PID, network and cgroup namespace IDs that Files uses to observe the system. These can differ from a selected process’s own namespaces. A new object generation starts a fresh comparison and clears the chart history.

In a short window, scroll past the chart to reach the fields. Filtering brings the matches into view. Clear the filter to return to the chart.

Following a link opens the related object. **Back in inspector** returns to the previous one. **Browse folder** or **Reveal in folder** takes you to Files. Passive previews never open device streams, enter namespaces or write settings.

On a virtual console screen, **Capture console snapshot** requests the currently visible screen once. It can contain private text. Use **Clear snapshot** to dismiss it. The inspector highlights the cursor when it knows the grid and captured that cell. The snapshot never refreshes automatically.

## Cartridge dumps

### Reading a cartridge label

Use the shell shape to spot a console family. Compare titles, hardware, region codes and sizes where the header provides them. Open [Cartridge details](../Studios/data-user.md#cartridge-details) to inspect the stored bytes. A header can be incomplete or incorrect.

Put a matching image beside a local dump, for example `Night Shift.png` beside `Night Shift.gbc`. Files looks for the same name with a lowercase `.png`, `.jpg`, `.jpeg` or `.webp` extension. A DS banner can supply its own icon. The examples use synthetic headers and empty storage.

| Format | File names | Preview |
| --- | --- | --- |
| [NES](strip:cart-nes) | .nes | Mapper, program and character memory. |
| [Nintendo 64](strip:cart-z64) | .n64 .v64 .z64 | Internal title, game code and byte order. |
| [Nintendo DS](strip:cart-nds) | .nds | Title and game code, with banner artwork when available. |
| [Game Boy Advance](strip:cart-gba) | .gba | Internal name, revision and game code. |
| [Game Boy](strip:cart-gb) | .gb | Cartridge type, ROM and RAM sizes. |
| [Game Boy Color](strip:cart-gbc) | .gbc | Color support, cartridge hardware and storage. |
| [Super NES](strip:cart-sfc) | .sfc .smc | Mapping and copier header hints. |
| [Mega Drive / Genesis](strip:cart-gen) | .gen | Internal name and region. |
| [Master System](strip:cart-sms) | .sms | Product and region codes. |
| [Game Gear](strip:cart-gg) | .gg | Handheld format and size. |

## Text and source code

### Reading a text minimap

If a file has three lines or fewer, Files shows the text directly in the strip. Drag vertically to select lines. Longer files use a minimap. Try moving from left to right across the timetable below. The excerpt moves from the first crossing to the last.

- **Line position** Each vertical band represents one line or a group of neighboring lines. The first character sits at the top of the band. Longer lines reach farther down, indentation leaves space above, and blank lines leave gaps.
- **Color and density** Colors follow the syntax highlighting for the detected language. When several lines share a band, stronger marks show where more of those lines contain text. Hover to see the language, line numbers and a readable excerpt.
- **Opening at a line** In desktop Files, click once to select a file. Double-click a band to open Source at its first line. A Markdown hover can also show a nearby heading for context.
- **Selecting lines** Drag horizontally in either direction to mark whole lines. Check the line numbers in the selection, since one narrow band can include several lines. In desktop Files, use **Copy lines** or **Ctrl+C** to copy the original text.

Files also checks unfamiliar names for readable text. A more specific preview, such as a diagram or a measurement, can take precedence over the language suggested by a filename.

| Format | File names | Preview |
| --- | --- | --- |
| [Plain text and project files](strip:text) | .txt .text .log Makefile Dockerfile LICENSE README .gitignore .gitattributes .editorconfig .env | Text, logs and conventional filenames, including extensionless files. |

### Language hints

Each minimap shows the sample source as text. Files never executes these samples.

| Language | File names | Sample source |
| --- | --- | --- |
| [Agda](strip:source-agda) | .agda | `double n = n + n` |
| [AutoHotkey](strip:source-ahk) | .ahk .ah2 | `MsgBox "Harbor"` |
| [APL](strip:source-apl) | .apl | `2 × ⍳8` |
| [Assembly](strip:source-asm) | .asm .s | `mov eax, 42` |
| [AWK](strip:source-awk) | .awk | `{ print $1, $2 }` |
| [Batch](strip:source-bat) | .bat .cmd | `echo Harbor` |
| [Bazel](strip:source-bzl) | .bzl .bazel | `ports = ["north", "south"]` |
| [Brainfuck](strip:source-bf) | .bf | `++++++++[>++++++++<-]>+.` |
| [C](strip:source-c) | .c .h | `int twice(int n) { return n * 2; }` |
| [Cap’n Proto](strip:source-capnp) | .capnp | `struct Port { name @0 :Text; }` |
| [Clojure](strip:source-clj) | .clj .cljs .cljc .edn | `(defn twice [n] (* 2 n))` |
| [CMake](strip:source-cmake) | .cmake | `set(PORTS north south)` |
| [COBOL](strip:source-cob) | .cob .cbl | `DISPLAY "HARBOR".` |
| [CoffeeScript](strip:source-coffee) | .coffee | `twice = (n) -> n * 2` |
| [C++](strip:source-cpp) | .cpp .cc .cxx .hpp .hxx .c++ | `constexpr int twice(int n) { return 2 * n; }` |
| [Crystal](strip:source-cr) | .cr | `puts "Harbor"` |
| [C#](strip:source-cs) | .cs .csx | `Console.WriteLine("Harbor");` |
| [C Shell](strip:source-tcsh) | .tcsh .csh | `set port = "Harbor"` |
| [CSS](strip:source-css) | .css .scss .sass .less | `.pier { color: #006d65; }` |
| [Cyber](strip:source-cy) | .cy | `var port = 'Harbor'` |
| [D](strip:source-d) | .d .di | `int twice(int n) { return n * 2; }` |
| [Dart](strip:source-dart) | .dart | `int twice(int n) => n * 2;` |
| [Diff](strip:source-diff) | .diff .patch | `+Departure from pier four` |
| [Elm](strip:source-elm) | .elm | `twice n = 2 * n` |
| [Elvish](strip:source-elv) | .elv | `var pier = 4` |
| [Erlang](strip:source-erl) | .erl .hrl | `twice(N) -> 2 * N.` |
| [Elixir](strip:source-ex) | .ex .exs | `IO.puts("Harbor")` |
| [Fish](strip:source-fish) | .fish | `set pier 4` |
| [Forth](strip:source-fth) | .fth .4th | `: twice 2 * ;` |
| [Fortran](strip:source-f) | .f .for .f90 .f95 | `print *, 'Harbor'` |
| [F#](strip:source-fs) | .fs .fsi .fsx | `let twice n = n * 2` |
| [Futhark](strip:source-fut) | .fut | `def twice (n: i32) = n * 2` |
| [GLSL](strip:source-glsl) | .glsl .vert .frag .geom .comp | `vec3 tint = vec3(0.1, 0.8, 0.6);` |
| [Go](strip:source-go) | .go | `func twice(n int) int { return 2 * n }` |
| [GraphQL](strip:source-graphql) | .graphql .gql | `query { ports { name } }` |
| [Graphviz](strip:source-dot) | .dot | `digraph Route { Harbor -> Cove }` |
| [Groovy](strip:source-groovy) | .groovy .gvy .gradle | `def ports = ['Cove', 'Point']` |
| [Hack](strip:source-hack) | .hack | `function twice(int $n): int { return 2 * $n; }` |
| [HLSL](strip:source-hlsl) | .hlsl .fx .fxh | `float3 tint = float3(0.1, 0.8, 0.6);` |
| [Haskell](strip:source-hs) | .hs .lhs | `twice n = 2 * n` |
| [HTML](strip:source-html) | .html .htm .xhtml | `<h1>Harbor departures</h1>` |
| [Haxe](strip:source-hx) | .hx | `var port:String = "Harbor";` |
| [Idris](strip:source-idr) | .idr | `twice n = n + n` |
| [Configuration](strip:source-ini) | .ini .cfg .conf .properties .gitconfig .gitmodules | `pier = 4` |
| [Janet](strip:source-janet) | .janet | `(defn twice [n] (* 2 n))` |
| [Java](strip:source-java) | .java | `int twice(int n) { return 2 * n; }` |
| [Julia](strip:source-jl) | .jl | `twice(n) = 2n` |
| [JavaScript](strip:source-js) | .js .mjs .cjs .jsx | `const twice = n => n * 2;` |
| [JSON](strip:source-json) | .json | `{"pier": 4, "name": "Harbor"}` |
| [JSON5](strip:source-json5) | .json5 | `{ pier: 4, name: 'Harbor' }` |
| [KDL](strip:source-kdl) | .kdl | `route "Harbor" pier=4` |
| [Koka](strip:source-kk) | .kk | `fun twice(n : int) { n * 2 }` |
| [Kotlin](strip:source-kt) | .kt .kts | `fun twice(n: Int) = n * 2` |
| [Lean](strip:source-lean) | .lean | `def twice (n : Nat) := n + n` |
| [Lisp](strip:source-lisp) | .lisp .lsp .cl .el | `(defun twice (n) (* 2 n))` |
| [LLVM IR](strip:source-ll) | .ll | `ret i32 42` |
| [Lua](strip:source-lua) | .lua | `local pier = 4` |
| [MATLAB](strip:source-matlab) | .matlab | `departures = 6:0.5:12;` |
| [Markdown](strip:source-mmd) | .mmd | `# Harbor departures` |
| [Metal](strip:source-metal) | .metal | `float3 tint = float3(0.1, 0.8, 0.6);` |
| [OCaml](strip:source-ml) | .ml .mli | `let twice n = n * 2` |
| [MoonScript](strip:source-moon) | .moon | `twice = (n) -> n * 2` |
| [Move](strip:source-move) | .move | `fun twice(n: u64): u64 { n * 2 }` |
| [Nim](strip:source-nim) | .nim | `proc twice(n: int): int = n * 2` |
| [Nix](strip:source-nix) | .nix | `{ name = "Harbor"; pier = 4; }` |
| [Noulith](strip:source-noul) | .noul | `2 + 2` |
| [Nushell](strip:source-nu) | .nu | `let pier = 4` |
| [Objective-C](strip:source-m) | .m .mm | `NSString *port = @"Harbor";` |
| [Odin](strip:source-odin) | .odin | `twice :: proc(n: int) -> int { return n * 2 }` |
| [Pascal](strip:source-pas) | .pas .pp .p .dpr | `writeln('Harbor');` |
| [PHP](strip:source-php) | .php | `<?php echo "Harbor";` |
| [Perl](strip:source-pl) | .pl .pm .t | `my $pier = 4;` |
| [PlantUML](strip:source-c4plantuml) | .c4plantuml | `Person(crew, "Crew")` |
| [Protobuf](strip:source-proto) | .proto | `message Port { string name = 1; }` |
| [PowerShell](strip:source-ps1) | .ps1 .psm1 | `$pier = 4` |
| [PureScript](strip:source-purs) | .purs | `twice n = n * 2` |
| [Python](strip:source-py) | .py .pyw .python | `def twice(n): return n * 2` |
| [R](strip:source-r) | .r .rprofile | `twice <- function(n) n * 2` |
| [Raku](strip:source-raku) | .raku .rakumod | `sub twice($n) { 2 * $n }` |
| [Ruby](strip:source-rb) | .rb .ruby | `def twice(n) = n * 2` |
| [ReScript](strip:source-re) | .re .rei | `let twice = n => n * 2` |
| [Red](strip:source-red) | .red .reds | `print "Harbor"` |
| [Roc](strip:source-roc) | .roc | `twice = \n -> n * 2` |
| [Rust](strip:source-rs) | .rs | `fn twice(n: i32) -> i32 { n * 2 }` |
| [Scala](strip:source-scala) | .scala .sc .sbt | `def twice(n: Int): Int = n * 2` |
| [Scallop](strip:source-scallop) | .scallop | `rel port = {"Harbor", "Cove"}` |
| [Scheme](strip:source-rkt) | .rkt .scm .ss | `(define (twice n) (* 2 n))` |
| [Bash](strip:source-sh) | .sh .bash .zsh .ksh | `printf '%s\n' "Harbor"` |
| [Solidity](strip:source-sol) | .sol | `uint256 constant PIER = 4;` |
| [SQL](strip:source-sql) | .sql | `SELECT name FROM ports ORDER BY name;` |
| [Swift](strip:source-swift) | .swift | `func twice(_ n: Int) -> Int { 2 * n }` |
| [Tcl](strip:source-tcl) | .tcl | `set pier 4` |
| [TeX / LaTeX](strip:source-tex) | .tex .ltx .sty .cls .bib | `\section{Harbor departures}` |
| [Terraform / HCL](strip:source-tf) | .tf .hcl .tfvars | `variable "pier" { default = 4 }` |
| [Thrift](strip:source-thrift) | .thrift | `struct Port { 1: string name }` |
| [TOML](strip:source-toml) | .toml | `port = "Harbor"` |
| [TypeScript](strip:source-ts) | .ts .tsx .mts .cts | `const twice = (n: number): number => n * 2;` |
| [Text](strip:source-dsl) | .dsl .diag .bob | `Harbor departures` |
| [Unison](strip:source-u) | .u | `twice n = n + n` |
| [Visual Basic](strip:source-bas) | .bas .bi .vb .vbs | `Dim pier As Integer = 4` |
| [Vega-Lite](strip:source-vega-lite) | .vega-lite | `{"mark":"point","data":{"values":[{"x":4}]}}` |
| [Verilog](strip:source-v) | .v | `module harbor; endmodule` |
| [VHDL](strip:source-vhd) | .vhd .vhdl | `entity harbor is end entity;` |
| [Vim script](strip:source-vim) | .vim .vimrc | `let g:pier = 4` |
| [Vult](strip:source-vult) | .vult | `fun twice(n) { return n * 2; }` |
| [WebAssembly](strip:source-wat) | .wat | `(module (func (result i32) i32.const 42))` |
| [Wolfram](strip:source-wl) | .wl .wls | `twice[n_] := 2 n` |
| [Wren](strip:source-wren) | .wren | `var pier = 4` |
| [XML](strip:source-xml) | .xml .xsd .diagramsnet | `<port name="Harbor" pier="4"/>` |
| [Xonsh](strip:source-xsh) | .xsh | `print("Harbor")` |
| [YAML](strip:source-yaml) | .yaml .yml | `pier: 4` |
| [Zig](strip:source-zig) | .zig | `fn twice(n: i32) i32 { return n * 2; }` |

## Optical experiments

### Inspecting optical files

The strip shows what was saved and which measurements are available. Open the [optical viewer](../optical-wave-lab-user.md) to inspect individual samples or switch display planes.

- **Project and mask** A `.lscbench` strip uses the saved preview, when present, and lists the inputs. The workbench recomputes the result when you open the project. Fixed `.lscmask` filters use reference light at 550 nm. Adaptive filters need an input spectrum, so their strips show settings alone.
- **Field and polarization** A `.lscfield` strip pairs intensity with phase. Hue tracks the phase through a full turn. Black marks zero amplitude. A polarized field shows separate S and P phase maps. A `.lscstokes` strip pairs intensity with linear polarization orientation. Saturation increases with the degree of linear polarization.
- **Views and exposures** A `.lsclight` strip samples the central view. A `.lsccapture` strip shows the first available analyzer exposure and how many were saved. A settings-only capture has no picture.

Field and polarization strips sample a bounded grid and scale brightness to the preview peak. Use **Copy image** for the displayed picture or the native copy control to keep the underlying values.

| Format | File names | Preview |
| --- | --- | --- |
| [Optical workbench](strip:optical) | .lscfield .lscmask .lscstokes .lsclight .lsccapture .lscbench | Compare the dark center of the beam with the changing phase around it. |
