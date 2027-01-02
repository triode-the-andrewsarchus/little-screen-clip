# Browsing and organizing files

Open Files with `./launch.sh files`. The address and navigation controls follow the current folder. Switch views at the top to keep working with that folder. In the examples, **/Examples** is a read-only collection and each screen starts with a fresh selection.

## List

Select a row to work with the file. A column heading changes the sort order. Try comparing the departure times in the spreadsheet with the text and image previews below it. Each [file strip](file-strips-user.md) has its own controls. Clicking inside a waveform, page or map can work with that part of the file.

Click **Type** to group files by what they contain. For example, a PNG can be a picture, a character card or a ComfyUI workflow. Files checks ambiguous formats in the background, so a row can move to another group as the folder loads.

Click a heading within a group to sort just that group. Try **Greetings** or **Lore entries** for character cards, **Nodes** or **Links** for workflows, **Regions** for multisamples and **Console** for game ROMs. Click again to reverse the order. Missing values stay at the end. Right-click a metadata heading and choose **Filename order** to reset that group.

Open **Columns** on the group heading to choose which fields to show. Files remembers that choice for the same group in other folders. By default, a column disappears after the group finishes loading if none of the files has a value for it. Clear **Hide empty columns** to keep those headings, or choose **Reset columns** to restore the defaults. Hiding the active sort field clears its sort.

In **Find a column**, search by heading or common term. For example, `permissions` finds **Mode** and `tempo` finds **BPM**. Use **Sort** beside a checked result to go straight to that heading and order the group. **Reverse** switches direction. **Empty** means no file in this group supplied a value.

The **File attributes** section adds dates, permissions, ownership, links and filesystem details to any group. **Read-only** means the file has no write bits. The optional **SHA-256** column reads each ordinary file up to 256 MiB in the background. It skips symbolic links and special files. Image **Resolution** sorts by pixel count. **Aspect ratio** sorts by width divided by height. **XMP sidecar** checks for a neighboring file such as `photo.xmp` or `photo.jpg.xmp` without opening it.

Some columns require extra work. Hover over an optional field to see what Files will read. For example, **Text layer** checks up to 32 PDF or DjVu pages for selectable text. A blank sample in a longer document leaves the answer unknown. **Solid volume** can measure closed OBJ and STL meshes and small STEP, IGES or BREP solids. For 3D printing, **Material volume** uses the slicer’s value when available. A leading ≈ marks an estimate from filament length and diameter.

For audio and video, select an analysis column to sample up to the first 30 seconds. The **Sample LUFS**, **Sample LRA** and **Sample dBTP** estimates describe that audio excerpt. Saved loudness tags have their own columns. **Attack time** measures the rise from 10% to 90% of the peak in the first quarter-second after sound starts. **Fundamental** and **Periodicity** describe a pitched sound near the start. For video, shot length, cuts, motion and black bars use small frames sampled four times a second. **Speech share** estimates the proportion of the audio sample with a voice.

When the headings don’t all fit, use the arrows beside **Columns**. For example, **1–4 / 8** means the first four of eight fields are visible. Paging keeps the current sort. If its heading is on another page, the group title shows the field and direction.

DICOM files show scanner information when available. In a folder of scans, Files uses the first slice of the same series shown in the preview. Patient ID, age, sex, study date and time, study and series descriptions, body part and contrast are off by default. Enabling one of these columns shows that field in **every folder**. It may identify someone. Turn it off before sharing your screen.

For files with multiple datasets, **Datasets** counts them and **Dimensions**, **Elements** and **Data type** describe the first one listed. Weather columns use the first forecast field. In **Medical imaging**, **Voxel spacing** shows the three distances in millimeters and sorts by the volume of one voxel. Spreadsheet row, column and formula counts refer to the first visible sheet. Select **Workbook cells** for a total that includes hidden sheets when available.

A dash can mean the file lacks that information or that reading it would require a larger scan. For example, **Frames read** on a large network capture counts just the part Files inspected. A listing can hold summaries for up to 8,192 entries. If Files reaches that limit, filter the list to narrow the comparison.

![List showing a timetable, text file and photograph](screen:files-list)

On the desktop, **Ctrl+L** focuses the location, **Alt+Up** goes to the parent and **Alt+Left** or **Alt+Right** follows your history. **Ctrl+H** shows hidden entries and **F5** refreshes the folder. Double-click a folder to enter it. When a file opens in a studio, return to the browser to resume at your previous selection.

