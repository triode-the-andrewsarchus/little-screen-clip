# Portable drives

The file manager's drive context menu controls RAM copies, versioned backups, automatic folder synchronization, and offline contents catalogs. The existing `little-clipd` daemon owns the work, so closing Files does not cancel an accepted copy or disable an enrolled sync pair. **Jobs…** in the Mounts section shows progress, failures, and preserved conflicts.

Build the daemon, CLI, file manager, and catalog helper together:

```sh
cargo build -j 2 -p little-clipd -p clipctl -p clip-file-manager -p clip-drives
python3 scripts/build_drive_tools.py --profile debug
```

Keep `clip-drive-mount` beside `little-clipd`. Catalog mounts use FUSE and `fusermount3`; partition imaging and read-only image mounts use UDisks2 with the desktop's PolicyKit authentication agent. Btrfs destinations also need the `btrfs` utility. Ordinary file backups do not require Btrfs on either side.

For everyday controls, see the [Files guide](File%20Manager/portable-drives-user.md).
The [completion audit](portable-drive-completion-audit-dev.md) records native fixture coverage.

### Jobs and status pages

The daemon returns up to 100 records per category in one read transaction.
Use the returned `next_offset` for the next page. A full page only has a
continuation if at least one category has another record. These are live
offsets, so new jobs can move the boundary between requests.

Files keeps polling the first page for current mounts, operations and
notices. The Jobs dialog owns one additional read while browsing older
records. Navigating or closing the dialog retires that read. Historical
results never replace live status or replay completion notices. Actions
use the selected record ID, including when a refresh changes row order.

Run the private desktop harness `scripts/portable_drive_acceptance.py` with
`--job-pages-only` to acknowledge the oldest of 101 conflicts and verify all
four preserved copies. Use `--backup-recovery-only` to block publication of a
new current version, check the retained artifact in Jobs after an abrupt
restart, and verify automatic recovery after restoring destination access.
Run these checks separately from FUSE mount tests. A mount inventory change
during admission can cause the daemon to refuse the operation before it
starts.

## RAM copies

**Copy to RAM** is offered for drives with reported capacity below the configured limit, initially 4 GB. At admission, the daemon checks for at least 8 GB available RAM and sufficient bytes/inodes on the selected tmpfs filesystem. The limits use decimal bytes. A small partition on a larger physical drive does not satisfy the default drive-capacity limit.

Hover over a disabled **Copy to RAM** action to see which limit applies and how to proceed. The menu uses the partition size and current reservations to check the minimum space the copy needs. After scanning the source, the daemon checks the expanded file sizes and entry count before allocating the RAM copy.

A completed copy appears as a separate **RAM** entry. Browse and edit that entry to commit locally first; the daemon reconciles those edits back to the connected partition. Ejecting or physically removing the partition leaves the RAM entry accessible. Reconnection compares both copies with the last common state before propagating edits.

Ordinary sync and conflict-file copies journal their unpublished staging names and
SHA-256 prefix fingerprints in the daemon's local database. A returned drive is
checked before its files can enter union sync. Matching interrupted files are
removed through verified, recoverable quarantine names; edited, duplicated or
otherwise unproven candidates stop reconciliation with a retained-data error.
RAM remains available for further edits and export. The journal stores metadata
and hashes rather than payload bytes, and adds no persistent control file to the
removable partition. Its first use upgrades the local registry to version 4;
older daemons refuse that registry instead of overlooking pending staging.

The RAM sidebar reports distinct observed paths awaiting reconciliation, including
renames and removals. These are queued observations rather than an exact count of
different file contents. Each session tracks at most 4096 names and 1 MiB of path
bytes. Event loss, exhausted tracking limits or restart shows **Full check
required** alongside any known pending count. Routine scans still reconcile the
complete tree without declaring previously covered observations uncertain.
Offline edits remain queued, including after daemon restart. The RAM entry's menu
shows the last confirmed drive sync; that timestamp advances only after successful
reconciliation and a filesystem flush. A sync acknowledges only observations it
covered, retaining newer edits. Counts are advisory; eject and discard still use
their independent validation and confirmation flows.

Source inventory, quota admission, formatting and initial mounting run on one retained preparation worker. Independent partitions can continue reconciling during preparation. Quota reloads and further RAM admissions wait for that worker, so they cannot invalidate its reservation. Cancellation retains ownership until preparation actually exits; an already running formatter finishes under its existing process limit before empty setup can be retired. The daemon journals the metadata inventory and private allocation before formatting, then publishes the RAM session and sync enrollment together. Restart cleans only unpublished, identity-checked setup artifacts; published RAM data is retained. Every image is filesystem-checked before exposing its view, including recovery from a crash before the first ready record was committed.

Startup RAM cleanup and view recovery share that retained preparation worker.
The coordinator visits saved allocation/session keys in bounded pages; a slow
filesystem check leaves controls and an independent sync pair responsive.
Shutdown waits for an active recovery to exit, adopts any server it started and
then retires that server. Unvisited sessions remain saved for the next startup.
A retained image can recover its view even if its sync enrollment is missing or
optional catalog metadata needs repair; recovery does not invent enrollment or
permit writeback without the ordinary safety checks. Unpublished allocation paths
remain protected while cleanup waits. Cleanup refuses any backing referenced by
a published session, including a reference stored under another session key.

After an abrupt stop, the filesystem check can create `lost+found` inside a
RAM image. Recovery removes that directory when the check just created it
and it is empty. Existing folders and files recovered by the check remain
in the image. An ordinary file or symlink named `lost+found` remains part of
the RAM copy. A failed filesystem repair still retains the image for recovery.
An open Files window can refresh the same RAM address after
the daemon remounts it. A pending check after restart leaves the last
confirmed write to the portable drive unchanged.

Each RAM view uses a fixed-size image on verified tmpfs, served by the separately packaged `fuse2fs` helper. This bounds allocated bytes and inodes even when an external editor writes to it. The image grows sparsely within its reservation. Admission accounts for future growth of all sessions against available system RAM and for sessions on the selected tmpfs against that filesystem's free space. Bind mounts of the same tmpfs share its space and reservations. Default ceilings are 6 GB and two million inodes per session, 16 GB and four million inodes in total, and eight sessions. Small cards reserve less. Expanded contents and formatting overhead must fit as well. Memory admission additionally reserves each native helper’s 512 MiB address-space limit. Reload refuses quota reductions below retained session reservations.

The default RAM location is `/tmp`. If it is not a usable tmpfs, the daemon tries
`XDG_RUNTIME_DIR`, then `/dev/shm`. Selection checks the retained directory's
actual filesystem, read-only state and effective-user write/search permissions.
Read-only or inaccessible default candidates are skipped. An explicit override
other than `/tmp` must itself pass these checks; it never silently selects a
different directory. Each backing directory is private (0700), with a 0600 image.
Internal RAM images and views are excluded from indexing and managed backup/sync destinations.

Use the RAM entry's menu to flush, save a durable copy elsewhere, or explicitly discard it. A normal daemon shutdown flushes and retires its filesystem server; restart verifies the retained image and checks its filesystem before remounting. Existing open view handles must be reopened after a restart. SIGTERM and Ctrl+C drain accepted jobs before the storage owner exits. The launcher waits for that drain and retains lifecycle files if it times out, instead of forcing a kill. Its `LITTLE_CLIP_STOP_TIMEOUT_SECONDS` default is 60; zero waits without a deadline. The repository systemd unit uses an unlimited stop timeout and signals the main process first; reload an installed unit before relying on those settings. An unavailable or changed backing image is reported explicitly and is never treated as an empty folder. Initial population installs watches and performs a catch-up reconciliation before declaring the view ready.

Eject and partition imaging flush ready RAM mirrors even when their automatic
synchronization is paused. A failed flush stops before unmount and leaves RAM
contents, pending observations and the previous drive confirmation available for
retry or export. An incomplete initial RAM population must be resumed or explicitly
discarded before these operations proceed; save it elsewhere first if needed.
Paused ordinary folder pairs
retain their paused behavior. Eject preserves the RAM view; discarding it requires
explicit confirmation, including when the portable partition is already offline.

Saving elsewhere creates a private output folder. Jobs shows its path and the
number of files and links confirmed after installation and flush. The local drive
database retains those receipts and the source inventory coverage. Cancelling or
restarting leaves the output in place. A file installed just before interruption
may be present before its receipt was recorded. A new export creates a separate
copy. The RAM entry reports the last successful export and whether it captured a
completed RAM population. Exporting leaves media writeback and the common
baseline unchanged. Unavailable and incomplete RAM views cannot be opened from
the sidebar.

Initial population and an explicit resume perform a second full comparison before
publishing the ready state. This catches earlier files changed during copying,
including equal-size edits preserving modification times, and paths added after
the first inventory. Failure or cancellation preserves already installed files,
the initialized backing and pending work while keeping the initial copy incomplete.
After resolving the source error, **Synchronize** resumes and verifies it before
enabling browsing. Later edits continue through ordinary watch/catch-up processing;
the copy is not an atomic frozen snapshot of a continuously changing drive.

If the RAM filesystem helper stops unexpectedly, the daemon retains the backing
image and withdraws browsing until recovery. Use **Save RAM copy elsewhere** to
recover and export it even while the portable drive is absent. Previously open
file handles belong to the stopped view and can report an error; reopen the
recovered path before editing. A successful export does not mean portable-media
writeback completed. When the drive returns, normal conflict comparison still
runs before writeback.

A failed write can have an effect. The gated helper regression stops the helper
after storage and before its FUSE response. The caller sees a connection error,
while recovery includes both the confirmed prefix and the stored tail. Treat
the last interrupted write as uncertain until inspection.

Unsynchronized contents remain temporary: rebooting or losing tmpfs loses RAM-only data. Tmpfs can use swap. Legacy directory sessions remain recoverable, but must be saved/discarded before admitting another bounded session.

## Backups

Choose **Back up partition → As files…** or **As partition image…**. The destination prompt appears only when a backup is invoked without a configured directory. Completed versions are stored under:

