# Browsing and organizing files

Open Files with `./launch.sh files`. The address and navigation controls follow the current folder. Switch views at the top to keep working with that folder. In the examples, **/Examples** is a read-only collection and each screen starts with a fresh selection.

## List

Select a row to work with the file. A column heading changes the sort order. Try comparing the departure times in the spreadsheet with the text and image previews below it. Each [file strip](file-strips-user.md) has its own controls. Clicking inside a waveform, page or map can work with that part of the file.

![List showing a timetable, text file and photograph](screen:files-list)

On the desktop, **Ctrl+L** focuses the location, **Alt+Up** goes to the parent and **Alt+Left** or **Alt+Right** follows your history. **Ctrl+H** shows hidden entries and **F5** refreshes the folder. Double-click a folder to enter it. When a file opens in a studio, return to the browser to resume at your previous selection.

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

In a system folder, use the inspection action to examine the [device summary](strip:system). Double-clicking a directory still opens it. Read the observation time beside a value and check for a stale or incomplete result before drawing conclusions. Refresh requests another observation. Follow a related device to its inspector or reveal an ordinary backing file in its folder. Live device inspection and explicit console capture require the desktop.

![Inspector with illustrative facts for the null device](screen:viewer-system)
