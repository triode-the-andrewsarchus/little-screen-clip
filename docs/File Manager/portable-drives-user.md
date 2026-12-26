# Portable drives

In Files, right-click a drive under **Mounts** in the sidebar. Open **Jobs…** to
see pending work, errors and conflicts, even after disconnecting a drive.
Use **Next page** and **Previous page** to review older jobs, unresolved
conflicts and backups that need recovery. The Little Screen Clip daemon
continues accepted jobs when you close Files.

Try opening **Jobs…** and reviewing the two saved copies of a sample file.
**Acknowledge** clears the conflict and keeps both files. The example
uses sample data and never contacts a drive. Choose **Reset example** to
try again.

![Drive jobs showing the portable and local copies of a conflicted file](screen:files-drive-jobs)

**NTFS3 compatibility.** Use the default NTFS3 mount options. Portable
drive services do not support the `nocase` option. On affected kernels,
looking up a name with different capitalization after a remount can mark
the volume dirty and prevent the next mount.

## Work from RAM

Choose **Copy to RAM**. By default the physical drive must be smaller than
4 GB and the computer needs at least 8 GB of available memory. Hover over a
disabled command to see which limit applies. Open the new **RAM** entry to
edit the copy. Check the last confirmed sync before disconnecting the drive.

You can keep working in RAM with the drive disconnected. Reconnect it to
reconcile changes. **RAM is volatile.** Before shutting down or discarding
the session, confirm the changes reached the drive or choose **Save RAM copy
elsewhere…** on the RAM entry and wait for the export to finish.

If the RAM filesystem stops during a save, reopen the recovered file and
check what it contains before retrying. The last write may have reached RAM
even if the editor reported an error. An export can recover those bytes while
the drive is still disconnected.

## Back up a partition

Choose **Back up partition** and select a destination outside the source.
Files asks for a backup folder on first use. Review the source, destination
and available space before starting.

- **As files…** saves a version you can browse directly. The partition must
  be mounted. Btrfs destinations can share unchanged data between versions.
- **As partition image…** unmounts the partition and copies the whole
  partition. Close open files first. Select **Mount again after imaging** to
  request a remount. Desktop authentication may be required. Open a completed
  image read-only from the backup menu.

If **Jobs…** reports **Prepared backup needs recovery**, leave the retained
data in place. Correct the reported destination problem and retry the backup.
The daemon checks the prepared version before starting another backup.

## Sync a folder

Choose **Keep in sync → Pair with a folder…**. The first pass combines the
contents of both folders. Automatic sync resumes when the daemon recognizes
the mounted drive. If the drive identity is ambiguous, disconnect the
duplicate before retrying.

Deletion propagation starts disabled. With it disabled, deleting a file on
just one side can bring the file back. When both sides change the same file,
check **Jobs…** for the preserved `.portable` and `.local` versions. Review
both before choosing **Acknowledge; keep variants**. This clears the notice
and keeps both files. To resolve the difference, put the same chosen content
in the original file on both sides.

## Browse a disconnected drive

Choose **Contents catalog → Save / update catalog…**. Review the entry,
size, depth and time limits. A partial catalog can omit items. **Mount saved
catalog** opens a read-only view. The catalog saves metadata only. To read
file contents, reconnect the original or make a matching backup available.

Use **Catalog and indexing settings…** to control catalog capture and
background indexing separately. An indexing exclusion keeps the folder out
of automatic discovery, including photo location scans. You can still open
files directly. Neither exclusion removes files from a backup or sync.

## Check the daemon

Run `clipctl drives status` to see connected drives, identifiers and jobs.
Use `clipctl drives --help` for the available commands. Catalogs and RAM
copies need FUSE support. Partition imaging uses UDisks2 and a desktop
authentication agent.