A Minecraft world, a Zarr store or a Pixelmator document can be a folder with its own preview. Click **Open folder** to browse the files inside, or click the preview beside it to inspect the whole item. Some Zarr stores contain just a metadata file such as `.zarray` or `.zgroup`. Files shows those markers even with hidden files turned off.

## Columns

Select a folder to follow its contents in the next column. Choose another entry in the earlier column to explore a sibling. This keeps the route to the current selection visible. Use **List** for more width when inspecting a long preview.

![Columns view with a selected file](screen:files-columns)

## Shelf and hands

Open **Shelf** to collect items while you browse. Select files and choose **Add selected** to keep them together in **Collected** while navigating to the destination. Removing a collected card leaves its source file alone. Drag a card to a hand to make it available in the [workbench](../Workbench/clipboard-user.md), or drag from a hand into Collected. The web example has no desktop clipboard connection.

![Shelf panel beside the folder](screen:files-shelf)

## Find and filter

Press **Ctrl+F** on the desktop. Type a filename fragment, then **Enter** to apply it. Try `harbor` and compare the matches with `departures`. **Options** changes how the search runs. Choose **Literal** for a plain search or start with `:` for command suggestions. Check the folder in a result before opening it. **Esc** closes Find.

![Find bar with a draft filename search](screen:files-search)

## Index and search settings

**Index** enrolls a folder for background indexing. In **Search settings**, check the enrolled folders, excluded paths and hidden-file preference. The automatic filename locations are fallback places to look if local matching fails. Adding a folder there leaves it unindexed. If you pause indexing, recent changes may take longer to appear.

![Search settings with indexing paused or enabled independently of location choices](screen:files-index)

## Rename

Select one item and press **F2** on the desktop. Change its name, checking the extension before accepting. The field takes a single name. Use the copy or move controls to change the parent folder. Try editing the sample name and cancel to leave it as it was.

![Rename dialog with the selected filename](screen:files-rename)

## Copy, move and Trash

Use **Ctrl** to toggle individual entries and **Shift** for a range. **Ctrl+A** selects all. Use **Ctrl+C** to copy or **Ctrl+X** to move, browse to the destination, then press **Ctrl+V**. If a name collides, compare the existing file with the incoming one before choosing whether to replace or skip it. Check the completion report after cancelling a batch. Some items may have finished already.

**Delete** opens a confirmation for Trash. Check the item count and names. Use the restore action in Trash to recover a trashed item. **Shift+Delete** requests permanent deletion and bypasses recovery through Trash.

![Move to Trash confirmation for one sample file](screen:files-trash)

## Devices and system entries

Click the **eye** or a [system preview strip](strip:system) to inspect an entry. Double-clicking a directory still browses it. These examples use fixed readings. Desktop Files adds live updates, navigation to related objects and an explicit capture for virtual console screens.

### How much memory could another app use?

Open `/proc/meminfo` and compare **Available RAM** with **Free RAM**. The example has 2 GiB free, but the kernel estimates it can make 9 GiB available to new applications by reclaiming memory. A page can belong to more than one category, so the bars don’t add up to the total.

![Memory and swap with a breakdown of a 16 GiB example](screen:viewer-system-memory)

Select **Fields**, enable **Sources** and filter for `MemAvailable` to see where the estimate came from. **Esc** clears the filter. In desktop Files, use **Track** to follow a reading, or **Changes** and **Compare from now** to see which fields change when you open another application.

### What do the sensors report?

Look under `/sys/class/hwmon`. In this example, compare **Processor** and **Board** with their own reported limits. The fan uses revolutions per minute and the package uses watts. Each scale uses the unit shown alongside its reading.

![Example sensor readings with temperature limits, fan speed and power](screen:viewer-system-sensors)

Desktop Files shows the observation time. Check **Gaps** for unavailable fields and values kept from an earlier reading. **Pause** holds the current view. **Refresh** requests a new reading, even while paused.

### What happens if a program uses a device?

Inspect `/dev/null` to see its device number and how it handles reads and writes. Files knows those behaviors from the device type. It leaves the stream closed.

![Inspector with illustrative facts for the null device](screen:viewer-system)

Use **Related** to follow a device to its kernel object or reveal an ordinary backing file in its folder. **Back in inspector** returns to the previous reading and restores its view.
