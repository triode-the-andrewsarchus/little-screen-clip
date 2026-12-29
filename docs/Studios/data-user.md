# Tables, notebooks and archives

Use these views to inspect saved contents before copying values or opening another application.

## Spreadsheets and CSV

Start with the timetable. Match the column letters to the header row, then filter for **Cove** to narrow the visible cells. Click a cell to copy its value on the desktop. The row and column count helps distinguish a small result from a small source sheet.

![Spreadsheets and CSV in Files](screen:viewer-sheet)

## SQLite databases

Choose **ports**, **sailings** or **summary** in **Objects**. Inspect the column headings and move through rows with the page controls. Long text can be clipped and binary objects show sizes. The viewer reads the main database file in read-only mode.

![SQLite databases in Files](screen:viewer-database)

## Obsidian Bases

A [Base](https://obsidian.md/help/bases/syntax) stores views and queries. In **Reading list**, each row comes from a Markdown file tagged `book`. **Progress** uses `if(status == "Read", "Finished", "In progress")`. **Score** converts each rating to a percentage and the summary uses `values.mean().round(2)`. Switch to **Shelf** to see the original properties on cards.

![Reading list in Files](screen:viewer-base)

Global filters and view filters both apply. Formulas can refer to other formulas, index lists and objects, and use [built-in functions](https://obsidian.md/help/bases/functions) for dates, links, strings, numbers and collections. A filter error stops the affected view. A failed formula in a displayed column leaves the cell empty and shows a warning.

In Markdown, use `![[Reading.base#Shelf]]` for a saved view or put the YAML in a fenced `base` block. In either embed, `file.hasLink(this.file)` finds files linking to the current note. Open the Base directly and `this.file` refers to the Base itself.

![Embedded Bases in Markdown](screen:viewer-embedded-base)

Files reads up to 192 Markdown notes and metadata for 192 other files in the containing folder and three levels below it. Tags, links and backlinks depend on the first 64 KiB of each note. Hidden paths and symlinks are skipped. Archive members cannot load nearby files. Reopen a view to refresh the snapshot.

Queries run locally without plugins or network access. HTML, icons and images from formulas appear as text. Regular expressions omit lookaround and backreferences. Date formatting supports common English calendar formats.

## Cartridge details

Select **Details** to inspect the title, platform and available header fields. Switch to **Header bytes** to compare those values with the original file order. Files reads only metadata for sorting. It does not run games or verify the full dump.

![Game Boy Color cartridge in Files](screen:viewer-cart-gbc)

## Computational notebooks

Select **Markdown** to find explanatory cells and **Code** to review inputs. Choose **Saved errors** to jump to the failing cell. **Saved outputs** displays results stored with the notebook. Opening the notebook does not execute the code.

![Computational notebooks in Files](screen:viewer-notebook)

## Archives

Select a member in the sample ZIP and compare the text, table and image previews. The path at the top is inside the archive. Use **Up** to return from a nested directory. This is a read-only view. A member that cannot be previewed may still be present in the archive.

![Archives in Files](screen:viewer-archives)

## Installers and disk images

Open an MSI package to inspect its product version, publisher and declared files. Filter by filename to check a destination. Install-time choices can change actual paths. Files never runs the installer.

![Windows Installer file inventory](screen:viewer-installer)

An Apple disk image shows the UDIF layout and the files available on a readable volume. Files reads the inventory without mounting it.

![Apple disk image inventory](screen:viewer-apple-disk)

A raw disk image can contain a partition map or a single filesystem. Check the layout and capacity first. A file list can cover just one volume, and its total reflects only the entries shown. It does not measure free space.

![Raw disk with a FAT volume](screen:viewer-disk-image)