```text
DriveBackupDir/
  PARTUUID/
    completed-file-version/
    completed-image-version.img
    VERSION_UUID.manifest.sqlite
    current-files.json
    current-image.json
```

Before starting, Files shows the selected partition, exact partition capacity,
destination and available destination bytes. Image review includes the size of a
full independent image plus 64 MiB of working headroom. FAT32 destinations reject images above 4,294,967,295 bytes before unmounting the source, regardless of free space. Btrfs sharing and sparse
zero ranges can reduce actual allocation; shared-image admission requires that
working headroom and warns when a full independent image would not fit. Other
image destinations require the full estimate before unmount. File backup review
estimates data for a standalone copy without reading file contents. It rounds
each inspected file length to the destination's reported allocation unit and
displays partial coverage when the inventory reaches its budget. The estimate
excludes directory and metadata overhead. Hard links, compression and Btrfs
sharing can reduce actual allocation. A review can proceed when the estimate
is unavailable.

File backup admission checks working headroom, and execution checks free space
again. The full inventory rejects files that exceed FAT32's file-size limit
before payload copying starts. Source changes and other writers can still
affect the backup.
Admission also checks effective-user write/search permissions on the retained
destination handle and refuses read-only filesystems before requesting unmount.

Reviews retain their selected roots, expire after five minutes, and are limited to
sixteen pending selections. Replaced directories or changed partition observations
require a new review. Cancel and Escape release the selection without creating a
backup or saving a preference. Select an existing destination directory; reviewing
a missing path does not create it. **Update the backup directory setting for future backups** is
optional. A failed preference write stops the backup before copying or unmounting.
Preference preparation and saving run on a retained worker. Cancelling a backup
after its preference save has begun waits for that save to finish and reports
the saved setting alongside the cancellation; it does not start the backup.
A later backup failure also retains and reports the saved preference.
Changing preferences later cannot redirect a reviewed job, including a one-time
destination. Review pins are released before partition unmount.
Other pending reviews that overlap an explicitly ejected/imaged partition are
retired as well; they must be reviewed again after the mount changes.
Late replies from cancelled or superseded file-manager previews are retired without
replacing a newer selection. Review cleanup does not create a completion notice.

CLI clients can use `clipctl drives preview-backup DRIVE --image --destination DIR`,
then `clipctl drives start-backup TOKEN` with optional `--restore-mounted` and
`--remember-destination`. `discard-backup-review TOKEN` releases an unused review.
The direct `backup` command remains available with execution-time space checks.

Partitions without a PARTUUID use a `fs-FILESYSTEM_UUID` bucket. Pairing and
backup review show the filesystem UUID and the locally saved drive identity;
backup review also shows the exact version-parent folder. **Browse saved backups**
opens that same bucket. The backend and file manager share its validated naming
rule, preserving existing directory names. Neither UUID is invented. If both are
unavailable, automatic sync cannot be enrolled; each explicit backup receives a
fresh `unidentified-…` folder.

Each completed version has a checksummed SQLite manifest retaining captured paths, hashes, source metadata and filesystem identity. Publication updates the current-version reference only after the version and manifest are durable. A prepared publication interrupted by a reference or registry failure is reconciled on restart or before the next backup; unresolved recovery issues appear in Drive jobs.

Jobs shows the published backup path and bytes written once the version is
registered. If the daemon stops before a file-backup worker reports back, the
registry can confirm the completed backup on restart. Partition jobs can show a
published image or file backup alongside an interrupted remount. A prepared
backup that completes during recovery adds its publication to the original job.

During a file backup, Jobs shows the source inventory count, staging path and
confirmed files, links and bytes written. Those counts survive a restart even
when the destination is offline. **Cancel remaining work** retains the confirmed
files. If cancellation arrives while the current file is still being streamed,
the collector stops before installing that file. A failed or interrupted
collection can leave an incomplete staging tree. The previous completed version
remains current, and a retry creates a separate tree. The recorded counts
describe completed work at collection time. Check that the destination is
mounted before using the path.

File backups copy ordinary files, hierarchy, available modes and timestamps. A writable source is collected with per-file fingerprints and revision checks rather than an atomic source-filesystem snapshot. Changed files get up to three collection attempts; a file that keeps changing stops publication and leaves the previous backup current. The manifest records the installed revisions, collection times and retried paths, including raw Unix names. Files can represent different moments, and paths added after enumeration may require another backup. A partition image captures the entire selected partition, including unused sectors. Imaging flushes enrolled changes and unmounts the partition before requesting exclusive read access. A busy partition or declined authentication leaves an actionable failed job.

The collector reads each newly copied file back from the destination and
compares its SHA-256 fingerprint with the captured source before confirming
the file. This also checks files created with Btrfs reflinks. A mismatched
file stops publication and keeps the previous backup current. Readback adds
destination reads and preserves sharing of unchanged Btrfs ranges.

File backups also capture exposed ownership, modes, access/modification times and
extended attributes, including POSIX ACLs. Restoration verifies the destination's
actual values; unsupported fields, timestamp rounding and permission failures
produce per-path omissions in the checksummed SQLite manifest. The job result
reports affected paths, omitted fields and paths whose source attributes could
not be completely observed. A completed payload backup can therefore carry
metadata warnings. Older backups have unknown fidelity, rather than an implied
clean report.

The optional `backup_metadata` table keys JSON facts by raw relative Unix path
bytes (an empty path represents the source root). It records raw attribute
names/values, source link counts, observed creation times, original access times
and typed omissions with errno when available. Source ownership, inode, device,
mode and change/modification times remain in the inventory records. Change and
creation times are historical observations; they are not recreated destination
timestamps. Access times use the initial inventory observation while the source
inode remains the same, before backup reads alter it. Symlink operations retain
the link inode and never restore metadata through its user-provided target.

Attribute collection is bounded to 1024 attributes and up to 1 MiB per path,
with 64 KiB name-list/value buffers. Incomplete observations are disclosed.
Unobserved attribute names do not authorize deletion of destination attributes.
Coarse or uncertain source timestamps require another attribute comparison
during collection. Btrfs metadata-only versions share unchanged payload blocks
and retain earlier versions' attributes. Captured hard-linked regular files and
symlinks share an inode in the completed backup when the destination supports
it. The manifest's optional, losslessly encoded `hard_link_to` identifies the
representative path. A changed revision between aliases stops publication and
retains the previous version. Destination link failures retain complete
independent payloads and disclose the lost relationship, including errno.
Uncaptured aliases are disclosed without following names outside the selected
tree. Alias groups share the first inventory observation of access time.

During collection, a later alias can reuse a matching entry already completed
in this backup. The daemon verifies its bytes and captured source facts before
installing the link, avoiding another payload write. Destinations that refuse
links receive complete independent copies with fidelity warnings. Btrfs
snapshots also share unchanged extents across versions.

For stronger consistency, select **Temporarily mount read-only for collection**
in a file-backup review. Close open files first. The daemon flushes enrolled
changes, unmounts the partition, requests a read-only mount through UDisks2, and
verifies both the mounted view and backing filesystem are read-only. It repeats
that verification throughout collection and before publication. Desktop
authentication may be required. A read-only bind view over writable storage
cannot satisfy this mode; ordinary live collection remains available through
such a view.

The temporary mount must expose the same filesystem subtree and the observed
NTFS pathname options. It can use another driver approved by UDisks. After
collection or cancellation, the daemon retires its source readers before
restoring the original access mode. An originally read-only partition remains
read-only. A restoration failure preserves the completed backup and reports the
failure separately. After a daemon interruption, Jobs retains the last recorded
phase and observed collection mount for inspection. Restart leaves uncertain
mount outcomes for manual review. The mode requires an initially mounted
partition.

The CLI equivalents are `clipctl drives backup DRIVE --read-only` and
`clipctl drives start-backup TOKEN --read-only` for a file-review token.
`--read-only` cannot be combined with imaging or `--restore-mounted`.
These use distinct daemon commands so older daemons reject unsupported requests
instead of silently performing a live copy. The file-tree/SQLite backup format
is the same for either collection mode; the manifest records the enforced policy.

