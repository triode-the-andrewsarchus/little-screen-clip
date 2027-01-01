# Documents and reading

Open a document to move beyond the pages or lines visible in its strip. Editing and export commands apply to the desktop session. The examples use read-only files.

## Text editor

Use **Find** on the desktop to jump to a crossing number in the sample schedule. Edit one line and check the surrounding lines before saving. **Save** updates the source and **Save As** creates a separate file. **Copy source** takes the text itself.

![Text editor in Files](screen:viewer-text)

## Licenses

Open a matching LICENSE or COPYING file, including Markdown versions, or a plain text license. The **License** tab groups the [Choose a License](https://choosealicense.com/licenses/) summary into permissions, conditions and limitations. Read the saved terms below the columns, or use **Preview** and **Edit text** as usual.

Files compares the saved document with local copies of the templates. If a heading, copyright notice, formatting or wording differs, **Changes from template** shows what changed. Use **Previous** and **Next** to move between changes. On narrow screens the saved passage appears below the reference.

![License summary in Files](screen:viewer-license)

In this example, the saved text adds a restriction on use. **Closest template** reports how many three-word phrases overlap. The rule columns describe the reference template only. Check the highlighted words and **Full saved license** before relying on the terms. Weak or ambiguous matches and short identifiers keep the usual text preview.

![Comparing a modified license with the template](screen:viewer-edited-license)

## Browsing records

Open a file in Files or choose **Interact** on its Canvas attachment. Use **Filter records** to find a name or value. Select a row for details. The arrows step through the original file order. **Partial preview** means the reader reached a limit or omitted content.

- In a PGN game, select a move to see the resulting position. Replay follows the main line of the first game. In a GEDCOM tree, select a person or family to follow their connections.
- Select a CAN signal to highlight its bits, a request in a HAR waterfall to see its timing, or a staff measure in a MuseScore package to see its notes.
- In a music project, select a clip and zoom in to compare its position with adjacent tracks. Open the project directly in Files to check up to 256 relative sample references within its directory. Bitwig shows the track and clip data it recognizes. Files with unsupported layouts may show only the saved project details.
- Use **Shadow stretch** on a FITS or XISF image to bring out faint detail without changing the file.
- Tables open in windows of up to 128 rows and 32 columns. Use **Previous**, **Next**, the page number and the column arrows to move through the file. Numeric ranges and null counts describe the current page. In DuckDB, choose a base table from the list. Saved views are listed without running their queries.
- On a mind map, choose a sheet and filter by topic. Select **Locate** to center the topic. Collapse a branch to make room for the rest of the map. In Pure Data, **Open subpatch** follows a saved patch into its own diagram.
- For a saved MHTML page, choose **Show offline layout** to render the saved HTML with local copies of styles and images. Missing resources stay offline. Larger pages may have only a text view.
- In a Linux package, filter by part of a path to find an installed file or inspect the recorded dependencies. Opening the package never installs it.

## JSON Canvas

Drag to pan and scroll over a node to zoom. Double-click an attachment or choose **Interact** in the inspector to let it use the board area. **Escape** or **Back to board** returns to the same location and zoom. Select **All nodes** to search the board again. Click a connection in the inspector to jump to the other end. **Fit** restores the whole board.

The [JSON Canvas](https://jsoncanvas.org/spec/1.0/) viewer keeps text, links, groups and file references in board order. The layout opens first. The preview count shows how many supported attachments have loaded. Files prioritizes the selected node and visible tiles.

Select a video or audio tile and choose **Play** on the tile or in the inspector. The inspector has pause and resume controls, plus a seek bar for audio and video. Selecting another file stops playback. Up to two visible GIF, animated WebP or animated PNG files play automatically. Select one to give it priority, or choose **Show still** in the inspector.

Select an HTTP or HTTPS link and choose **Load web page** to connect. With system Chromium or Chrome you can click and scroll. To type into a page, expand **Enable keyboard input with embedded Chromium** and install CEF. Once installed, **Load web page** uses CEF and **Use system Chromium** remains available. Embedded pages share a temporary browser profile until Files exits. Zoom outside the tile. Select another node or choose **Close page** to stop browsing.

Local HTML opens in reader view. In Files or a focused Canvas attachment, choose **Show offline layout** to use installed Chromium for pages up to 256 KiB. You can scroll and see inline styles and embedded images. Scripts, links and external resources are disabled. Choose **Reader view** to return to the text.

### Interacting with an attachment

- In a PDF, handwritten notebook or paginated Office document, use **Previous**, **Next** or the page number. Zooming requests a sharper page. A saved page reference such as `#page=3` selects the initial page.
- Drag and zoom to explore a map, mesh, Gaussian scene, SVG or rendered vector diagram. KML and KMZ maps use local placemarks. Gaps in a TCX track mark missing GPS positions.
- Use a spreadsheet’s tabs to change sheets. Office templates open as pages or worksheets. Some page previews require LibreOffice. Google Drive shortcuts with a saved web address show a link to the online document.
- While a track plays, click or drag across its waveform to seek. Toggle **Spectrogram** when available. A playlist can play one local audio file at a time from its own folder or a subfolder.
- MIDI, karaoke MIDI (`.kar`) and RIFF MIDI (`.rmi`) attachments open a playable piano roll. Press **Space** to play or pause. Karaoke files show the notes without synchronized lyrics. In Aseprite files, use **Animation** to loop a saved tag. The preview uses the first 64 frames and up to 32 tags.
- For ABC, MusicXML or LilyPond files up to 4 MiB, choose **Engrave full score**. This requires LilyPond and bubblewrap. You can switch between pages and the quick excerpt. Converters may simplify parts of a score. The isolated process cannot read neighboring files, including local LilyPond includes.
- A Base opens with **Views** and **Source**. Its queries use the local folder and up to three levels of subfolders. Merely displaying the tile does not scan notes.
- Zoom into a circuit board or VCV rack, step through embroidery stitches, or select a brush preset and adjust its preview color. Use **Overlap** to see two strokes together.
- A signal analysis session restores its timeline and equations. Recordings must be unchanged and referenced by relative paths inside the board. Open the session directly in Files to relink recordings or save changes.
- A Markdown reference can open at a heading or a block ID, such as `#Landing` or `#^pier`. A nested board opens inside the same vault. You can open up to four levels including the original board. A link back to an open board stops at the overview.

### What appears on a tile

- **Folders** show a mosaic of up to four nearby images or a short list of names. Other creative files show Aseprite frames, palette swatches, before and after color charts, or ComfyUI graphs from JSON and PNG metadata.
- **Reading and listening** previews include staff notation, vCard details, local HTML text, playlists and web shortcuts. File previews never run notation commands or workflow nodes.
- **Images and artwork** show the saved composite of a layered file such as OpenRaster, the embedded preview of a RAW photo or the saved thumbnail of a Blender project. Character cards show their portrait and profile. Material libraries show sample spheres and available texture maps.
- **Documents** show the first page of a PDF, Office file or handwritten notebook, the first spreadsheet sheet, or a book cover or comic page strip. Markdown excerpts can include local images, tables and formatted code. Diagram files fall back to highlighted source if rendering fails. Jupyter tiles show cells and saved output without starting a kernel.
- **Maps and design files** show geographic features, orbits, Minecraft terrain, a mesh or Gaussian splat view, circuit and board artwork, toolpaths, embroidery stitches, optical data or brush samples.
- **Audio projects** show MIDI notes, multisample key and velocity ranges or a VCV Rack patch. Measurement tiles show waveforms, logic, power, RF traces, packet and CAN activity, radio channels, pulse signals, tags, flowgraphs and I/Q spectrograms. Analysis tiles show recording intervals, channel counts, the saved time span and the number of equations. Focus a tile to load its traces.
- **Other files** include email, calendars, subtitles, database schemas, cartridges, license matches, archive contents and binary sections. A nested canvas shows a one-level overview and leaves its own attachments unloaded, so boards can refer to each other safely.

Zoom in to see filenames above larger images. Pause briefly for sharper detail. When memory allows, Files keeps recently viewed images ready for a return visit. Toggle **Inspector** to give the board more room.

Inside an Obsidian vault, file paths start at the nearest enclosing folder with an `.obsidian` directory. Other boards use the folder containing the canvas. Files outside that scope and attachments over the preview budget stay as references. Keep SigMF metadata and data files together with matching names. A Minecraft world can be referenced by its save folder, `level.dat` or a region file. Previews of models or designs that need separate resources may be incomplete.

A file node can name `.gitignore`, `.gitattributes`, `.editorconfig`, `.zarray` or `.zgroup` directly. These previews skip symlinks and hidden folders. A Zarr marker shows just its metadata. Reference the `.zarr` folder to preview the store. Other hidden files, including `.env`, stay as references.

![JSON Canvas in Files](screen:viewer-canvas)

## Markdown

Open **Preview** and choose **Rendered**. In the harbor guide, expand **YAML metadata** to see the title and tags. Switch from **Outbound** to **Return** to see where to board. Click **departures** in the opening paragraph to jump to the timetable. Use **Back to document** or **Alt+Left** to return to your reading position.

![Markdown in Files](screen:viewer-markdown)

Choose **Source** to compare the markup with the rendered page. **Find** (**Ctrl+F**) searches the source, including text inside collapsed sections. **Wrap** and **Lines** apply to this view. On the desktop, use **Edit text** to change a task or departure time. Save before checking the result in **Preview**, which shows the last saved version.

### Reading Hugo pages

Open a page inside its site folder so the preview can find other pages under `content/`. Dashed links stay in the viewer. A link can point to a heading, another file or a section with an `_index.md`.

Keep images beside the document, in a subfolder or in the site's `static/` or `assets/` folder. A leading slash in an image path refers to the site root. For example, `![Pier](/photos/pier.jpg)` can display `static/photos/pier.jpg`. When you open a search result, Files limits linked files and images to the current results. Archive previews keep linked files and images closed.

The preview understands common shortcodes such as `tabs`, `hint`, `details` and `figure`. You can expand details, switch tabs and reveal spoilers. It does not run Hugo templates, load a theme or execute scripts. Remote images show a label. Check **Source** for unsupported markup and use your site build to check the published layout.

## PDF pages

Choose a page thumbnail or open the table of contents with **T** on the desktop. Scroll to zoom and hold **Space** while dragging to pan. Drag across selectable text or right-click an image to copy it. Scanned or graphics-only pages may need OCR. Check the selected page before rotating or removing it.

![PDF pages in Files](screen:viewer-pdf)

## Office documents

Use the page rail to check the converted document, especially page breaks and wide tables. The desktop uses available conversion helpers and may fall back to a text or Markdown preview. Check the source in its authoring application before relying on exact pagination.

![Office documents in Files](screen:viewer-office)

## WordPerfect and iWork

Choose **Read text** to follow paragraphs or slides in order. Select a paragraph number to jump to its record in **Inspect**. The filter searches the extracted text as well as names and values. In WordPerfect, look for the format version, page layout and styles.

![WordPerfect paragraphs](screen:viewer-wordperfect)

Packaged Pages and Keynote files may include a saved preview. Zoom in to check the original layout. Text and thumbnails come from different parts of the file and may differ after a revision.

![Pages preview and metadata](screen:viewer-pages)

Choose a slide in the preview menu to see another saved image. **Read text** keeps the slide order even when a slide has no thumbnail.

![Keynote slide selector](screen:viewer-keynote)

## Handwritten notes

Click a thumbnail to move between the eleven example pages. Scroll into a stroke, drag to pan and choose **Fit** to see the whole sheet. The page count describes sheets in the saved notebook.

![Handwritten notes in Files](screen:viewer-handwriting)

## Ebooks

Choose a chapter in the contents, then change **Text size**. The text reflows in the available space. Use **Next chapter** and **Prev** to move through the book without depending on fixed page numbers.

![Ebooks in Files](screen:viewer-books)

## Email

Read the sender, recipients, subject and body under **Message**. Switch to **Attachments** and select each item to see its content type and decoded size. A text attachment can be read here. This example opens a saved message without contacting a mail server.

![Email in Files](screen:viewer-email)

## Calendar and agenda

Choose an event in **Agenda**. Read the start time together with its time basis. The example mixes UTC, local and date-only entries. An exclusive end is the first instant outside the event, so an all-day entry ending the next morning lasts one day.

![Calendar and agenda in Files](screen:viewer-calendar)
