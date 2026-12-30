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

A raw disk image can contain a partition map or a single filesystem. On a standalone FAT volume the map distinguishes reserved sectors, allocation tables and clusters marked free or in use. Check the layout and capacity first. A file list can cover just one volume, and its total reflects only the entries shown. It does not measure free space.

![Raw disk with a FAT volume](screen:viewer-disk-image)

## Application packages and cabinets

Choose **Sizes** to compare the space taken by the listed files before compression. Select a directory to look inside it. Use **Up** to return to its parent or **All files** to start again. **File tree** includes entries with no size. Try filtering for a capability or publisher while inspecting an application. A signature entry alone does not verify the publisher.

![AppX contents](screen:viewer-appx)

![MSIX dependencies and files](screen:viewer-msix)

In **Archive contents**, open a file inside a standalone cabinet to preview it. Split cabinets show their header information and leave the rest of the set unopened.

![Windows cabinet contents](screen:viewer-cab)

## Virtual disks and optical media

Select a colored region to see the byte range it covers. Choose **Fit selection** to inspect a small region, drag horizontally to pan, and use **Fit all** to restore the overview. In a virtual disk the upper band shows readable partitions and the lower band shows how guest addresses are stored. The volume can have free space inside an allocated block.

![VirtualBox disk blocks](screen:viewer-vdi)

![VMware disk extents](screen:viewer-vmdk)

For QEMU images, check the active mapping and snapshot records separately. A backing file is a reference. Files leaves it closed, so its own allocation and any further backing files are unknown.

![QEMU disk clusters](screen:viewer-qcow2)

CHD optical tracks are sized by their frame counts. Select a track for its format and recorded gaps. Uncompressed v5 disks show mapped hunks. Other disks show header, hunk table and metadata positions in the stored file. The reader reports saved checksums without verifying the full image.

![CHD track boundaries](screen:viewer-chd)

## Virtual machines

Follow the connections from a machine to its controllers and adapters. Search for a disk name or network to find its attachment. An OVF describes the configuration. An OVA can also contain the disk files. Files checks the archive listing without starting a machine or following external references.

![VirtualBox hardware](screen:viewer-vbox)

![Virtual appliance descriptor](screen:viewer-ovf)

![Packaged appliance](screen:viewer-ova)

## Torrent files

**Pieces** lays out the files in download order. The vertical marks divide pieces or groups of pieces at smaller scales. Select a file to see its first and last piece numbers, starting at zero. Adjacent files may share a piece. Choose **Sizes** to compare folders instead. The preview stays offline and hides tracker credentials, paths and queries.

![Torrent contents and piece ranges](screen:viewer-torrent)