The source Drive record in each new manifest includes observed partition-layout
facts: partition number, start sector and checked byte offset, logical sector
size, type, table label/flags, and the immediate containing table's type and
identifier. Unknown values remain unknown, including older records and optional
inventory columns unavailable in older util-linux versions. Whole-volume,
encrypted-device and optical observations do not invent partition layouts. The
image still omits the parent disk's partition table. `lsblk` reports START in
fixed 512-byte sectors even with `--bytes`; this is separate from the reported
logical sector size. See the [upstream lsblk column definitions](https://kernel.googlesource.com/pub/scm/utils/util-linux/util-linux/+/refs/tags/v2.41.1/misc-utils/lsblk.c).

Eject and image preparation use a retained worker for folder flushes and unmount authorization. Other independent drives can continue synchronizing while authorization is pending. Completed flush status is durable before unmount begins. The coordinator retires conflicting watch/cache entries and waits for their worker pins to exit while retaining descriptor-free scheduling claims; unrelated observed subtrees remain watched. A busy external reader produces an error with the observed mount state. Cancelling remaining work waits for an already accepted unmount result: a completed eject is still reported as completed, and a cancelled image reports that the partition is unmounted without starting the copy. Unmount authority requests keep their actual reply lifetime, so shutdown may wait for the desktop authorization dialog to resolve.

After enrolled pairs finish, preparation also flushes the selected filesystem
through its retained source directory, including when there are no pairs. That
directory pin is released before unmount admission. A failed flush stops the
operation before unmount. This requests filesystem writeback for ordinary
applications too; it cannot compensate for a filesystem or device failing to
preserve accepted writes. A standalone guest probe isolates an exFAT durability
regression after directory bind mounts on `7.3.4-1-cachyos`; the identical probe
passes on `6.18.60-2-cachyos-lts`. This remains a current-kernel compatibility
limitation; see the completion audit and `scripts/drive_tools/VM_TESTING.md`.

Partition jobs retain their selected drive, destination and typed preparation phase. Image progress distinguishes copying from full verification. After restart, an unfinished job reports its last durable checkpoint and any confirmed unmount/completed-image facts. An interrupted authority request may already have taken effect; its message asks you to inspect current state. Restart does not replay mount actions automatically.

Before copying partition bytes, the daemon records ownership of the temporary
image. A failed or interrupted copy is cleaned up after the destination and
temporary file can be verified. If the destination is unavailable or the
filesystem identity changed, Jobs shows the pending cleanup and retained path.
The previous completed image stays available. An image that reached verified
publication is recovered through the publication journal.

Eject, image and read-only backup preparation uses the existing partition worker
for fresh inventory, device pins, destination checks and pre-unmount sync roots.
The scheduled partition observation must still match when preparation starts.
Source claims remain reserved through preparation, cancellation and shutdown;
backup preparation also reserves the exclusive backup slot. Before flushing,
the coordinator checks the captured settings, enrollment and RAM ownership
metadata against current state. Changed inputs stop the operation for a retry,
retaining any created destination directories. Preparation does not itself
unmount or request image-read authorization. The worker also checks the retained
device after flushing, before unmount admission.

Pre-unmount reconciliation and automatic synchronization read every saved pair
through the paged registry visitor, including legacy entries beyond the status
page. Paused ordinary pairs remain skipped; RAM sessions still require completed
initial population before a mounted partition can be ejected or imaged.

**Mount again after imaging** is an optional image-backup setting, off by default.
It restores a previously mounted partition only when this job confirmed its unmount,
including after cancellation or an imaging failure. Restoration remains owned work
until the mount request returns, and checks the original device lifetime before
requesting or accepting a restored mount. It requests the original driver,
observed NTFS pathname options and the mounted Btrfs subvolume ID through
UDisks. It checks the resulting driver, filesystem subtree, pathname options
and read-only state. If an
installed mount helper selects another driver or UDisks rejects an option,
Jobs shows the restoration warning alongside the completed backup.
[UDisks mount authority](https://storaged.org/udisks/docs/gdbus-org.freedesktop.UDisks2.Filesystem.html)
The CLI equivalent is `clipctl drives backup DRIVE --image --restore-mounted`.

File and image backups validate their selected destination against managed storage before preparation, including when it came from startup configuration. Prepared jobs retain their selected destination and its index exclusion while running; changing preferences does not retarget a prepared image job. Reviewed requests also retain their selection while queued. Direct `backup` requests resolve configuration when preparation begins.

Bulk collection uses the source and destination directory handles captured at admission. Replacing either pathname fails the job instead of switching its input or output to the replacement. Catalog collection also pins its selected state directory before creating its database.

Read-only image mount/unmount controls use the retained backup workers. Slow
UDisks authorization or filesystem calls retain their operation until the actual
reply, while configuration and unrelated folder synchronization stay available.
Cancellation before mounting cleans up a recorded loop mapping; once a
mount or retirement completes, Jobs preserves that completed result, including
any warning about recording its checkpoint.

UDisks assigns the image's mount location during its call. Before starting that
call, the daemon saves a local image-control journal and pauses optional content
indexing globally until it can establish the final location or confirm cleanup.
An uncertain reply keeps that exclusion, protects the backup from retention and
adds a recovery notice in Jobs. Restart reconciles provable checkpoints without
replaying UDisks calls. Image controls retain their local authority call until its
actual reply or connection failure, without a post-effect method deadline.

New image mappings save a local `image-loop` attachment record containing the
boot/namespace, device-node mount lifetime, kernel disk sequence and exact backing
file identity. Native cleanup uses an authorized read-only device descriptor and
Linux's loop-control ioctl. It checks the attachment before effects instead of
deleting through a potentially reused object name. An interrupted unmount can be
retried even when its filesystem view is already gone. If the old mapping has
ended, retry retires only its local records; a replacement mapping is refused and
left intact. A legacy ready mapping can be adopted only through its current
read-only mount evidence and verified backing descriptor.

Other raw-device readers can defer kernel loop retirement. Jobs keeps that
outcome unresolved and protected; close those readers and retry **Unmount
image**. A completed native detach remains completed if local metadata recording
fails, with a warning and retained recovery state. A loop setup whose reply or
attachment identity was never recorded still requires explicit recovery; restart
does not guess which mapping to delete.

These journals live only in the local `drives.sqlite` registry. Its version advances
to 3 on first use of an image control, so older daemons/helpers refuse it instead
of overlooking an unresolved mount. Saved catalog databases remain version 2.
Rebuild and install the daemon and its helpers together. The removable filesystem
receives no service metadata from this mechanism.

File-backup and catalog root preparation shares the four retained scheduling
workers. Fresh inventory, reviewed-root validation, destination creation, managed
storage checks and space admission happen there before copy admission. The
coordinator compares the captured settings, enrolled-root geometry and mount
observations before accepting the pins. Changed inputs require a retry; any
created destination directories are retained. Cancellation and shutdown wait for
the actual preparation call to exit without starting a cancelled copy. An
initial review check on the coordinator checks expiry only; workers still check
the original partition and pinned source/destination before execution.

Explicit pruning uses the same retained worker pool and works when the source
partition is offline. Startup recovery visits prepared publications, withdrawn
versions and catalog maintenance in bounded passes on that pool. Controls and
unrelated folder pairs continue while cleanup runs. Cancelling explicit pruning
pauses its journal until another prune request; daemon shutdown leaves automatic
recovery eligible to resume at the next start. Retiring and prepared destinations
remain excluded from indexing and sync enrollment while their journals exist.
Publication and final retirement enroll their destination in the persistent
backup-root registry in the same transaction as the completed record or journal
removal. This also migrates older destinations: removing their final version
keeps their exclusion, including after restart with no backup preference set.
If an older prepared backup finishes after a newer publication, it becomes
history without replacing the newer current reference.

Child lookups use Linux `openat2` (available since Linux 5.6), with
`RESOLVE_NO_XDEV` to refuse nested mounts before entering their metadata or
content handlers. The check covers same-filesystem bind mounts too, including
catalog files bound back into backup providers. Guarded content readers reopen
the retained child descriptor. Leaf symlinks remain inspectable metadata and
cannot authorize file-content reads. The original kernel `EXDEV` error is kept
in catalog coverage. See the [openat2 manual](https://man7.org/linux/man-pages/man2/openat2.2.html).
Unsupported kernels return a traversal error; there is no unchecked fallback.

Image admission retains a metadata-only pin to the selected device node before flushing or unmounting. Authorization must return that same block-device object and kernel disk sequence. Both image passes periodically recheck its lifetime, with a final check before publication. Device-path replacement fails the job and preserves the previous completed version. Disk sequences are transient observations, separate from persistent folder enrollment. Older `lsblk` versions can still supply browsing and sync inventory; imaging requires `DISK-SEQ` support and a kernel that supplies `BLKGETDISKSEQ`.

On Btrfs, file backups are published as read-only subvolumes. If the selected
destination already has a version for the partition, a new file version starts
from a writable snapshot of that read-only version. Reflink staging shares
unchanged blocks in changed files and partition images. Selecting a different
backup directory starts or continues the history in that directory. [Btrfs
subvolume documentation](https://btrfs.readthedocs.io/en/stable/btrfs-subvolume.html)

The review checks effective access to the destination and its existing
partition folder. It checks the Btrfs utility for file backups and verifies the
previous version's identity before reusing it. Creation and permission changes
can still cause a job to fail. A required reflink failure stops the job and
preserves the previous completed version. Other destination filesystems use
independent copies.

No completed versions are automatically discarded by default. Configure `backup_keep_versions`, then explicitly invoke pruning to remove older completed versions. Mounted image/catalog providers are retained. Incomplete versions have a distinct name and are never presented as completed backups.

Pruning accepts a persistent drive ID while the media is offline. A `/dev/...`
selector is bound to the current partition identity before the operation is
accepted. Unplugging the drive or reusing that node does not retarget a queued
prune. Retrying the same client request returns its original operation result.

Completed images can be mounted explicitly read-only from the backup submenu or CLI. These mounted images can supply contents to an offline catalog. Merely listing a catalog does not mount an image.

Image-provider admission records the exact mounted view in the local drive-state
SQLite database, alongside its backup record in one transaction. The observation
binds the backup/image path and UDisks loop owner to the root identity, namespace,
boot ID and kernel unique mount ID. A replaced mount or changed context cannot
supply catalog contents through an old record. Kernel unique mount IDs are
available since Linux 6.8 and are not reused during a boot; see
[statx](https://man7.org/linux/man-pages/man2/statx.2.html).
Missing older observations require explicitly unmounting/remounting the image
before it can serve catalog reads. Offline listings still work. Mount admission
fails and cleans up if the kernel cannot supply that identity.

If image-mount validation/publication fails after mounting, cleanup uses the
operation's actual mounted path and loop owner. It attempts to record those facts
for retry, still attempts cleanup if that write fails, and reports any cleanup
failure alongside the original error. Successful retirement clears the runtime
mount observation with the final backup state. These facts stay local; backup
manifest/public record formats and removable filesystems are unchanged.

Image controls save their boot and namespace before entering native authority on
the retained backup worker. They also save an application-scoped SHA-256 host
fingerprint derived from the configured machine ID; the raw machine ID is not
stored. A missing host identity leaves ordinary controls available but disables
automatic recovery across boots. See the [machine-id privacy guidance](https://www.freedesktop.org/software/systemd/man/latest/machine-id.html).

After a different boot on that same identified host, maintenance retires the old
runtime mapping records using metadata transactions only. This covers completed
mounts, partially unmounted views and a pending loop setup whose reply was never
recorded. It does not open old device/view paths, detach a reused loop number,
replay UDisks effects or alter the image payload. The backup header, attachment,
view and any owning journal must still match their captured evidence before the
transaction clears them. Optional indexing resumes through the existing policy
refresh after unresolved controls are gone. An explicit retry cannot overwrite
the older boot origin while recovery is pending.

Uncertain current-boot outcomes, legacy state without an origin, different hosts,
missing identities and inconsistent records remain protected for explicit
recovery. Same-user loops pointing at an image do not, by themselves, prove which
request created them. Restart recovery therefore does not adopt unidentified
live mappings. The real two-boot acceptance evidence is recorded in the
[completion audit](portable-drive-completion-audit-dev.md#image-state-across-real-reboots).

## Folder synchronization

Selected source subtrees must be actual directories within the selected partition.
Links inside a tree remain references; a replacement link cannot redirect the tree
root elsewhere. Each pass checks root identity, overlap and managed-storage boundaries
again. Moving a paired folder inside its source or into managed backups suspends
synchronization while preserving its files.

Use **Keep in sync → Pair with a folder…**. Initial synchronization gives both folders the union of their files. Later reconciliation compares content fingerprints with the saved common baseline; modification time alone never decides which side wins.

Concurrent edits to `report.txt` preserve `report.portable.txt` and
`report.local.txt` on both sides and create a persistent conflict record.
An occupied preferred name gets a content suffix. Sync checks both sides
for an unused name and adds a number if the suffixed name is occupied.
Previously recorded conflicts keep their variant names. Choose the
same original on both sides to resolve the conflict. Acknowledging it keeps
its variants and dismisses the current notice. After the originals agree,
a later set of concurrent edits can start a fresh conflict, including edits
that restore the same conflicting contents. Directory and type conflicts
preserve complete variants.
A deletion concurrent with an edit restores the edit and reports the conflict.

Deletion propagation starts disabled: a missing file is restored from the other side. Enable deletions explicitly after the initial merge when you want confirmed removals to propagate. Missing media, read failures, excluded coverage, and incomplete scans never count as deletions. If a mounted driver refuses the atomic no-overwrite
move used to stage a deletion, Jobs reports the reason and the file stays in
place. This applies to the tested ntfs-3g mounts.

Close/write/rename notifications reconcile changed files promptly, with periodic inventories to recover missed events. Unchanged file fingerprints are reused only on known precise filesystems with validated live roots and complete watch coverage. Reconnection and daemon restart force fresh comparisons. Four bounded reconciliation slots keep full scans and initial RAM population off the coordinator. Work on the same partition or overlapping destination waits for its current writer to finish; independent pairs can reconcile concurrently. A separate bounded bulk worker keeps large file backups from blocking another partition’s RAM writeback. Change batches coalesce while their pair is busy. A separate four-slot watch pool keeps directory reads and registration off the event drain. Each enrolled tree uses at most one watch slot, so independent roots can still register while it is stalled. Registration changes request fresh comparisons; incomplete coverage retains the periodic fallback.

Event queue overflow rebuilds directory watches as well as comparing contents,
so directories created during lost events regain prompt notifications. Exhausted
watch quotas retry at the configured synchronization interval. If inotify itself
is unavailable, synchronization uses periodic fresh comparisons and retries
watcher creation at that interval. Explicit synchronization remains available.

The drive status worker also tracks each mounted drive's current mount
identity. A remount at the same path schedules a fresh comparison when
discovery next runs, even if the drive label and partition identity are
unchanged. A failed inventory read preserves local work. Sync catches up
automatically when discovery can read the mounted drive again.

The daemon validates partition identity and additional device evidence before
writing. Ambiguous cloned UUIDs suspend automatic synchronization. A replaced
local folder requires re-enrollment. A new Btrfs folder or RAM pair also records
the selected source directory's persistent identity. Mounting another subvolume
on the same partition suspends its sync. The pair resumes when the enrolled
tree returns, including at a new mount path. The daemon can find the enrolled
tree through another visible mount of the same partition. It prefers a
writable route to that tree and checks block-device write protection
independently of each mount's options. Older pairs can acquire this binding
when a previously saved scan proves the source identity. Older pairs
without that evidence still use their partition identity.

An interrupted copy or deletion on a Btrfs source keeps its recovery record
with the source subvolume. Sync for a different subvolume on the partition
can continue. Recovery checks the staged data when the original view returns.
This recovery metadata stays in the local registry.

Folder sync compares regular-file contents and symbolic-link targets. Newly
copied or replaced regular files request the source permissions and modification
time. A failed metadata call leaves that copy incomplete; the destination may
still expose fixed permissions or round timestamps. Changes only to permissions,
ownership, ACLs, extended attributes or directory metadata do not trigger sync.
Those fields are not mirrored by the content reconciliation policy.

Use Files backups to retain the source metadata and per-field fidelity report
in a checksummed manifest. Its captured ownership, modes, dates and raw extended
attributes remain available even when FAT32, exFAT or another destination cannot
represent them. Folder-sync baselines track common content and link signatures;
they are operational change records rather than an archive of metadata versions.

Sync stages both new and replacement symbolic links. It checks the exact
target bytes before installation and reads them from the installed link before
committing a baseline. Fresh names use atomic no-overwrite installation. A
restart can remove a verified stage and retry the copy. Changed, rewritten
or unacknowledged stages are kept for review.

Native FAT32 and exFAT cannot store symbolic links. Sync retains those links
on their original side, finishes independent changes, and reports the number
of affected paths and the first path in Jobs. A conflict involving a link
that cannot be represented keeps both originals. The incomplete pass retains
its confirmed copies and the previous last successful sync time. An incomplete
initial enrollment remains paused until a complete pass succeeds.

NTFS names containing a colon can address an alternate data stream. The daemon
guards those paths on NTFS3 and on kernel `ntfs` or userspace `ntfs-3g` mounts
using the Windows stream interface. The default interface on kernel `ntfs`
and userspace `ntfs-3g` accepts literal colon filenames. When the daemon cannot
establish the pathname behavior, Jobs reports the ambiguity and preserves the
files. [Linux NTFS driver documentation](https://docs.kernel.org/next/filesystems/ntfs.html), [NTFS-3G manual](https://github.com/tuxera/ntfs-3g/wiki/Manual#alternate-data-streams-ads)

Native FAT32, exFAT and NTFS acceptance now verifies the same pair after a safe
eject and a change to both its device and mount paths. Offline edits merge using
the saved baseline, including preserved timestamps. Attaching a cloned partition
ID suspends queued writes until the ambiguity disappears; the pair then resumes
automatically. See the [native reconnect evidence](portable-drive-completion-audit-dev.md#native-reconnect-and-cloned-partition-checkpoint).


## Offline catalogs and exclusions

**Save / update catalog…** stores hierarchy, names, sizes, types, available modification times, and coverage status without copying file contents. **Mount saved catalog** exposes a read-only ordinary filesystem view. Saved catalogs remain accessible from the sidebar after the original drive is removed.

Saving opens a review with entry, database-byte, depth and time limits. Edit the
four budgets or choose **Use larger limits** for this capture; **Use configured
limits** resets them to the current defaults. Canceling the review starts no job.
The selected budgets are recorded with the catalog and do not change later
captures. Catalogs created by older versions have unknown capture budgets.
Captures use the retained background pool, with one capture by default and up to
four configured independent captures. File backups remain exclusive. Independent
drive synchronization continues while a capture runs.

The CLI supports individual per-run overrides; omitted fields inherit the
daemon's configuration when the retained worker is launched:

```sh
clipctl drives catalog part:PARTUUID --max-entries 1000000 \
  --max-bytes 1073741824 --max-depth 128 --timeout-seconds 1800
```

Without flags, the existing configured-limit request is unchanged. Explicit
overrides use a distinct request that older daemons reject, so they cannot
silently ignore the requested budgets. Reaching a limit still produces disclosed
partial coverage rather than claiming a complete listing. Effective budgets are
local SQLite metadata; nothing is added to the removable filesystem.

New catalogs record direct-listing and descendant coverage for each directory.
A folder labeled **Partial catalog** has failed, excluded or unvisited descendant
metadata; a configured exclusion remains **Not catalogued**. A partial directory
listing returns I/O failure at the end of its known entries. Looking up an
uncaptured name in that directory also returns I/O failure, so missing metadata
cannot claim the file was absent. A completed empty directory still lists normally.

The read-only `user.little-clip.catalog.details` extended attribute exposes
bounded JSON coverage, typed failure stage/reason/errno, observed source
mount/namespace and modification-time storage resolution. Per-entry failures and
directory coverage also remain in the paginated SQLite catalog. Capture does not
read file payloads. Redaction removes descendant records and updates retained
ancestor coverage; it preserves the original capture date.

Captured timestamp seconds/nanoseconds are preserved exactly. Precision is a
separate source-driver fact, never a content-matching rule: FAT modification time
has two-second storage resolution, exFAT ten milliseconds, and kernel NTFS and
NTFS3 one hundred nanoseconds. These follow the kernel's
[FAT timestamp conversion](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/fat/misc.c),
[exFAT timestamp conversion](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/exfat/misc.c)
[NTFS3 timestamp conversion](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/ntfs3/ntfs_fs.h),
and [kernel NTFS superblock setup](https://raw.githubusercontent.com/torvalds/linux/refs/heads/master/fs/ntfs/super.c).

Other drivers, including FUSE adapters, remain explicitly unknown. A nanosecond
field or a filesystem label never proves finer resolution. Catalog details show
the source mount type independently of the drive label. Existing provider
revision/hash validation stays conservative.

The mounted view preserves signed fractional modification times, including dates
before 1970. Invalid stored nanoseconds or unrepresentable capture/redaction dates
return `EOVERFLOW` rather than replacing the original date with a capture date.
The helper uses the corrected upstream
[fuser time conversion](https://github.com/cberner/fuser/blob/v0.18.0/src/time.rs).
Its FUSE request loop remains single-threaded, with at most 128 open provider
handles and 1 MiB per read request. Large client reads are split by the kernel;
each request still validates its retained provider before and after reading.

Saved FIFOs, sockets and device nodes are inert metadata entries. Files shows
their original type and skips content-preview jobs. The mounted view represents
these entries as regular-file metadata placeholders whose opens return
`EOPNOTSUPP`; they cannot create live pipes, sockets or device access. The
original numeric mode/type, size, dates, owner and available device number remain
in the saved record. Special entries do not make a metadata-only catalog partial
merely because their payload was not read. Backup/sync collectors retain their
existing unsupported-special-file warnings.

The read-only `system.little-clip.catalog.entry` extended attribute exposes the
original entry record, capped at 64 KiB. Unix paths and link targets retain their
original bytes. Device numbers absent from older records remain unknown.
Use `lgetxattr` to inspect a saved symlink itself. The `system` namespace is used
because Linux rejects `user` attributes on symlinks before reaching FUSE; the
attribute is generated metadata and cannot be written. Safe relative symlinks
within the catalog, including links back to its root, remain navigable. Absolute,
escaping and uncaptured targets remain unavailable for traversal while their
original link text remains inspectable through this attribute. These choices
follow the kernel's [special-inode behavior](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/inode.c),
[FIFO open behavior](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/pipe.c)
and [xattr namespace checks](https://raw.githubusercontent.com/torvalds/linux/v6.12/fs/xattr.c).

Catalog directory entries retain their stored positive row ID plus two as a
stable inode and resume cookie. Nested `..` entries identify the captured parent;
the virtual root identifies itself. Invalid or overflowing stored IDs return an
overflow error, and negative directory offsets are rejected. Valid cookies extend
through the largest signed Linux seek offset, with normal end-of-directory
behavior after that entry.

New catalog databases use version 2 so older helpers reject their partial-listing
semantics. Updated helpers also read version-1 catalogs, whose missing precision
and directory details remain unknown. Ordinary drive state and backup manifests
retain version 1. Keep the helper and applications from the same build together.

Listing and stat operations work offline. Opening a regular file requires a
matching mounted original or available backup provider. Unavailable contents
return a media error, and changed revisions return a stale-entry error.
Symlink targets outside the captured tree remain metadata-only.

Some exFAT FUSE image mounts report modification times in whole seconds.
If the file size and whole-second timestamp match, catalog reads can use a
saved SHA-256 fingerprint or one from a checksummed file-backup manifest for
the same captured source directory and file revision. This also works when
the matching file backup's manifest is available on its own. Manifest lookup
uses the catalog's saved byte and time limits. The retained image file must
match the fingerprint. A precision mismatch without a usable fingerprint
still returns a stale-entry error. The read-only image remains available for
direct browsing.

For mounted originals without a saved fingerprint, validation compares the
captured root and the file's complete observable revision, including inode and
change time, using the retained descriptor. Unknown legacy root/revision facts
require refresh. A verified matching file-backup manifest can also supply a
fingerprint for checking the mounted original; a changed original then falls
back to an intact backup. This lookup reuses the bounded provider candidates and
the catalog-mount exclusion guard. It does not read source payloads during
catalog capture. FAT32 can retain every observable revision field after a
same-size rewrite with restored modification time: metadata alone cannot prove
identical contents in that case.

Capture can reuse SHA-256 fingerprints from completed file backups without
reading the source file contents. It prefers the explicit current version, then
visits completed history in reverse registration order until eligible files are
covered or the capture budgets are exhausted. This optional enrichment requires a
matching drive/evidence, source-root identity and full per-file revision, plus
recorded support for queried change timestamps during backup collection. The
current conservative eligibility is Linux 7 or later with an observed ext4,
Btrfs, XFS or tmpfs driver and nonzero fractional change time. This follows the
kernel's [multigrain timestamp model](https://docs.kernel.org/7.2/filesystems/multigrain-ts.html);
nanosecond storage precision alone does not qualify. FAT32, exFAT, NTFS, unknown
drivers, older kernels and legacy manifests do not import hashes by size/mtime.
Their ordinary metadata capture still works.

The backup manifest is checksummed and queried through one retained descriptor,
within the catalog byte/time budgets. Corrupt, replaced, oversized or unsupported
manifests leave the metadata catalog usable and roll back imported hashes.
The additional collection-provenance field is optional; existing manifest and
catalog versions are unchanged. Manifest verification shares one byte allowance
equal to this capture's database-byte budget, reserving the observed file length
before each checksum check, including unsuccessful checks. Explicit larger
capture limits also increase that allowance. A failed candidate rolls back only
its own imports, so an older valid candidate can fill gaps without replacing
verified current-version hashes. Registry/header/row decoding is bounded, and
history uses an indexed cursor without a history-wide sort or repeated catalog
scans. Metadata remains usable when optional enrichment cannot continue.
The full uncertain-provider policy remains unfinished.

Capture can also reuse an enrolled partition/subtree's portable sync scan under
the same conservative queried-change policy. The local operational SQLite state
stores a small versioned provenance record with the drive/evidence, raw subtree,
source birth identity, boot, namespace, unique mount ID and scan generation.
Eligible cached file rows carry that generation; publication commits rows and
provenance together. These records and markers stay local and create no metadata
files on the removable medium. They extend the existing sync scan cache rather
than creating a second index.

Catalog enrichment checks both generation and full file revision, maps subtree
paths without losing raw names, and retains verified backup hashes in preference
to sync candidates. Candidate/row decoding is bounded and uses one registry read
snapshot. Invalid, unavailable or oversized optional data leaves ordinary metadata
usable. Capture reads no source payloads to obtain these hashes. Fresh portable
observations from named syncs refresh their cached rows; incoming copies await a
new observation. Legacy or mismatched row generations must be rehashed before
publication can attach new provenance. Directory-change fallbacks take fresh full
comparisons, and coarse/unknown source filesystems cannot reuse a whole scan.
FAT32, exFAT and NTFS retain metadata-only behavior for this enrichment.

File-backup providers must retain their saved directory identity; replacing a
backup directory does not authorize the replacement to supply catalog contents.
Older records without that identity cannot supply file contents. When a catalog
entry has a digest, validation hashes the same retained descriptor used for reads.
Without a catalog digest, a file backup additionally needs its verified completed
manifest. The manifest must describe the same captured source root and full file
revision, including change time and inode, and supply a valid SHA-256 fingerprint.
The provider's retained file is checked against that fingerprint before any bytes
are returned. Equal size and modification time alone cannot authorize altered
backup contents or a later, different source revision. A legacy catalog without
source identity needs a refresh or an already captured content digest. Manifest
verification streams the full manifest for each such open; it does not load the
whole hierarchy into memory or hash source payloads during catalog capture.
Manifest names use guarded parent-relative opens, rejecting leaf bind mounts
before opening a foreign FUSE file. The file-backup manifest location and bounded
entry lookup are shared with catalog fingerprint enrichment.
Provider directories and manifest parents use their recorded ordinary paths.
Resolution refuses catalog bind mounts and symlink substitutions before opening
directory metadata, then retains the admitted directory descriptor.
Each mount crossing checks the mount ID of a retained `O_PATH` descriptor
against the live mount table before descending. The same check applies to a
provider already held open, so a catalog newly bound over a backup parent
returns a stale-file error while ordinary eligible mounts remain usable.
A stale candidate can fall back to another matching backup, while an already open
file keeps its chosen provider and reports stale data if that provider changes.
Catalog listing and stat use the saved metadata while provider opens and reads
run outside the catalog state lock. Each mounted catalog admits up to three
provider operations at a time. Excess opens and reads return the retryable
`EAGAIN` error while a fourth request thread remains available for metadata.
Open file-backup providers retain shared, nonblocking directory leases across
processes. Pruning requires an exclusive lease, so a reader remains protected even
if its catalog status is missing. Mounted-catalog checks visit all saved records
and include actual mount observations rather than relying on the status page.

Pruning now withdraws each selected completed version and records its retirement
in the same SQLite transaction before changing files. Its private
`.pruning-{version UUID}` name stays in the recorded backup parent. Cleanup checks
the retained artifact and parent identities, manifest checksum and current-version
pointer; it never follows nested mounts or symlinks while removing a tree. A
version undergoing cleanup cannot supply new catalog opens or incremental bases.
The local version-1 `backup-prune` journal contains the saved backup record, parent
identity, quarantine observation and paused flag. It contains no file payloads or
new metadata on the source drive.

Interrupted cleanup resumes through the existing backup recovery entrypoint.
Cancellation pauses that version's cleanup across restart; repeat the explicit
prune request to resume it. Failures retain an actionable recovery record and
completed removals remain counted. On Btrfs, cleanup first attempts subvolume
deletion. If local policy denies it, the withdrawn owned subvolume can be made
writable and removed with guarded ordinary directory operations. Current versions
remain sealed. Permission or identity failures retain the retirement record;
cleanup does not elevate the daemon or change filesystem mount settings.

The reloadable `drives.catalog_workers` setting allows one to four independent
catalog captures at once, defaulting to one. Raising it admits queued independent
captures; lowering it lets accepted work finish before admitting more. Captures
of the same partition or overlapping source wait for one another. File/image
backups remain exclusive with catalog captures, and metadata cleanup waits for
live captures to release ownership. The review displays the configured capacity;
its larger-run button changes only that capture's metadata budgets.

Catalog creation journals private staging ownership before writing metadata.
Cancelled unfinished captures are removed; interrupted captures are recovered by
the daemon's metadata maintenance worker without needing the original drive.
A sealed capture is checksummed, installed and published after restart. Changed
or unrecognized staging artifacts are retained with recovery status rather than
deleted. A cancellation arriving after sealing can still finish publication and
returns the completed result. Previously published catalogs remain available.

Folder **Catalog / indexing policy…** settings distinguish metadata catalog admission from search/content indexing. Excluding a subtree stops traversal before enumerating its children. These exclusions do not omit files from a full backup or an enrolled folder synchronization. Sync still needs its own minimal comparison baseline.

Native testing found an unresolved NTFS3 `nocase` issue on the tested 6.18.65
and 7.3.6 kernels: after a cold remount, looking up alternate folder spellings
through metadata-only descriptors can make the driver mark the volume dirty
and refuse its next mount. This also reproduces without the application.
**NTFS3 with `nocase` is unsupported.** Default NTFS3 remains supported.
This is a support limitation. The service does not reject the mount option,
force a dirty volume to mount or repair it automatically. See the standalone
control in `scripts/drive_tools/VM_TESTING.md`.

Rules are stored locally against the partition's persistent identity. A current
`/dev/...` selector is resolved when the edit is accepted; it is not the saved
policy address. Use the persistent drive identity for offline policy edits.
Changing a mount directory or device node does not move the rule to another
partition that later reuses the old node. Folder addresses retain their original
Unix name bytes and remain relative to the partition root.

Use **Jobs → Measure local metadata** or `clipctl drives storage` to account for
that retained state. The dated job reports baseline names/fingerprints, retained
sync/RAM inventories, pending-path bookkeeping and registry rows separately from
optional saved catalog files. It works without the original media or a backup
directory setting. Opening Jobs or polling status does not start a measurement.
The report remains in job history after restart. Cancel stops an active query;
SQL work also has a 30-second measurement budget and does not publish a partial
successful report.

Initial and routine drive discovery and RAM-storage availability checks run on one retained
worker. A slow filesystem observation leaves settings and independent sync jobs
responsive; repeated refreshes coalesce to the latest settings. Changing the RAM
directory or minimum available memory shows **Checking RAM storage availability**
until the matching check completes. Drive status can follow a completed mount or
unmount operation asynchronously; it is observational and never authorizes a
write. Policy publication obtains its own fresh inventory and verifies that the
mount inventory stayed unchanged. Shutdown retains probes until they actually
exit. Startup initially reports **Checking mounted drives** until its first
observation completes. Image mount/unmount controls use retained backup workers.
Measurement's initial state-root pin and some operation-admission checks
still perform synchronous filesystem work.

Catalog mountpoint preparation, helper readiness, unmount commands and server
retirement run on one retained catalog-control worker. Requests serialize with
other catalog controls and metadata maintenance; independent sync remains usable.
A ready helper remains owned if publishing its mount record fails, and explicit
unmount can retire it even when that failed transaction saved no mount path.
Unmount checks the live mount table before retiring the saved view and its
no-index boundary. If the view is still mounted, the daemon keeps the helper
and the record available for retry. Startup clears a saved registration whose
mount is already gone without issuing another unmount.
If the same registered catalog has moved before unmount starts, the job reports
its current location and keeps the registration. After admission, the helper
uses the retained parent directory as its working directory, so a parent rename
does not redirect it to a different directory at the old path.
An explicit unmount records the selected mount in the local Jobs record before
calling the helper. After a crash, startup can finish the original job when the
same boot and mount namespace show that the registered view is gone. An
unresolved removal remains interrupted. Repeating the same request ID returns
the recovered job.
Late cancellation does not hide a completed mount or unmount. Shutdown drains
the active control before retiring its helpers, preserving failed/busy mount
records for recovery. Initial catalog cleanup visits bounded saved-key pages,
including records beyond the status window and orphaned owned mounts with no
published mount path. Unexpected legacy paths or changed mount ownership retain
their boundary for explicit repair.

Scheduling probes also run on a separate four-slot retained pool. They resolve
device selectors and observe source/export destination regions without creating
output directories. File-backup and catalog requests additionally prepare their
retained roots on this pool; direct file-backup preparation may create its
configured destination through the guarded directory creator. Busy probes keep
their slots until the underlying calls exit, including after cancellation.
Settings that do not need those probes
and an already enrolled independent sync pair remain usable when all four slots
are occupied. Changed mount observations are rejected or scheduled again; these
scopes never replace the fresh checks used to prepare and execute a mutation.

Reconciliation root preparation now shares the four retained sync-worker slots.
It captures enrollment, RAM ownership and managed-storage settings, validates
fresh drive/mount facts and pins both roots off the coordinator. Changed inputs
require another preparation before copying. Accepted catalog/image/control
requests take priority over automatic preparation for their drive. The copy worker
checks managed paths again before scanning or installing files. Cancelling or
stopping the daemon retains blocked preparation until the underlying call exits.
Worker names identify their storage role for diagnostics.

Logical row bytes count stored text and raw path bytes without materializing
every JSON record. They are components of registry storage, with page/index
overhead excluded. The registry file observation includes `drives.sqlite`, its
WAL/shared-memory files and the local `index-policy.json` snapshot. Saved catalog file sizes are separate; missing saved
files are explicitly counted as unavailable. File lengths may change during
measurement. The report's scope is local drive-service metadata and registered
catalogs; backup payloads and the search service's own databases have separate
owners.

Whole-drive and folder editors read saved rules before displaying editable
settings, independently of the recent status page. A failed or cancelled lookup
cannot open an editor with default flags. If the folder has no explicit rule,
parent exclusions still apply. Saving a rule publishes the indexing exclusions
before its job reports success.

The job shows **Updating indexing exclusions** while filesystem observations are
pending. A changed policy pauses automatic indexing until it can be verified;
unrelated drive synchronization and configuration continue. If observation fails,
indexing stays paused and the job reports the failure. Saving the rule again
requests a fresh observation. Cancelling an already-applied rule retains its
saved settings and eventual publication result.

`clipctl drives get-policy DRIVE_ID [RELATIVE_FOLDER]` reads the same rule
without creating a job. Omit the folder for the whole partition. The `policy`
write command requires both `--catalog true|false` and `--index true|false`, so an
omitted flag cannot reset the other setting. Whole-partition `pair` commands also
accept an omitted `--subtree`.

Policy commands also accept a currently discovered `/dev/...` selector. It must
resolve to one unambiguous persistent identity, which is bound before the write
is accepted. A reused device node cannot retarget an already accepted rule, and
retrying the same request identity returns its original result. Persistent IDs
remain editable without the media. Selector preparation does not hold the
admission/cancellation mutex or a database write transaction while inventory runs.

Equivalent relative spellings such as `folder//child/` and `folder/./child` use
one rule address, preserving non-UTF-8 path bytes. A local transactional migration
combines legacy spelling aliases conservatively: either alias excluding catalog
or indexing keeps that exclusion until an explicit replacement is saved. The
migration is paginated and rolls back completely on failure. An inconsistent
saved key is refused instead of overwriting another policy. Parent escapes and
NUL bytes are invalid.

For an existing folder on mounted media, policy lookup uses the filesystem's
name resolution. If multiple saved spellings resolve to the same folder, the
editor shows both effective settings and preserves any saved exclusion until an
explicit save. Saving consolidates those spellings under the observed folder name
in one transaction. If the saved rules change while the edit is queued, review
the settings again before saving. Offline and future-folder edits still use the
supplied relative address.

The daemon's local `index-policy.json` also records filesystem coordinates and
boot/namespace/mount observations. Background clients use temporary O_PATH metadata
pins to resolve symlink and observed bind aliases. Those pins are released after
each check; policy observations do not keep media mounted. Mount-table polling
refreshes a bounded cached inventory after namespace events instead of reading
mountinfo for every file. A moved mountpoint, missing origin or changed observation
cannot reuse an older allowed result. New publications also refresh renamed mount
targets, which need not produce a mount event.

A rule whose source is offline retains its prior same-boot filesystem observation
while aliases remain mounted. Its old literal pathname is not applied to unrelated
replacement media. Removing the policy releases that observation; returning the
source refreshes its lifetime. For FAT/exFAT/NTFS, partition-relative exclusions
are projected through currently visible whole-volume and subtree views. A
subtree-only bind remains unavailable as a generic whole-partition root for copy,
backup or sync. Mounted catalog and image views have explicit exclusions; their
paths come from bounded pages of their mount registries without decoding all
historical backup/catalog headers.

Search-index exclusions also ask the mounted filesystem to resolve a rule's
spelling before comparing current object identities. This covers a folder saved
before it exists and later created with different capitalization, without
guessing Unicode or filesystem upcase tables. Missing rules do not exclude
unrelated names on a case-sensitive filesystem. The fallback performs metadata
lookups only, with no directory listing, content decoding or retained media pin.
When only partial views remain and the parent cannot be looked up to distinguish
an alias from a disjoint rule, those uncertain views are excluded in full. A
whole-volume view lets the filesystem establish the more precise boundary.

These observations use Linux 6.8+ non-reused mount IDs. Older nonempty literal-only
policy files and unavailable/uncertain mount context pause background indexing
until the daemon publishes a verified observation. A failed policy observation
installs a fail-closed publication and reports the failed job. Explicit file
opening, full backups and enrolled sync retain their independent admission rules.
Btrfs per-subvolume object device numbers do not select mount boundaries: mount
continuity uses the non-reused mount ID, and filesystem projection uses mount-table
coordinates. Exact pinned-object identity checks keep their original fields.
Native ASCII/Unicode future-name checks pass on FAT32, exFAT and NTFS3, including
NTFS3's `nocase` option. Catalog capture separately compares the current rule
object with the directory boundary through its guarded source root before
hashing or descending. This respects catalog exclusions even when search indexing
is enabled, without removing files from full backups or sync. Missing rule names
remain distinct where the filesystem treats them as distinct.

Historical cleanup accepts exact saved paths offline. For another spelling, new
catalogs can ask their verified original mount to resolve the name. A pinned
canonical directory avoids enumerating its children or unrelated siblings; a
bounded metadata cursor handles saved names after a case-only rename. These
checks read no file payloads and preserve the capture date. New catalog databases
record the source path and boot/namespace/non-reused mount lifetime locally for
this purpose; no marker or naming table is written to the source media.

When that context is missing, replaced or unavailable, alias cleanup remains
pending with an error rather than claiming the records were removed. A remounted
volume cannot reuse an earlier mount lifetime. Exact saved-name exclusions still
work offline; an explicitly selected whole-drive catalog exclusion removes all
saved entries and lets uncertain pending cleanup finish. Offline arbitrary-alias
resolution, broader relocation and consumer matrices remain acceptance work.
Catalog status shows the retained error. Its unmount suggestion appears only
while that catalog has a mounted view; the settings notice does not imply that
unmounting alone resolves every cleanup failure.

New catalog/indexing rules require a partition or filesystem UUID, including
when the request names a current `/dev/...` node. Saving a device-only owner is
refused before acceptance. No UUID or marker is written to the media.

Legacy exclusions naming only a device node remain stored for review instead
of following a reused node. An unresolved content-index exclusion pauses optional
indexing; an unresolved catalog-metadata exclusion holds new catalog captures.
Catalog-only exclusions retain their separate content-index permission. Full
backups, enrolled sync and explicit file access keep their independent rules.

**Drive jobs** shows the unresolved rule even when it is older than the current
status page. To retain its exclusion, set the replacement policy on the intended
drive first, then choose **Remove obsolete rule**. A publication failure reports
when a policy was nevertheless saved; inspect its stored flags before removing
the old rule. Removal checks the exact reviewed record and refuses a changed
one. Removing a rule does not restore metadata already redacted from historical
catalogs. Multiple unresolved rules are reviewed one at a time.

Status exposes the latest publication error and one unresolved rule through
`index_policy_error` and `policy_review`. A confirmed removal remains reported
when another rule or a publication failure still prevents an indexing refresh.

Catalog collection and published indexing policy load every saved rule through
bounded SQLite pages from one retained snapshot. The page size does not limit the
number of rules honored. Published paths are sorted and deduplicated. Background
index clients retain their one-MiB registry read limit: an oversized, unreadable or
malformed registry blocks background indexing rather than accepting a partial list.

The focused private desktop acceptance scenario uses `--policy-editor-only` with
`scripts/portable_drive_acceptance.py` in either appearance. It seeds rules older
than the first status page through actual CLI device selectors (including an
alternate folder spelling), reopens both editors and verifies that saving
unchanged settings retains both stored flags.

Files labels excluded catalog folders **Not catalogued**, while a captured empty
folder remains empty. Opening an excluded folder reports that its contents were
excluded from the saved catalog. Coverage labels do not change file identity or
authorize content access. Catalog directory inventories do not probe file payloads
to classify their formats.

Excluding catalog metadata also queues removal of the saved descendant records
from existing catalogs for that drive. Each mounted view retains its immutable
snapshot until unmounted; close open files if unmounting reports that the view is
busy. Cleanup survives daemon restarts and does not require the original medium.
Repeated pending exclusions coalesce. Existing exclusions from older versions are
enrolled once during startup.

The catalog keeps its original capture date, source modification dates and original
coverage warnings. Metadata removal adds a separate redaction date and a virtual
filesystem revision, so cached previews cannot stand in for the changed snapshot.
Re-enabling catalog admission does not recreate deleted metadata; capture a new
catalog to include it again. Backup payloads/manifests and enrolled synchronization
baselines remain independent of this optional catalog cleanup.

The saved-catalog menu shows the capture date, any later redaction date, pending
snapshot release and cleanup failures. Its policy dialog explains this before
saving an exclusion. The focused private acceptance scenario is available with
`scripts/portable_drive_acceptance.py --catalog-redaction-only --appearance dark`
(or `--appearance light`), using the same owned fixture setup described below.

Cleanup compacts the local catalog database on the bounded bulk worker after its
readers retire. Compaction can require temporary free disk space; failed cleanup
retains its intent for retry. SQLite can change implicit rowids during compaction,
which is why an existing mounted view keeps its reader lease until unmounted.
[SQLite VACUUM documentation](https://www.sqlite.org/lang_vacuum.html)

The focused private-desktop check covers this distinction and the wrapped
navigation error without repeating RAM population or backup setup:

```bash
python3 scripts/portable_drive_acceptance.py --appearance dark --catalog-boundary-only --output-dir /tmp/catalog-boundary-dark
python3 scripts/portable_drive_acceptance.py --appearance light --catalog-boundary-only --output-dir /tmp/catalog-boundary-light
```

Shelf reference summaries, recursive photo similarity, audio constellation discovery,
and image hash sorting honor drive indexing exclusions. Explicit folder browsing and
individual-file opening remain available. Recursive photo discovery skips child
symlinks. Image sorting checks the policy before decoding or reusing a thumbnail's
hash. It shows excluded images without a sort value and can resume when the rule
changes. The periodic drive worker retires cached Shelf summaries, photo similarity
state, audio map discovery, and image sort results after observing a policy change.
It also clears session answer values and learned extraction plans while keeping
the questions and columns. Known exclusions keep those rows out of the answer
queue. The worker checks live aliases before reading, before inference, and before
delivering an answer.
Accepted saves, sends, and collected items remain available.

An observed drive policy change also clears worker-backed search results,
their explanations and pending previews. Files reruns the accepted query when
the policy is readable, while keeping any unfinished draft in the search box.
Local filename filtering and ordinary browsing remain available. The search
worker checks the policy publication before returning preliminary or final
results.

Catalogs, RAM mirrors, and backup destinations do not automatically enroll in content search. The default catalog budget is 250,000 entries, 256 MiB, depth 64, and ten minutes. The database byte limit is enforced independently of the entry limit (minimum 128 KiB). A budget limit or read failure is disclosed as partial coverage; excluded directories are not represented as known-empty folders. Explicit metadata redaction preserves the catalog's capture date and discloses the later change.

Admitted backup destinations remain registered locally even when they are used only
once or a backup fails. Their index exclusion is published before collection starts,
and synchronization cannot enroll inside those managed roots after restart. Completed
versions from older service releases also supply their historical backup roots.

## Configuration

Add overrides to the existing application configuration. The backup destination can also be selected through the UI or CLI; leave it unset to retain the lazy prompt. Explicit selection saves only `drives.backup_directory` to the daemon's active configuration file, preserving comments and unrelated settings. It uses a guarded, revision-checked atomic replacement and flushes the file and containing directory. Starting the daemon or browsing drives does not create or rewrite the configuration.

Destination preparation and preference-file I/O use one retained worker, so a
slow filesystem leaves unrelated controls and synchronization responsive. An
explicit selection already saved completes even if cancellation arrived during
the save. A known successful file save stays selected if the subsequent local
registry update fails; the job reports both effects. File-save errors retain the
previous runtime selection and report that installation may be incomplete,
since a durability error can follow replacement. Reload before retrying such an
error. Successful registry publication stores a small local receipt so a reviewed
backup's result, including restart recovery, can disclose its saved preference.
This adds no metadata to removable media. A crash between the file save and that
receipt still relies on the configuration file and the interrupted-job warning.

```toml
[drives]
# backup_directory = "/path/to/backups"
ram_capacity_limit = 4000000000
ram_min_available = 8000000000
ram_directory = "/tmp"
ram_session_max_bytes = 6000000000
ram_total_max_bytes = 16000000000
ram_session_max_entries = 2000000
ram_total_max_entries = 4000000
ram_max_sessions = 8
catalog_max_entries = 250000
catalog_max_bytes = 268435456
catalog_max_depth = 64
catalog_timeout_seconds = 600
catalog_workers = 1 # 1..4 concurrent captures on independent sources
sync_interval_seconds = 30
# backup_keep_versions = 3
```

Reload the application configuration through `clipctl reload`. Removing the backup-directory setting and reloading clears the selection; older SQLite preferences cannot restore it on restart. Drive enrollment, deletion decisions, baselines, operation results, conflicts, and catalogs are operational state under the XDG user-data directory in `little-screen-clip/drives`. Paths retain their original Unix bytes. Devices need no marker files or Git repositories.

The reload receipt identifies the queued drive-settings operation. Check its
completion with `clipctl drives status`: applying the application's other settings
does not mean asynchronous drive validation succeeded. An admission refusal is
reported separately, and an unavailable optional drive service is disclosed.

Reload validates a selected backup directory on a retained worker, so a slow
destination leaves unrelated controls and synchronization responsive. New RAM
allocations wait until reload retires, and quota reductions cannot undercut
retained sessions. A cancelled or failed reload leaves the previous runtime
configuration selected; created directories are retained. A newer preference or
enrollment can invalidate a prepared reload, which reports a retry instead of
overwriting that choice. Basic reloads without a backup destination remain
available when optional catalog metadata needs repair.

Accepted RAM limits govern future admissions without resizing existing copies.
Changing the RAM directory leaves current copies at their original locations;
new copies use the new directory. Increasing the available-memory requirement or
lowering the drive-capacity threshold can refuse a new copy while existing
copies remain writable and can flush. Byte, inode and session-count limits cannot
be reduced below retained reservations. New catalog jobs use the accepted capture
limits; backups and explicit retention use the accepted destination and count.

The on-disk formats are ordinary file trees and raw partition `.img` files for
backup payloads, SQLite for per-version manifests and local operational/catalog
databases, and JSON for the current-version references alongside backups. RAM
sessions use a fixed-size ext4 image on verified tmpfs and expose its files through
FUSE; saving a RAM session elsewhere exports an ordinary file tree. Paired removable
folders contain ordinary synchronized files and any preserved conflict variants,
without service databases or Git metadata. Catalog databases contain metadata, not
file payloads. Btrfs snapshots/reflinks apply only at a compatible backup destination;
the removable filesystem does not need Btrfs support.

Explicit synchronization jobs retain a separate `sync_completion` summary in
their operation record. Jobs shows **Confirmed common writes** separately from
inventory/copy progress. Ordinary installs and confirmed removals have per-path
SQLite receipts committed in the same transaction as their common baseline.
Receipts retain raw path bytes, the pair, destination side, resulting fingerprint
and installed byte count. They stay in the local drive registry; removable media
receives no operational metadata. **Measure local metadata** reports their logical
storage separately from optional catalog files.

Jobs shows **Confirmed conflict copies** separately when sync preserves files or
links as variants. These receipts retain the conflict, source side, destination
side and output path. Once a flushed copy is recorded in SQLite, recovery can
credit it to its original job even while the drive is offline. A retry verifies
the copies already in place and installs the missing ones. Incomplete variant
paths stay outside ordinary union until their conflict copy completes.

Common write counts exclude scans, already equal files and conflict variants.
After flushing a write to disk, sync records the effect before updating the
baseline and job totals. If that update fails, the next startup or retry
recovers the recorded effect and credits it to the original job. Recovery uses
the local registry, so it can run while the drive is offline. Sync compares new
edits against the recovered baseline.

An unconfirmed install or removal can leave the last common version
uncertain. Sync records its attempt before applying a change that relies
on a previous baseline. When it cannot prove the outcome on retry, it
sets aside that baseline and merges the current files. Different versions
are preserved as conflict copies, and a surviving file is copied to the
other side. A verified deletion quarantine is restored before comparison.
For an empty-directory removal, sync checks that the peer remains absent
and that the target is the observed directory before removing it. A
recreated directory or an edited child is retained.
These uncertain writes stay outside confirmed job totals. Older operation
records retain unknown confirmed totals.

Recording a confirmed effect upgrades the local registry to version 6.
Recording an attempt that relies on a prior baseline upgrades it to
version 7. Reserving a catalog mountpoint upgrades it to version 8. Use a
matching daemon and catalog mount helper with that registry.

Catalog mountpoint reservations keep the hidden ordinary directory inaccessible
while its metadata view is mounted. During an accepted unmount, the containing
directory also loses write permission until the native helper exits. The visible
catalog remains read-only and readable. A durable identity/permission record and
an inherited file lock prevent a restarted daemon from reusing the target while
an old helper still owns it. Original permissions are restored after verified
unmount and helper exit; changed directory or lock identities retain the record.
The dedicated FUSE helper exits after joining its request threads and leaves
native unmounting to the daemon.

An active legacy catalog without a reservation, or one interrupted before its
reservation was confirmed, retains its mount and no-index boundary. Its job
asks for an external unmount instead of running an unsafe delayed command. Run
`fusermount3 -u -- MOUNT_PATH` for that view, then retry **Unmount catalog**.
Confirmed records restore the original directory permissions during cleanup.

Mounted catalog and partition-image boundaries remain protected independently of
the paginated status/history display. An indexed metadata lookup combines saved
mount headers (including legacy headers) with current mount registrations, using
bounded decoding and preserving Unix path bytes. RAM setup, synchronization,
backup destinations and RAM exports reject these managed views. Missing or damaged
registered headers pause optional background indexing until repaired; they do not
silently remove exclusions. Catalog bind aliases also remain excluded after the
original mount is removed. Their deny-only mount-table labels require no content
or attribute request to a disconnected catalog server. Image/RAM alias recovery
and the wider lifetime matrix remain under the completion audit.

The standalone `scripts/test_drive_admission.py` acceptance test uses a private
runtime/socket, source and SQLite state with the test-support `drive_fixture`
example and current `clipctl`. Build those binaries before running
`python3 scripts/test_drive_admission.py -v`. It drops acknowledgements, exercises
concurrent retries and restarts the owned host; it never connects to the user daemon
or inspects real block devices.

## CLI

Commands return an accepted operation ID promptly. Inspect its completion through `status`; client disconnection does not revoke an accepted write. Substitute IDs from the JSON status output in these examples.

Files assigns a UUID to each mutation request and retries one lost transport reply
with the same identity and parameters. Server errors are not retried. The daemon
atomically stores the request fingerprint and operation record before delivery;
repeating that identity returns the original operation, including its completed,
failed or interrupted result after restart. It never starts the work again.

CLI mutation commands accept `--request-id UUID`, before or after their subcommand.
Use the same UUID and exact parameters to recover a lost acknowledgement. If a CLI
reply is lost, its error includes the generated UUID. A different request using an
existing UUID is refused. A new intended operation needs a new UUID; inspect and
reconcile an interrupted result before starting it. Status, backup review and
cancellation remain direct controls and do not accept this flag. Legacy drive IPC
requests remain supported; new clients use the `SubmitDrive` envelope.

```sh
clipctl drives status
clipctl drives status --offset 100
clipctl drives storage
clipctl drives backup-directory /path/to/backups
clipctl drives ram DRIVE_ID
clipctl drives backup DRIVE_ID
clipctl drives backup DRIVE_ID --image
clipctl drives pair DRIVE_ID /local/folder --subtree optional/relative/folder
clipctl drives sync PAIR_ID
clipctl drives pause PAIR_ID
clipctl drives pause PAIR_ID --resume
clipctl drives deletions PAIR_ID --enabled true
clipctl drives catalog DRIVE_ID
clipctl drives mount-catalog CATALOG_ID
clipctl drives unmount-catalog CATALOG_ID
clipctl drives policy DRIVE_ID relative/folder --catalog false --index false
clipctl drives flush RAM_SESSION_ID
clipctl drives save-ram RAM_SESSION_ID /destination/folder
clipctl drives discard-ram RAM_SESSION_ID --yes
clipctl drives mount-image BACKUP_ID
clipctl drives unmount-image BACKUP_ID
clipctl drives prune DRIVE_ID
clipctl drives cancel OPERATION_ID
clipctl drives acknowledge CONFLICT_ID
```

## Catalog image lifetimes

A successful open keeps the image descriptor, its source revision and the
recorded loop attachment. The catalog helper checks the loop generation,
read-only state, backing path, offset and size limit through fixed sysfs
attributes before and after a read. This detects a change of backing file
even when the filesystem remains mounted. Existing descriptors fail with
`ESTALE` instead of continuing on a different image. The helper needs no
authorization to open a raw block device. Managed image boundaries follow
the recorded device through bind aliases on the same boot, including when
another mount covers the original path. A matching device number can exclude
a path from automatic work. It grants no read or unmount authority.

## Validation

Backend tests use owned ordinary-file fixtures. Privileged/filesystem acceptance tests are explicit and use disposable fixtures:

```sh
cargo test -p clip-drives --lib
cargo test -p clip-drives --lib real_fuse_mount -- --ignored --nocapture
LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR=/mnt/projects/backup_testing \
  cargo test -p clip-drives --lib btrfs_tests -- --ignored --nocapture
CLIP_DRIVE_CATALOG_FIXTURE=/mnt/projects/backup_testing \
  cargo test -p clip-drives --lib million_file_catalog -- --ignored --nocapture
```

UI automation uses the repository's private Weston/Niri runner, leaving the interactive desktop, clipboard and running daemon alone. Both dark and light acceptance runs passed RAM writeback, union enrollment, the lazy backup prompt, independent subtree exclusions, offline backup-backed FUSE browsing, reconnect conflict preservation and conflict review. Build the explicit owned-fixture helper before running it:

```sh
cargo build -j 2 -p clip-drives --features test-support --example drive_fixture --bin clip-drive-mount
python3 scripts/portable_drive_acceptance.py --appearance dark --output-dir /tmp/portable-drives-dark
python3 scripts/portable_drive_acceptance.py --appearance light --output-dir /tmp/portable-drives-light
```

The existing private-compositor runner requires its normal dependencies and English Tesseract data. Debug binaries were built for acceptance; the running desktop daemon was not restarted.

An isolated million-file fixture run measured 0.029 seconds for a catalog excluding its subtree and 0.102 seconds for a catalog capped at 1,000 entries. The capped database was 425,984 bytes and peak test-process RSS was 9,532 KiB. Fixture creation and removal were measured separately (11.47 seconds to create; 27.42 seconds total test time).

Real Btrfs tests changed 4 KiB in an 8 MiB file and an 8 MiB partition image. Each new version allocated 256 KiB exclusively and shared the remaining extents; old versions retained their original bytes. Real FUSE tests cover offline stat/listing, unavailable contents, exclusions, backup reads and rejected writes. A daemon test keeps a separate RAM mirror responsive while a 16 GiB sparse backup is active and verifies cooperative cancellation.

An isolated KVM guest now passes native FAT32, exFAT and kernel NTFS3 sync, file-backup, catalog, timestamp, conflict and filename checks. Literal directory-entry checks caught silent filename normalization; the backend now refuses ambiguous NTFS3 colon paths and FAT32/exFAT trailing-dot/space paths while retaining originals. Whole-volume loop fixtures exercise filesystem-UUID fallback. Real guest GPT partition imaging now passes authorized/denied access, busy-source refusal, full-device hashes, read-only image mounts, retained earlier versions and source mount restoration. Desktop password-agent interaction, ntfs-3g and alternate mount options remain separate checks. No attached user partition was used. Source filesystems need no Btrfs, ZFS or Git metadata.

The complete workspace run passed **3,328 tests** across 50 suites, with 39 intentionally ignored host/fixture tests, using:

```sh
cargo test -j 2 --workspace -- --test-threads=2
cargo fmt --check
cargo clippy -j 2 --workspace --all-targets -- -D warnings
```

Use bounded test parallelism: the default test-thread count on this host saturated the existing shared studio preview queues and produced `QueueFull` failures. All 843 studio tests passed with two test threads. The three explicit drive fixture tests (Btrfs, FUSE and million-file catalogs) also passed separately. The final FUSE test includes rejecting a backup provider that points back at the serving catalog.

## Architecture audit

The backend depends on core and storage/runtime libraries, without egui or application-state dependencies. Core carries configuration/protocol models and existing guarded file primitives; the daemon owns the coordinator, Files owns menus/dialogs, and search consumes exclusion policy without owning drive state.

Compared with the pre-feature baseline, whole-repository duplication fell from 7.30% to 7.24%, average measured complexity changed from 3.44 to 3.47, maximum complexity stayed at 274, and dependency-cycle count stayed at 143. The checker still classifies the branch as a regression because it counts eight additional clone groups and flags the new guarded storage state machines. This is recorded rather than suppressed.

The review removed duplicated operation completion/progress/version checks, shared partition unmounting, reused scan observations for backup entries, split dialogs from menus, simplified positional streaming copies, and separated scan collection/descent from budget accounting (scanner complexity fell from 52 to 28). Remaining short similarities are entity construction, SQLite/FUSE adapters, guarded installation contracts and test fixtures; the backup/sync/publication branches retain their explicit error, identity, cancellation and durability checks. Existing browser action/context dispatch gained the required drive-policy action. Further generic builders or wrappers would obscure these contracts without removing a second implementation.
